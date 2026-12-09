use super::*;
use nexrelay_protocol::{FRAME_LIMIT, PAIR_ALPN, Peer, SHARE_ALPN, SHARE_SERVICE, Share};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Serialize, Deserialize)]
pub struct Identity {
    pub peer: Peer,
    key: Vec<u8>,
}

impl Identity {
    pub fn create(name: String) -> Result<Self> {
        let identity = rcgen::generate_simple_self_signed(vec![SERVER_NAME.into()])?;
        let peer = Peer {
            name,
            certificate: identity.cert.der().to_vec(),
        };
        peer.validate()?;
        Ok(Self {
            peer,
            key: identity.key_pair.serialize_der(),
        })
    }
}

fn roots(cert: &[u8]) -> Result<rustls::RootCertStore> {
    let mut store = rustls::RootCertStore::empty();
    store.add(CertificateDer::from(cert.to_vec()))?;
    Ok(store)
}

fn listen(identity: &Identity, peer: Option<&Peer>, address: SocketAddrV4) -> Result<Endpoint> {
    let builder = rustls::ServerConfig::builder();
    let (builder, alpn) = match peer {
        Some(peer) => (
            builder.with_client_cert_verifier(
                rustls::server::WebPkiClientVerifier::builder(Arc::new(roots(&peer.certificate)?))
                    .build()?,
            ),
            SHARE_ALPN,
        ),
        None => (builder.with_no_client_auth(), PAIR_ALPN),
    };
    let cert = CertificateDer::from(identity.peer.certificate.clone());
    let key = PrivatePkcs8KeyDer::from(identity.key.clone());
    let mut tls = builder.with_single_cert(vec![cert], key.into())?;
    tls.alpn_protocols = vec![alpn.to_vec()];
    let mut config = ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    let mut transport = quinn::TransportConfig::default();
    transport.max_concurrent_bidi_streams(1u32.into());
    transport.max_concurrent_uni_streams(0u32.into());
    config.transport_config(Arc::new(transport));
    Ok(Endpoint::server(config, address.into())?)
}

fn dial(certificate: &[u8], identity: Option<&Identity>) -> Result<Endpoint> {
    let builder = rustls::ClientConfig::builder().with_root_certificates(roots(certificate)?);
    let (mut tls, alpn) = match identity {
        Some(identity) => (
            builder.with_client_auth_cert(
                vec![CertificateDer::from(identity.peer.certificate.clone())],
                PrivatePkcs8KeyDer::from(identity.key.clone()).into(),
            )?,
            SHARE_ALPN,
        ),
        None => (builder.with_no_client_auth(), PAIR_ALPN),
    };
    tls.alpn_protocols = vec![alpn.to_vec()];
    let config = ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    let mut endpoint = Endpoint::client(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into())?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

async fn write_frame(stream: &mut SendStream, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= FRAME_LIMIT, "message exceeds frame limit");
    stream
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .await?;
    stream.write_all(&bytes).await?;
    Ok(())
}

async fn read_frame<T: DeserializeOwned>(stream: &mut RecvStream) -> Result<T> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(length <= FRAME_LIMIT, "message exceeds frame limit");
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid message"))
}

pub struct Pairing {
    endpoint: Endpoint,
    pub invitation: Invitation,
}

impl Pairing {
    pub fn bind(identity: &Identity, address: Ipv4Addr) -> Result<Self> {
        ensure!(!address.is_unspecified(), "choose a local IPv4 address");
        let endpoint = listen(identity, None, SocketAddrV4::new(address, 0))?;
        let mut secret = [0; SECRET_LEN];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| anyhow::anyhow!("OS random source failed"))?;
        let invitation = Invitation {
            version: 1,
            address: SocketAddrV4::new(address, endpoint.local_addr()?.port()),
            certificate: identity.peer.certificate.clone(),
            secret,
        };
        Ok(Self {
            endpoint,
            invitation,
        })
    }

    pub async fn request(&self) -> Result<(Peer, Reply)> {
        timeout(SESSION_LIFETIME, async {
            loop {
                let incoming = self.endpoint.accept().await.context("pairing stopped")?;
                let attempt = timeout(Duration::from_secs(5), async {
                    let conn = incoming.await?;
                    let (reply, mut stream) = conn.accept_bi().await?;
                    let mut secret = [0; SECRET_LEN];
                    stream.read_exact(&mut secret).await?;
                    ensure!(
                        bool::from(secret.ct_eq(&self.invitation.secret)),
                        "invalid pairing invitation"
                    );
                    let peer: Peer = read_frame(&mut stream).await?;
                    peer.validate()?;
                    ensure!(
                        stream.read_to_end(0).await?.is_empty(),
                        "trailing pairing data"
                    );
                    Ok::<_, anyhow::Error>((
                        peer,
                        Reply {
                            _connection: conn,
                            stream: reply,
                        },
                    ))
                })
                .await;
                if let Ok(Ok(request)) = attempt {
                    return Ok(request);
                }
            }
        })
        .await
        .context("pairing invitation expired")?
    }
}

