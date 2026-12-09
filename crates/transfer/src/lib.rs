use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use nexrelay_protocol::{ALPN, Invitation, RECEIVED, SECRET_LEN, SERVER_NAME, check_size};
use quinn::{
    ClientConfig, Endpoint, RecvStream, SendStream, ServerConfig,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use subtle::ConstantTimeEq;
use tempfile::NamedTempFile;
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

pub mod trusted;

pub const SESSION_LIFETIME: Duration = Duration::from_secs(300);
const BUFFER: usize = 64 * 1024;
pub type ProgressCallback = Arc<dyn Fn(u64, u64) + Send + Sync>;

pub struct Receiver {
    endpoint: Endpoint,
    pub invitation: Invitation,
}

impl Receiver {
    pub fn bind(address: SocketAddrV4) -> Result<Self> {
        ensure!(
            !address.ip().is_unspecified(),
            "bind to the hotspot interface IPv4 address"
        );
        let identity = rcgen::generate_simple_self_signed(vec![SERVER_NAME.into()])?;
        let certificate = identity.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(identity.key_pair.serialize_der());
        let mut tls = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.clone()], key.into())?;
        tls.alpn_protocols = vec![ALPN.to_vec()];
        let mut config = ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
        let mut transport = quinn::TransportConfig::default();
        transport.max_concurrent_bidi_streams(1u32.into());
        transport.max_concurrent_uni_streams(0u32.into());
        config.transport_config(Arc::new(transport));
        let endpoint = Endpoint::server(config, address.into())?;
        let mut secret = [0; SECRET_LEN];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| anyhow::anyhow!("OS random source failed"))?;
        let invitation = Invitation {
            version: 1,
            address: SocketAddrV4::new(*address.ip(), endpoint.local_addr()?.port()),
            certificate: certificate.to_vec(),
            secret,
        };
        Ok(Self {
            endpoint,
            invitation,
        })
    }

    /// Serve one authenticated file. Failed authentication leaves the invitation usable until expiry.
    pub async fn receive(self, destination: &Path) -> Result<u64> {
        self.receive_from(destination).await.map(|(size, _)| size)
    }

    pub async fn receive_from(self, destination: &Path) -> Result<(u64, SocketAddr)> {
        ensure!(!destination.try_exists()?, "destination already exists");
        let (connection, mut reply, bytes) = timeout(SESSION_LIFETIME, async {
            loop {
                let incoming = self.endpoint.accept().await.context("receiver closed")?;
                let handshake = timeout(Duration::from_secs(10), async {
                    let connection = incoming.await?;
                    let (reply, mut stream) = connection.accept_bi().await?;
                    let mut secret = [0; SECRET_LEN];
                    stream.read_exact(&mut secret).await?;
                    ensure!(
                        bool::from(secret.ct_eq(&self.invitation.secret)),
                        "invalid invitation"
                    );
                    Ok::<_, anyhow::Error>((connection, reply, stream))
                })
                .await;
                let Ok(Ok((connection, reply, mut stream))) = handshake else {
                    continue;
                };
                let bytes = store_file(&mut stream, destination).await?;
                return Ok::<_, anyhow::Error>((connection, reply, bytes));
            }
        })
        .await
        .context("receive session expired")??;
        // Once publication succeeds, receipt loss cannot undo local delivery.
        let _ = timeout(Duration::from_secs(2), async {
            reply.write_all(RECEIVED).await?;
            reply.finish()?;
            reply.stopped().await?;
            Ok::<_, anyhow::Error>(())
        })
        .await;
        Ok((bytes, connection.remote_address()))
    }
}

fn client(invitation: &Invitation) -> Result<Endpoint> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(invitation.certificate.clone()))?;
    let mut tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let config = ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    let mut endpoint = Endpoint::client(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into())?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

