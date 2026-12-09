use std::net::SocketAddrV4;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

mod frame;
pub use frame::{LIMIT, check_size};

pub const ALPN: &[u8] = b"nexrelay/file/1";
pub const SERVER_NAME: &str = "receiver.nexrelay.invalid";
pub const SECRET_LEN: usize = 32;
pub const INVITE_LIMIT: usize = 8192;
pub const RECEIVED: &[u8] = b"stored";
pub const SHARE_ALPN: &[u8] = b"nexrelay/share/1";
pub const PAIR_ALPN: &[u8] = b"nexrelay/pair/1";
pub const SHARE_SERVICE: &str = "_nexrelay._udp.local.";
pub const SHARE_PORT: u16 = 46272;
pub const FRAME_LIMIT: usize = 32768;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub name: String,
    pub certificate: Vec<u8>,
}

impl Peer {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 96
                && !self.name.chars().any(char::is_control),
            "invalid device name"
        );
        ensure!(
            !self.certificate.is_empty() && self.certificate.len() <= 2048,
            "invalid device certificate"
        );
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Share {
    Probe,
    Text { text: String },
    File { name: String },
}

impl Share {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Probe => {}
            Self::Text { text } => ensure!(
                !text.trim().is_empty() && text.len() <= 4096,
                "text must contain 1–4096 bytes"
            ),
            Self::File { name } => ensure!(
                !name.trim().is_empty()
                    && name.len() <= 255
                    && !name
                        .chars()
                        .any(|c| c.is_control() || matches!(c, '/' | '\\')),
                "invalid display filename"
            ),
        }
        Ok(())
    }
}

// The invitation is a bearer credential. Avoid Debug and Display.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    pub version: u8,
    pub address: SocketAddrV4,
    pub certificate: Vec<u8>,
    pub secret: [u8; SECRET_LEN],
}

impl Invitation {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= INVITE_LIMIT, "oversized invitation");
        // A serde error can include input values. Keep credentials out of diagnostics.
        let invite: Self = serde_json::from_slice(bytes)
            .map_err(|_| anyhow::anyhow!("invalid invitation encoding"))?;
        ensure!(invite.version == 1, "unsupported invitation version");
        ensure!(
            !invite.address.ip().is_unspecified() && invite.address.port() != 0,
            "invitation requires a reachable address and port"
        );
        ensure!(!invite.certificate.is_empty(), "missing TLS certificate");
        Ok(invite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_is_bounded_and_versioned() {
        let mut invite = Invitation {
            version: 1,
            address: "127.0.0.1:42".parse().unwrap(),
            certificate: vec![1],
            secret: [2; SECRET_LEN],
        };
        assert!(Invitation::parse(&serde_json::to_vec(&invite).unwrap()).is_ok());
        invite.version = 2;
        assert!(Invitation::parse(&serde_json::to_vec(&invite).unwrap()).is_err());
        assert!(Invitation::parse(&vec![0; INVITE_LIMIT + 1]).is_err());
    }
}
