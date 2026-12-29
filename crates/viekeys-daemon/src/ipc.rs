//! The daemon ↔ settings UI protocol. Types only: no socket, no accept loop yet.
//!
//! The wire format `docs/03-platform-migration.md` §6.1 picks is a versioned,
//! length-prefixed message over a Unix domain socket (macOS/Linux) or a named
//! pipe (Windows), serialized with postcard. [`Header`] is that prefix; the
//! payload encoding lands with the server, which is why this module carries no
//! serialization code yet — only the shapes a client and a server must agree on.
//!
//! Rules the server will have to keep, recorded here because they belong to
//! these types:
//!
//! * the version is checked before the payload is decoded, so a newer UI can
//!   show "daemon is older" instead of a decode error;
//! * a frame larger than [`MAX_FRAME_BYTES`] is refused unread;
//! * the daemon is the single writer of settings: the UI sends a whole config,
//!   the daemon validates and replies with what it actually stored.

use serde::{Deserialize, Serialize};
use viekeys_core::{Config, Encoding, Language, Method};

use crate::Status;

/// Protocol version. Bump on any breaking change to [`Request`] or [`Response`].
pub const PROTOCOL_VERSION: u16 = 1;

/// Largest accepted frame, payload included.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// The frame prefix: `version` then payload length, both little endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// [`PROTOCOL_VERSION`] of the sender.
    pub version: u16,
    /// Payload length in bytes.
    pub len: u32,
}

impl Header {
    /// True when this header came from a compatible peer.
    pub fn is_compatible(&self) -> bool {
        self.version == PROTOCOL_VERSION && self.len as usize <= MAX_FRAME_BYTES
    }
}

/// What the UI asks the daemon for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Current status snapshot.
    Status,
    /// The active configuration.
    GetConfig,
    /// Replace the whole configuration (the daemon validates it).
    SetConfig(Config),
    /// Switch the input method.
    SetMethod(Method),
    /// Switch the output encoding.
    SetEncoding(Encoding),
    /// Switch Vietnamese/English mode.
    SetLanguage(Language),
    /// Re-read the config from disk.
    Reload,
    /// Subscribe to [`crate::Event`]s; the daemon streams them after the reply.
    Subscribe,
}

/// What the daemon answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    /// Reply to [`Request::Status`].
    Status(Status),
    /// Reply to [`Request::GetConfig`] and to every successful write.
    Config(Config),
    /// The request succeeded and has no payload.
    Ok,
    /// The request failed.
    Error(IpcError),
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcError {
    /// The request is not implemented in this build (e.g. `Subscribe` before the
    /// event stream exists).
    Unsupported,
    /// The peer's [`Header::version`] does not match ours.
    VersionMismatch {
        /// What we speak.
        daemon: u16,
        /// What the peer speaks.
        peer: u16,
    },
    /// The frame was larger than [`MAX_FRAME_BYTES`].
    FrameTooLarge,
    /// The config was rejected; the string is for the log.
    Rejected(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::{Config as CoreConfig, Platform};
    use viekeys_platform::NullTransport;

    #[test]
    fn headers_are_checked_before_use() {
        let good = Header {
            version: PROTOCOL_VERSION,
            len: 512,
        };
        assert!(good.is_compatible());
        assert!(!Header {
            version: PROTOCOL_VERSION + 1,
            len: 0
        }
        .is_compatible());
        assert!(!Header {
            version: PROTOCOL_VERSION,
            len: MAX_FRAME_BYTES as u32 + 1
        }
        .is_compatible());
    }

    #[test]
    fn responses_carry_a_status_snapshot() {
        let daemon =
            crate::Daemon::new(NullTransport, CoreConfig::legacy_defaults(Platform::MacOs));
        let response = Response::Status(daemon.status());
        match response {
            Response::Status(status) => {
                assert_eq!(status.method, Method::Telex);
                assert_eq!(status.encoding, Encoding::Unicode);
                assert_eq!(status.language, Language::Vietnamese);
            }
            other => panic!("unexpected response {other:?}"),
        }
    }
}