pub async fn send(invitation: &Invitation, source: &Path) -> Result<u64> {
    timeout(SESSION_LIFETIME, async {
        let mut file = File::open(source).await.context("open source")?;
        let metadata = file.metadata().await?;
        ensure!(metadata.is_file(), "source must be a regular file");
        let size = metadata.len();
        check_size(size)?;
        let endpoint = client(invitation)?;
        let connection = endpoint
            .connect(invitation.address.into(), SERVER_NAME)?
            .await?;
        let (mut stream, mut reply) = connection.open_bi().await?;
        stream.write_all(&invitation.secret).await?;
        stream.write_all(&size.to_be_bytes()).await?;
        send_body(&mut file, &mut stream, size).await?;
        stream.finish()?;
        ensure!(
            reply.read_to_end(RECEIVED.len()).await? == RECEIVED,
            "missing storage receipt"
        );
        connection.close(0u32.into(), b"done");
        endpoint.wait_idle().await;
        Ok(size)
    })
    .await
    .context("send session expired")?
}

async fn send_body(file: &mut File, stream: &mut SendStream, size: u64) -> Result<()> {
    send_body_with(file, stream, size, None, None).await
}

pub(crate) async fn send_body_with(
    file: &mut File,
    stream: &mut SendStream,
    size: u64,
    cancel: Option<&AtomicBool>,
    progress: Option<&ProgressCallback>,
) -> Result<()> {
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buffer = vec![0; BUFFER];
    let mut remaining = size;
    let mut sent = 0u64;
    if let Some(cb) = progress {
        cb(0, size);
    }
    while remaining > 0 {
        ensure!(
            !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
            "transfer cancelled"
        );
        let limit = remaining.min(BUFFER as u64) as usize;
        let count = file.read(&mut buffer[..limit]).await?;
        ensure!(count > 0, "source shrank while sending");
        hash.update(&buffer[..count]);
        stream.write_all(&buffer[..count]).await?;
        remaining -= count as u64;
        sent += count as u64;
        if let Some(cb) = progress {
            cb(sent, size);
        }
    }
    ensure!(
        !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
        "transfer cancelled"
    );
    ensure!(
        file.read(&mut buffer[..1]).await? == 0,
        "source grew while sending"
    );
    stream.write_all(hash.finish().as_ref()).await?;
    Ok(())
}

async fn store_file(stream: &mut RecvStream, destination: &Path) -> Result<u64> {
    store_file_with(stream, destination, None, None).await
}

