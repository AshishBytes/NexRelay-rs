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
pub const FRAME_LIMIT: usize = 262_144;
pub const CLIPBOARD_LIMIT: usize = 65_536;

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteRoot {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteEntry {
    pub id: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderListing {
    pub root_id: String,
    pub folder_id: Option<String>,
    pub entries: Vec<RemoteEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Share {
    Probe,
    Text {
        text: String,
    },
    File {
        name: String,
    },
    Clipboard {
        text: String,
    },
    DownloadHandoff {
        url: String,
        filename: Option<String>,
        bytes_done: u64,
        total_bytes: Option<u64>,
        resumable: bool,
    },
    ListRoots,
    ListFolder {
        root_id: String,
        folder_id: Option<String>,
    },
    PullFile {
        root_id: String,
        file_id: String,
    },
}

fn validate_display_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.len() <= 255
            && name != "."
            && name != ".."
            && !name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\')),
        "invalid display filename"
    );
    Ok(())
}

fn validate_opaque_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control),
        "invalid remote identifier"
    );
    Ok(())
}

/// Sanitize an untrusted remote display filename for safe local creation inside a unique directory.
pub fn sanitize_local_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    let mut name = if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "shared-file".to_string()
    } else {
        trimmed.to_string()
    };
    let stem = name.split('.').next().unwrap_or("");
    let reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        name.insert(0, '_');
    }
    if name.len() > 180 {
        let mut end = 180;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        let trimmed_end = name.trim_end_matches(['.', ' ']).to_string();
        if trimmed_end.is_empty() {
            "shared-file".to_string()
        } else {
            trimmed_end
        }
    } else {
        name
    }
}

impl Share {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Probe | Self::ListRoots => {}
            Self::Text { text } => ensure!(
                !text.trim().is_empty() && text.len() <= 4096,
                "text must contain 1–4096 bytes"
            ),
            Self::Clipboard { text } => ensure!(
                !text.is_empty() && text.len() <= CLIPBOARD_LIMIT,
                "clipboard text must contain 1–65536 bytes"
            ),
            Self::File { name } => validate_display_name(name)?,
            Self::DownloadHandoff {
                url,
                filename,
                bytes_done,
                total_bytes,
                ..
            } => {
                let lower = url.to_ascii_lowercase();
                ensure!(
                    (lower.starts_with("http://") || lower.starts_with("https://"))
                        && url.len() <= 2048
                        && !url.chars().any(|c| c.is_control() || c.is_whitespace()),
                    "invalid download URL"
                );
                if let Some(name) = filename {
                    validate_display_name(name)?;
                }
                if let Some(total) = total_bytes {
                    ensure!(bytes_done <= total, "downloaded bytes exceed total");
                }
            }
            Self::ListFolder { root_id, folder_id } => {
                validate_opaque_id(root_id)?;
                if let Some(id) = folder_id {
                    validate_opaque_id(id)?;
                }
            }
            Self::PullFile { root_id, file_id } => {
                validate_opaque_id(root_id)?;
                validate_opaque_id(file_id)?;
            }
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

    #[test]
    fn share_validation_and_filename_sanitization() {
        assert!(
            Share::Clipboard {
                text: "hello".into()
            }
            .validate()
            .is_ok()
        );
        assert!(Share::Clipboard { text: "".into() }.validate().is_err());
        assert!(Share::File { name: "..".into() }.validate().is_err());
        assert!(
            Share::File {
                name: "a/b.png".into()
            }
            .validate()
            .is_err()
        );
        assert!(
            Share::DownloadHandoff {
                url: "https://example.com/file.zip".into(),
                filename: Some("file.zip".into()),
                bytes_done: 100,
                total_bytes: Some(200),
                resumable: true,
            }
            .validate()
            .is_ok()
        );
        assert!(
            Share::DownloadHandoff {
                url: "ftp://example.com/file.zip".into(),
                filename: None,
                bytes_done: 0,
                total_bytes: None,
                resumable: false,
            }
            .validate()
            .is_err()
        );
        assert!(
            Share::DownloadHandoff {
                url: "https://example.com/file.zip".into(),
                filename: None,
                bytes_done: 300,
                total_bytes: Some(200),
                resumable: true,
            }
            .validate()
            .is_err()
        );
        assert_eq!(
            sanitize_local_filename("../../Screenshot_2026.png"),
            "Screenshot_2026.png"
        );
        assert_eq!(sanitize_local_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_local_filename(".."), "shared-file");
    }
}
