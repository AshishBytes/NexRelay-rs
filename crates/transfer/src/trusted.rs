use std::time::Instant;

use super::*;
use nexrelay_protocol::{
    FRAME_LIMIT, FolderListing, PAIR_ALPN, Peer, RemoteRoot, SHARE_ALPN, SHARE_PORT, SHARE_SERVICE,
    Share,
};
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
    pub fn peer_address(&self) -> SocketAddr {
        self._connection.remote_address()
    }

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

    pub async fn send_json<T: Serialize>(mut self, value: &T) -> Result<()> {
        write_frame(&mut self.stream, value).await?;
        self.finish().await
    }

    pub async fn send_file_stream(
        mut self,
        source: &Path,
        cancel: Option<&AtomicBool>,
        progress: Option<ProgressCallback>,
    ) -> Result<u64> {
        timeout(SESSION_LIFETIME, async {
            let mut file = File::open(source).await.context("open requested file")?;
            let metadata = file.metadata().await?;
            ensure!(metadata.is_file(), "source must be a regular file");
            let size = metadata.len();
            check_size(size)?;
            self.stream.write_all(&size.to_be_bytes()).await?;
            send_body_with(&mut file, &mut self.stream, size, cancel, progress.as_ref()).await?;
            self.finish().await?;
            Ok(size)
        })
        .await
        .context("file pull timed out")?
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

    pub fn remote_address(&self) -> SocketAddr {
        self.reply.peer_address()
    }

    pub async fn receive(self, destination: Option<&Path>) -> Result<Reply> {
        self.receive_with_progress(destination, None, None).await
    }

    pub async fn receive_with_progress(
        mut self,
        destination: Option<&Path>,
        cancel: Option<&AtomicBool>,
        progress: Option<ProgressCallback>,
    ) -> Result<Reply> {
        timeout(SESSION_LIFETIME, async {
            match self.item {
                Share::File { .. } => {
                    store_file_with(
                        &mut self.stream,
                        destination.context("missing destination")?,
                        cancel,
                        progress.as_ref(),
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

pub fn peer_fingerprint(peer: &Peer) -> String {
    let hash = digest::digest(&digest::SHA256, &peer.certificate);
    hash.as_ref()[..8]
        .chunks(2)
        .map(|chunk| format!("{:02X}{:02X}", chunk[0], chunk[1]))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn instance_id(peer: &Peer) -> String {
    instance(peer)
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
    timeout(Duration::from_secs(7), async {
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
    .with_context(|| format!("{} is unavailable on the local network", peer.name))?
}

pub async fn connect_peer(
    identity: &Identity,
    peer: &Peer,
    hint_ip: Option<Ipv4Addr>,
) -> Result<(Endpoint, quinn::Connection, SocketAddr)> {
    let endpoint = dial(&peer.certificate, Some(identity))?;
    if let Some(ip) = hint_ip {
        let addr = SocketAddr::V4(SocketAddrV4::new(ip, SHARE_PORT));
        if let Ok(conn) = trusted_connect(&endpoint, addr, peer).await {
            let remote = conn.remote_address();
            return Ok((endpoint, conn, remote));
        }
    }
    let conn = discover(&endpoint, peer).await?;
    let remote = conn.remote_address();
    Ok((endpoint, conn, remote))
}

pub async fn probe_peer(
    identity: &Identity,
    peer: &Peer,
    hint_ip: Option<Ipv4Addr>,
) -> Result<(SocketAddr, u64)> {
    let start = Instant::now();
    let (endpoint, conn, remote) = connect_peer(identity, peer, hint_ip).await?;
    send_share_with_options(conn.clone(), &Share::Probe, None, None, None).await?;
    let rtt_ms = start.elapsed().as_millis() as u64;
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok((remote, rtt_ms))
}

pub async fn share(
    identity: &Identity,
    peer: &Peer,
    item: &Share,
    source: Option<&Path>,
) -> Result<()> {
    share_with_options(identity, peer, item, source, None, None, None)
        .await
        .map(|_| ())
}

pub async fn share_with_options(
    identity: &Identity,
    peer: &Peer,
    item: &Share,
    source: Option<&Path>,
    hint_ip: Option<Ipv4Addr>,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback>,
) -> Result<SocketAddr> {
    ensure!(
        !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
        "transfer cancelled"
    );
    let (endpoint, conn, remote) = connect_peer(identity, peer, hint_ip).await?;
    let result = send_share_with_options(conn.clone(), item, source, cancel, progress).await;
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    result?;
    Ok(remote)
}

#[cfg(test)]
async fn send_share(conn: quinn::Connection, item: &Share, source: Option<&Path>) -> Result<()> {
    send_share_with_options(conn, item, source, None, None).await
}

async fn send_share_with_options(
    conn: quinn::Connection,
    item: &Share,
    source: Option<&Path>,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback>,
) -> Result<()> {
    item.validate()?;
    timeout(SESSION_LIFETIME, async {
        let (mut request, mut reply) = conn.open_bi().await?;
        write_frame(&mut request, item).await?;
        if matches!(item, Share::File { .. }) {
            let mut file = File::open(source.context("missing source")?).await?;
            let metadata = file.metadata().await?;
            ensure!(metadata.is_file(), "source must be a regular file");
            let size = metadata.len();
            check_size(size)?;
            request.write_all(&size.to_be_bytes()).await?;
            send_body_with(&mut file, &mut request, size, cancel, progress.as_ref()).await?;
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

pub async fn list_roots(
    identity: &Identity,
    peer: &Peer,
    hint_ip: Option<Ipv4Addr>,
) -> Result<(Vec<RemoteRoot>, SocketAddr)> {
    let (endpoint, conn, remote) = connect_peer(identity, peer, hint_ip).await?;
    let result = timeout(Duration::from_secs(15), async {
        let (mut request, mut reply) = conn.open_bi().await?;
        write_frame(&mut request, &Share::ListRoots).await?;
        request.finish()?;
        let roots: Vec<RemoteRoot> = read_frame(&mut reply).await?;
        Ok::<_, anyhow::Error>(roots)
    })
    .await
    .context("folder list timed out")?;
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok((result?, remote))
}

pub async fn list_folder(
    identity: &Identity,
    peer: &Peer,
    root_id: &str,
    folder_id: Option<&str>,
    hint_ip: Option<Ipv4Addr>,
) -> Result<(FolderListing, SocketAddr)> {
    let item = Share::ListFolder {
        root_id: root_id.to_string(),
        folder_id: folder_id.map(str::to_string),
    };
    item.validate()?;
    let (endpoint, conn, remote) = connect_peer(identity, peer, hint_ip).await?;
    let result = timeout(Duration::from_secs(20), async {
        let (mut request, mut reply) = conn.open_bi().await?;
        write_frame(&mut request, &item).await?;
        request.finish()?;
        let listing: FolderListing = read_frame(&mut reply).await?;
        Ok::<_, anyhow::Error>(listing)
    })
    .await
    .context("folder listing timed out")?;
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok((result?, remote))
}

#[allow(clippy::too_many_arguments)]
pub async fn pull_file(
    identity: &Identity,
    peer: &Peer,
    root_id: &str,
    file_id: &str,
    destination: &Path,
    hint_ip: Option<Ipv4Addr>,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback>,
) -> Result<(u64, SocketAddr)> {
    let item = Share::PullFile {
        root_id: root_id.to_string(),
        file_id: file_id.to_string(),
    };
    item.validate()?;
    let (endpoint, conn, remote) = connect_peer(identity, peer, hint_ip).await?;
    let result = timeout(SESSION_LIFETIME, async {
        let (mut request, mut reply) = conn.open_bi().await?;
        write_frame(&mut request, &item).await?;
        request.finish()?;
        store_file_with(&mut reply, destination, cancel, progress.as_ref()).await
    })
    .await
    .context("file pull timed out")?;
    conn.close(0u32.into(), b"done");
    endpoint.wait_idle().await;
    Ok((result?, remote))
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

    #[tokio::test]
    async fn clipboard_handoff_pull_and_cancellation() -> Result<()> {
        timeout(Duration::from_secs(15), async {
            let pc = Identity::create("My PC".into())?;
            let phone = Identity::create("Nord".into())?;
            let phone_listener = trusted_listener(&phone, &pc.peer, "127.0.0.1:0".parse()?)?;
            let phone_addr = phone_listener.local_addr()?;

            let dir = tempfile::tempdir()?;
            let phone_file = dir.path().join("camera.jpg");
            let phone_bytes = vec![42u8; BUFFER * 2 + 17];
            std::fs::write(&phone_file, &phone_bytes)?;
            let pulled_file = dir.path().join("pulled.jpg");
            let cancelled_file = dir.path().join("cancelled.jpg");

            let pc_clone = serde_json::from_slice::<Identity>(&serde_json::to_vec(&pc)?)?;
            let phone_peer = phone.peer.clone();

            let server = tokio::spawn(async move {
                // 1. Clipboard
                let inc = phone_listener.accept().await.unwrap();
                let share = IncomingShare::accept(inc, &pc_clone.peer).await.unwrap();
                assert!(matches!(&share.item, Share::Clipboard { text } if text == "clip-xyz"));
                share.receive(None).await.unwrap().confirm().await.unwrap();

                // 2. DownloadHandoff
                let inc = phone_listener.accept().await.unwrap();
                let share = IncomingShare::accept(inc, &pc_clone.peer).await.unwrap();
                assert!(matches!(
                    &share.item,
                    Share::DownloadHandoff { url, resumable: true, .. } if url == "https://example.com/doc.pdf"
                ));
                share.receive(None).await.unwrap().confirm().await.unwrap();

                // 3. ListRoots
                let inc = phone_listener.accept().await.unwrap();
                let share = IncomingShare::accept(inc, &pc_clone.peer).await.unwrap();
                assert!(matches!(&share.item, Share::ListRoots));
                let reply = share.receive(None).await.unwrap();
                reply
                    .send_json(&vec![RemoteRoot {
                        id: "r1".into(),
                        name: "DCIM".into(),
                    }])
                    .await
                    .unwrap();

                // 4. PullFile
                let inc = phone_listener.accept().await.unwrap();
                let share = IncomingShare::accept(inc, &pc_clone.peer).await.unwrap();
                assert!(matches!(&share.item, Share::PullFile { root_id, file_id } if root_id == "r1" && file_id == "f1"));
                let reply = share.receive(None).await.unwrap();
                reply.send_file_stream(&phone_file, None, None).await.unwrap();
            });

            let endpoint = dial(&phone_peer.certificate, Some(&pc))?;
            let conn = trusted_connect(&endpoint, phone_addr, &phone_peer).await?;
            send_share(
                conn.clone(),
                &Share::Clipboard {
                    text: "clip-xyz".into(),
                },
                None,
            )
            .await?;

            let conn = trusted_connect(&endpoint, phone_addr, &phone_peer).await?;
            send_share(
                conn,
                &Share::DownloadHandoff {
                    url: "https://example.com/doc.pdf".into(),
                    filename: Some("doc.pdf".into()),
                    bytes_done: 512,
                    total_bytes: Some(2048),
                    resumable: true,
                },
                None,
            )
            .await?;

            let conn = trusted_connect(&endpoint, phone_addr, &phone_peer).await?;
            let (mut req, mut rep) = conn.open_bi().await?;
            write_frame(&mut req, &Share::ListRoots).await?;
            req.finish()?;
            let roots: Vec<RemoteRoot> = read_frame(&mut rep).await?;
            assert_eq!(roots.len(), 1);
            assert_eq!(roots[0].name, "DCIM");

            let conn = trusted_connect(&endpoint, phone_addr, &phone_peer).await?;
            let (mut req, mut rep) = conn.open_bi().await?;
            write_frame(
                &mut req,
                &Share::PullFile {
                    root_id: "r1".into(),
                    file_id: "f1".into(),
                },
            )
            .await?;
            req.finish()?;
            let pulled = store_file_with(&mut rep, &pulled_file, None, None).await?;
            assert_eq!(pulled as usize, phone_bytes.len());
            assert_eq!(std::fs::read(&pulled_file)?, phone_bytes);

            server.await?;

            // 5. Cancellation check
            let cancel = AtomicBool::new(true);
            let res = share_with_options(
                &pc,
                &phone_peer,
                &Share::File {
                    name: "cancelled.jpg".into(),
                },
                Some(&pulled_file),
                Some(Ipv4Addr::LOCALHOST),
                Some(&cancel),
                None,
            )
            .await;
            assert!(res.is_err());
            assert!(!cancelled_file.exists());
            Ok(())
        })
        .await?
    }
}