pub(crate) async fn store_file_with(
    stream: &mut RecvStream,
    destination: &Path,
    cancel: Option<&AtomicBool>,
    progress: Option<&ProgressCallback>,
) -> Result<u64> {
    let mut length = [0; 8];
    stream.read_exact(&mut length).await?;
    let size = u64::from_be_bytes(length);
    check_size(size)?;
    ensure!(!destination.try_exists()?, "destination already exists");
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let (file, path) = NamedTempFile::new_in(parent)?.into_parts();
    let mut file = File::from_std(file);
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buffer = vec![0; BUFFER];
    let mut remaining = size;
    let mut received = 0u64;
    if let Some(cb) = progress {
        cb(0, size);
    }
    while remaining > 0 {
        ensure!(
            !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
            "transfer cancelled"
        );
        let limit = remaining.min(BUFFER as u64) as usize;
        let Some(count) = stream.read(&mut buffer[..limit]).await? else {
            bail!("incomplete payload")
        };
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count]).await?;
        remaining -= count as u64;
        received += count as u64;
        if let Some(cb) = progress {
            cb(received, size);
        }
    }
    ensure!(
        !cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)),
        "transfer cancelled"
    );
    let mut expected = [0; 32];
    stream.read_exact(&mut expected).await?;
    ensure!(
        hash.finish().as_ref() == expected,
        "payload digest mismatch"
    );
    ensure!(
        stream.read(&mut buffer[..1]).await?.is_none(),
        "trailing data"
    );
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    path.persist_noclobber(destination)
        .map_err(|failure| failure.error)
        .context("publish received file")?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn receiver() -> Receiver {
        Receiver::bind("127.0.0.1:0".parse().unwrap()).unwrap()
    }

    fn copy_invitation(receiver: &Receiver) -> Invitation {
        Invitation::parse(&serde_json::to_vec(&receiver.invitation).unwrap()).unwrap()
    }

    async fn round_trip(data: &[u8]) {
        let dir = tempdir().unwrap();
        let source = dir.path().join("in");
        let output = dir.path().join("out");
        std::fs::write(&source, data).unwrap();
        let receiver = receiver();
        let invitation = copy_invitation(&receiver);
        let (received, sent) = tokio::join!(receiver.receive(&output), send(&invitation, &source));
        assert_eq!(received.unwrap(), data.len() as u64);
        assert_eq!(sent.unwrap(), data.len() as u64);
        assert_eq!(std::fs::read(output).unwrap(), data);
    }

    #[tokio::test]
    async fn binary_multiple_buffers() {
        round_trip(&(0..BUFFER * 3 + 1).map(|i| i as u8).collect::<Vec<_>>()).await;
    }

    #[tokio::test]
    async fn empty_file() {
        round_trip(&[]).await;
    }

    #[tokio::test]
    async fn rejected_credentials_do_not_consume_invitation() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("in");
        let output = dir.path().join("out");
        std::fs::write(&source, b"private").unwrap();
        let rx = receiver();
        let good = copy_invitation(&rx);
        let mut wrong_secret = copy_invitation(&rx);
        wrong_secret.secret[0] ^= 1;
        let mut wrong_cert = copy_invitation(&rx);
        wrong_cert.certificate = receiver().invitation.certificate;
        let (received, ()) = tokio::join!(rx.receive(&output), async {
            for wrong in [&wrong_cert, &wrong_secret] {
                assert!(send(wrong, &source).await.is_err());
                assert!(!output.exists());
            }
            send(&good, &source).await.unwrap();
        });
        assert_eq!(received.unwrap(), 7);
    }

    // Exercise a real authenticated QUIC stream up to publication.
    async fn rejected_body(size: u64, body: &[u8], existing: bool) {
        let dir = tempdir().unwrap();
        let output = dir.path().join("out");
        let rx = receiver();
        let ticket = copy_invitation(&rx);
        let (result, ()) = tokio::join!(rx.receive(&output), async {
            let endpoint = client(&ticket).unwrap();
            let connection = endpoint
                .connect(ticket.address.into(), SERVER_NAME)
                .unwrap()
                .await
                .unwrap();
            let (mut tx, mut reply) = connection.open_bi().await.unwrap();
            if existing {
                std::fs::write(&output, b"original").unwrap();
            }
            tx.write_all(&ticket.secret).await.unwrap();
            tx.write_all(&size.to_be_bytes()).await.unwrap();
            tx.write_all(body).await.unwrap();
            tx.finish().unwrap();
            assert!(reply.read_to_end(32).await.unwrap_or_default().is_empty());
        });
        assert!(result.is_err());
        if existing {
            assert_eq!(std::fs::read(&output).unwrap(), b"original");
        } else {
            assert!(!output.exists());
        }
        assert_eq!(
            dir.path().read_dir().unwrap().count(),
            usize::from(existing)
        );
    }

    #[tokio::test]
    async fn incomplete_payload_is_removed() {
        rejected_body(17, b"partial", false).await;
    }

    #[tokio::test]
    async fn oversized_payload_is_rejected() {
        rejected_body(nexrelay_protocol::LIMIT + 1, &[], false).await;
    }

    #[tokio::test]
    async fn invalid_digest_is_removed() {
        rejected_body(0, &[0; 32], false).await;
    }

    #[tokio::test]
    async fn trailing_data_is_rejected() {
        let mut body = digest::digest(&digest::SHA256, b"").as_ref().to_vec();
        body.push(1);
        rejected_body(0, &body, false).await;
    }

    #[tokio::test]
    async fn concurrent_destination_creation_is_preserved() {
        rejected_body(0, digest::digest(&digest::SHA256, b"").as_ref(), true).await;
    }
}