pub async fn pair(invitation: &Invitation, identity: &Identity) -> Result<Peer> {
    timeout(SESSION_LIFETIME, async {
        let endpoint = dial(&invitation.certificate, None)?;
        let conn = endpoint
            .connect(invitation.address.into(), SERVER_NAME)?
            .await?;
        let (mut request, mut reply) = conn.open_bi().await?;
        request.write_all(&invitation.secret).await?;
        write_frame(&mut request, &identity.peer).await?;
        request.finish()?;
        let name: String = read_frame(&mut reply).await?;
        reply.read_to_end(0).await?;
        let peer = Peer {
            name,
            certificate: invitation.certificate.clone(),
        };
        peer.validate()?;
        Ok(peer)
    })
    .await
    .context("Windows approval timed out")?
}

pub struct Reply {
    _connection: quinn::Connection,
    stream: SendStream,
}

impl Reply {
    async fn finish(mut self) -> Result<()> {
        self.stream.finish()?;
        let _ = timeout(Duration::from_secs(2), self.stream.stopped()).await;
        Ok(())
    }

    pub async fn approve(mut self, name: &str) -> Result<()> {
        write_frame(&mut self.stream, &name).await?;
        self.finish().await
    }

    pub async fn confirm(mut self) -> Result<()> {
        self.stream.write_all(RECEIVED).await?;
        self.finish().await
    }
}

pub fn trusted_listener(
    identity: &Identity,
    peer: &Peer,
    address: SocketAddrV4,
) -> Result<Endpoint> {
    listen(identity, Some(peer), address)
}

pub struct IncomingShare {
    pub item: Share,
    stream: RecvStream,
    reply: Reply,
}

impl IncomingShare {
    pub async fn accept(incoming: quinn::Incoming, peer: &Peer) -> Result<Self> {
        timeout(Duration::from_secs(5), async {
            let conn = incoming.await?;
            let chain = conn
                .peer_identity()
                .context("missing client certificate")?
                .downcast::<Vec<CertificateDer<'static>>>()
                .map_err(|_| anyhow::anyhow!("invalid client identity"))?;
            ensure!(
                chain
                    .first()
                    .is_some_and(|leaf| leaf.as_ref() == peer.certificate),
                "unexpected client identity"
            );
            let (reply, mut stream) = conn.accept_bi().await?;
            let item: Share = read_frame(&mut stream).await?;
            item.validate()?;
            Ok(Self {
                item,
                stream,
                reply: Reply {
                    _connection: conn,
                    stream: reply,
                },
            })
        })
        .await
        .context("share header timed out")?
    }

    pub async fn receive(mut self, destination: Option<&Path>) -> Result<Reply> {
        timeout(SESSION_LIFETIME, async {
            match self.item {
                Share::File { .. } => {
                    store_file(
                        &mut self.stream,
                        destination.context("missing destination")?,
                    )
                    .await?;
                }
                _ => {
                    self.stream.read_to_end(0).await?;
                }
            }
            Ok(self.reply)
        })
        .await
        .context("share timed out")?
    }
}

fn instance(peer: &Peer) -> String {
    let hash = digest::digest(&digest::SHA256, &peer.certificate);
    hash.as_ref()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn advertise(peer: &Peer, port: u16) -> Result<Service> {
    let service = Service(mdns_sd::ServiceDaemon::new()?);
    let id = instance(peer);
    let info =
        mdns_sd::ServiceInfo::new(SHARE_SERVICE, &id, &format!("{id}.local."), "", port, None)?
            .enable_addr_auto();
    service.0.register(info)?;
    Ok(service)
}

pub struct Service(mdns_sd::ServiceDaemon);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

async fn trusted_connect(
    endpoint: &Endpoint,
    address: SocketAddr,
    peer: &Peer,
) -> Result<quinn::Connection> {
    let conn = timeout(
        Duration::from_secs(2),
        endpoint.connect(address, SERVER_NAME)?,
    )
    .await??;
    let chain = conn
        .peer_identity()
        .context("missing server certificate")?
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| anyhow::anyhow!("invalid server identity"))?;
    ensure!(
        chain
            .first()
            .is_some_and(|leaf| leaf.as_ref() == peer.certificate),
        "unexpected server identity"
    );
    Ok(conn)
}

