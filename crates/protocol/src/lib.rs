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