async fn discover(endpoint: &Endpoint, peer: &Peer) -> Result<quinn::Connection> {
    let service = Service(mdns_sd::ServiceDaemon::new()?);
    let events = service.0.browse(SHARE_SERVICE)?;
    let name = format!("{}.{SHARE_SERVICE}", instance(peer));
    timeout(Duration::from_secs(9), async {
        while let Ok(event) = events.recv_async().await {
            if let mdns_sd::ServiceEvent::ServiceResolved(info) = event
                && info.get_fullname().eq_ignore_ascii_case(&name)
            {
                for address in info.get_addresses_v4() {
                    let addr = SocketAddrV4::new(address, info.get_port()).into();
                    if let Ok(conn) = trusted_connect(endpoint, addr, peer).await {
                        return Ok(conn);
                    }
                }
            }
        }
        bail!("discovery stopped")
    })
    .await
    .context("My PC is unavailable on the local network")?
}

pub async fn share(
    identity: &Identity,
    peer: &Peer,
    item: &Share,
    source: Option<&Path>,
) -> Result<()> {
    let endpoint = dial(&peer.certificate, Some(identity))?;
    let conn = discover(&endpoint, peer).await?;
    send_share(conn, item, source).await
}

async fn send_share(conn: quinn::Connection, item: &Share, source: Option<&Path>) -> Result<()> {
    item.validate()?;
    timeout(SESSION_LIFETIME, async {
        let (mut request, mut reply) = conn.open_bi().await?;
        write_frame(&mut request, item).await?;
        if matches!(item, Share::File { .. }) {
            let mut file = File::open(source.context("missing source")?).await?;
            let metadata = file.metadata().await?;
            ensure!(metadata.is_file(), "source must be a regular file");
            check_size(metadata.len())?;
            request.write_all(&metadata.len().to_be_bytes()).await?;
            send_body(&mut file, &mut request, metadata.len()).await?;
        }
        request.finish()?;
        ensure!(
            reply.read_to_end(RECEIVED.len()).await? == RECEIVED,
            "missing inbox receipt"
        );
        Ok(())
    })
    .await
    .context("share timed out")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pairing_waits_for_approval_and_trust_survives_restart() -> Result<()> {
        timeout(Duration::from_secs(15), async {
            let pc = Identity::create("My PC".into())?;
            let phone = Identity::create("Nord".into())?;
            let pairing = Pairing::bind(&pc, Ipv4Addr::LOCALHOST)?;
            let invitation = Invitation::parse(&serde_json::to_vec(&pairing.invitation)?)?;
            let (windows, android) = tokio::join!(
                async {
                    let (peer, reply) = pairing.request().await?;
                    ensure!(peer.certificate == phone.peer.certificate);
                    reply.approve(&pc.peer.name).await?;
                    Ok::<_, anyhow::Error>(peer)
                },
                pair(&invitation, &phone)
            );
            let windows_peer = windows?;
            let android_peer = android?;
            drop(pairing);
            let pc = serde_json::from_slice(&serde_json::to_vec(&pc)?)?;
            let phone = serde_json::from_slice(&serde_json::to_vec(&phone)?)?;
            let listener = trusted_listener(&pc, &windows_peer, "127.0.0.1:0".parse()?)?;
            let stranger = Identity::create("Stranger".into())?;
            let untrusted_endpoint = dial(&android_peer.certificate, Some(&stranger))?;
            let address = listener.local_addr()?;
            let (rejected, sent) = tokio::join!(
                async {
                    let incoming = listener.accept().await.context("missing handshake")?;
                    IncomingShare::accept(incoming, &windows_peer).await
                },
                async {
                    let conn = trusted_connect(&untrusted_endpoint, address, &android_peer).await?;
                    send_share(conn, &Share::Probe, None).await
                }
            );
            ensure!(
                rejected.is_err() && sent.is_err(),
                "unpaired device was accepted"
            );

            let dir = tempfile::tempdir()?;
            let original = dir.path().join("source.png");
            let stored = dir.path().join("saved.png");
            std::fs::write(&original, b"image fixture")?;
            let endpoint = dial(&android_peer.certificate, Some(&phone))?;
            let (received, sent) = tokio::join!(
                async {
                    let incoming = listener.accept().await.context("missing share")?;
                    let share = IncomingShare::accept(incoming, &windows_peer).await?;
                    ensure!(
                        matches!(&share.item, Share::File { name } if name == "Screenshot.png")
                    );
                    let reply = share.receive(Some(&stored)).await?;
                    ensure!(std::fs::read(&stored)? == b"image fixture");
                    reply.confirm().await
                },
                async {
                    let conn = trusted_connect(&endpoint, address, &android_peer).await?;
                    send_share(
                        conn,
                        &Share::File {
                            name: "Screenshot.png".into(),
                        },
                        Some(&original),
                    )
                    .await
                }
            );
            received?;
            sent
        })
        .await?
    }
}
