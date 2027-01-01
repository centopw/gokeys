//! The daemon ↔ settings UI protocol.
//!
//! Wire format, per `docs/03-platform-migration.md` §6.1: a 6-byte prefix
//! (protocol version `u16`, payload length `u32`, both little endian) followed
//! by a [postcard] payload. Frames larger than [`MAX_FRAME_BYTES`] are refused
//! unread, and the version is checked before the payload is decoded, so a newer
//! UI can say "the daemon is older" instead of failing with a decode error.
//!
//! Rules that belong to these types:
//!
//! * the daemon is the single writer of settings: the UI sends a whole config,
//!   the daemon validates and replies with what it actually stored;
//! * the command surface is exactly [`Request`]; there is no ad-hoc RPC;
//! * a request that cannot be served answers [`IpcError`] instead of dropping
//!   the connection, so the UI can show the reason.

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use gokeys_core::{AppId, Config, ConvertOptions, Encoding, Language, Macro, MacroTable, Method};

use crate::apps::{AppEntry, AppTable};
use crate::Status;
use gokeys_smart::LearnedWord;

/// Protocol version. Bump on any breaking change to [`Request`] or [`Response`].
///
/// 2: the macro table, per-app table and clipboard conversion joined the
/// surface, and [`Request::Subscribe`] streams events instead of answering
/// [`IpcError::Unsupported`].
///
/// 3: [`Request::Shutdown`], so a second start can replace a wedged daemon
/// (`docs/01-liveness.md` §6 rule 11). A daemon from before it answers every
/// other request, so the mismatch is reported as a version, never as a decode
/// error.
///
/// 4: [`Request::QuitPredecessor`], the action behind the pause notice while
/// the app these names replaced still runs its engine (`SPEC.md` §1).
///
/// 5: [`Request::HoldHotkeys`], so the window can record a shortcut: the tap
/// swallows both chords, and a recorder that never saw ⌥Z was the reason a
/// person could not change it.
///
/// 6: [`Request::GetLearned`], [`Request::ForgetLearned`] and
/// [`Request::ClearLearned`], and the `learn_typing` setting.
pub const PROTOCOL_VERSION: u16 = 6;

/// What was learned from typing, for showing it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedWords {
    /// The words, the most often chosen first.
    pub words: Vec<LearnedWord>,
    /// A file that could not be read is still on the Mac, and may hold more of them.
    pub unreadable: bool,
}

/// Largest accepted frame, payload included.
///
/// A macro table is user data of unbounded size: a thousand long macros is a
/// few hundred kilobytes, which is still one frame. The limit is a guard against
/// a broken peer, not a budget for real content.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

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

    /// Encode the 6-byte prefix.
    pub fn to_bytes(self) -> [u8; 6] {
        let mut bytes = [0u8; 6];
        bytes[..2].copy_from_slice(&self.version.to_le_bytes());
        bytes[2..].copy_from_slice(&self.len.to_le_bytes());
        bytes
    }

    /// Decode the 6-byte prefix.
    pub fn from_bytes(bytes: [u8; 6]) -> Self {
        let version = u16::from_le_bytes([bytes[0], bytes[1]]);
        let len = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]);
        Self { version, len }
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
    /// Forget this bundle's grants and ask again (the stale-entry recovery).
    ResetPermission,
    /// The macro table the engine expands.
    GetMacros,
    /// Replace the macro table (the daemon writes `macros.json`).
    SetMacros(MacroTable),
    /// Add or replace one macro.
    SetMacro(Macro),
    /// Delete one macro by its trigger.
    RemoveMacro(String),
    /// The words learned from typing, whether learning is on or not.
    GetLearned,
    /// Forget one of them, as [`Request::GetLearned`] spells it.
    ForgetLearned(String),
    /// Forget everything learned, the file included.
    ClearLearned,
    /// The per-app language and charset table.
    GetApps,
    /// Add or replace one app's entry.
    SetApp {
        /// The application.
        app: AppId,
        /// What to remember for it.
        entry: AppEntry,
    },
    /// Forget one application.
    RemoveApp(AppId),
    /// The whole per-app table, replaced.
    SetApps(AppTable),
    /// Convert text with the convert tool's options; no clipboard involved.
    ConvertText {
        /// The text to convert.
        text: String,
        /// The conversion to apply.
        options: ConvertOptions,
    },
    /// Convert the clipboard in place (the quick-convert chord's action).
    ConvertClipboard,
    /// Subscribe to [`crate::Event`]s; the daemon streams them after the reply.
    Subscribe,
    /// Stop this daemon, releasing the lock so a replacement can start.
    ///
    /// Answered with [`Response::Status`] and then the process exits: the point
    /// of a takeover (`docs/01-liveness.md` §6 rule 11) is that a second start
    /// replaces a wedged daemon instead of being a silent no-op, and only the
    /// daemon itself can prove which pid belongs to it.
    Shutdown,
    /// Ask the engine that keeps goKeys paused to quit.
    ///
    /// goKeys pauses while another engine runs, because two engines type every
    /// letter twice; this is the action behind the window's notice, and it is
    /// the only way a person can clear the pause without quitting that app by
    /// hand. The pause in force names the engine: the app these names replaced
    /// is asked through its lock, the legacy OpenKey app through its own polite
    /// terminate. Answered with [`Response::Ok`] when the request was sent.
    QuitPredecessor,
    /// Hold both chords off, or let them go, for the window's shortcut recorder.
    ///
    /// While held, neither chord fires and every key passes through, so the
    /// window sees the shortcut it is recording. `true` starts the hold and
    /// `false` ends it; the daemon also ends it by itself after 15 s, because a
    /// window that dies while recording must not leave the toggle dead.
    /// Answered with [`Response::Ok`].
    HoldHotkeys(bool),
}

/// What the daemon answers.
///
/// The variants are flat rather than boxed: a reply is built once per request
/// and this is the wire shape postcard derives, so the size difference costs
/// nothing on the hot path (which never builds a `Response`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    /// Reply to [`Request::Status`] and to [`Request::ResetPermission`].
    Status(Status),
    /// Reply to [`Request::GetConfig`] and to every successful write.
    Config(Config),
    /// Reply to [`Request::GetMacros`] and to every successful macro write.
    Macros(MacroTable),
    /// Reply to [`Request::GetLearned`] and to every successful deletion.
    Learned(LearnedWords),
    /// Reply to [`Request::GetApps`] and to every successful app write.
    Apps(AppTable),
    /// One `Event`, streamed after the [`Request::Subscribe`] reply.
    Event(crate::Event),
    /// The converted text ([`Request::ConvertText`]), or what the clipboard
    /// conversion did ([`Request::ConvertClipboard`]).
    Converted {
        /// The result, when the conversion produced text.
        text: Option<String>,
        /// Whether the clipboard had something to convert.
        converted: bool,
    },
    /// The request succeeded and has no payload.
    Ok,
    /// The request failed.
    Error(IpcError),
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcError {
    /// The request is not implemented in this build.
    ///
    /// Nothing answers this any more: it stays in the protocol so a UI built
    /// against an older daemon can still decode the one reply that daemon sent.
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

/// A framing or decoding failure.
#[derive(Debug)]
pub enum FrameError {
    /// The socket failed.
    Io(io::Error),
    /// The peer speaks another protocol version.
    Version {
        /// Version this side speaks.
        daemon: u16,
        /// Version the peer's header declared.
        peer: u16,
    },
    /// The declared length exceeded [`MAX_FRAME_BYTES`].
    TooLarge(u32),
    /// The payload was not a valid message.
    Decode(String),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Io(error) => write!(f, "{error}"),
            FrameError::Version { daemon, peer } => {
                write!(f, "protocol version {peer} is not {daemon}")
            }
            FrameError::TooLarge(len) => write!(
                f,
                "frame of {len} bytes exceeds the {MAX_FRAME_BYTES} byte limit"
            ),
            FrameError::Decode(error) => write!(f, "cannot decode the frame: {error}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        FrameError::Io(error)
    }
}

/// Encode one complete frame: header plus postcard payload.
pub fn encode_frame<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    let payload =
        postcard::to_allocvec(message).map_err(|error| FrameError::Decode(error.to_string()))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(
            u32::try_from(payload.len()).unwrap_or(u32::MAX),
        ));
    }
    let header = Header {
        version: PROTOCOL_VERSION,
        len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
    };
    let mut frame = Vec::with_capacity(6 + payload.len());
    frame.extend_from_slice(&header.to_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Decode one complete frame produced by [`encode_frame`].
pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    if frame.len() < 6 {
        return Err(FrameError::Decode(
            "frame is shorter than its header".to_owned(),
        ));
    }
    let mut header_bytes = [0u8; 6];
    header_bytes.copy_from_slice(&frame[..6]);
    let header = Header::from_bytes(header_bytes);
    if header.version != PROTOCOL_VERSION {
        return Err(FrameError::Version {
            daemon: PROTOCOL_VERSION,
            peer: header.version,
        });
    }
    if header.len as usize > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(header.len));
    }
    let payload = &frame[6..];
    if payload.len() != header.len as usize {
        return Err(FrameError::Decode(format!(
            "header declares {} bytes, frame carries {}",
            header.len,
            payload.len()
        )));
    }
    postcard::from_bytes(payload).map_err(|error| FrameError::Decode(error.to_string()))
}

/// Write one message as a frame.
pub fn write_message<W: Write, T: Serialize>(
    writer: &mut W,
    message: &T,
) -> Result<(), FrameError> {
    let frame = encode_frame(message)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

/// Read one message from a frame on `reader`.
pub fn read_message<R: Read, T: DeserializeOwned>(reader: &mut R) -> Result<T, FrameError> {
    let mut header_bytes = [0u8; 6];
    reader.read_exact(&mut header_bytes)?;
    let header = Header::from_bytes(header_bytes);
    if header.version != PROTOCOL_VERSION {
        return Err(FrameError::Version {
            daemon: PROTOCOL_VERSION,
            peer: header.version,
        });
    }
    if header.len as usize > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(header.len));
    }
    let mut payload = vec![0u8; header.len as usize];
    reader.read_exact(&mut payload)?;
    postcard::from_bytes(&payload).map_err(|error| FrameError::Decode(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_round_trips() {
        let header = Header {
            version: PROTOCOL_VERSION,
            len: 42,
        };
        assert_eq!(Header::from_bytes(header.to_bytes()), header);
        assert!(header.is_compatible());
        assert!(!Header {
            version: PROTOCOL_VERSION + 1,
            len: 0
        }
        .is_compatible());
        assert!(!Header {
            version: PROTOCOL_VERSION,
            len: u32::try_from(MAX_FRAME_BYTES + 1).expect("fits")
        }
        .is_compatible());
    }

    #[test]
    fn a_request_round_trips_through_a_frame() {
        let request = Request::SetMethod(Method::Vni);
        let frame = encode_frame(&request).expect("encodes");
        assert_eq!(decode_frame::<Request>(&frame).expect("decodes"), request);
        // The pause notice's one action travels the same way.
        let request = Request::QuitPredecessor;
        let frame = encode_frame(&request).expect("encodes");
        assert_eq!(decode_frame::<Request>(&frame).expect("decodes"), request);
    }

    #[test]
    fn a_stream_carries_many_frames() {
        let mut buffer = Vec::new();
        write_message(&mut buffer, &Request::Status).expect("write first");
        write_message(&mut buffer, &Request::SetLanguage(Language::English)).expect("write second");

        let mut cursor = std::io::Cursor::new(buffer);
        assert_eq!(
            read_message::<_, Request>(&mut cursor).expect("first"),
            Request::Status
        );
        assert_eq!(
            read_message::<_, Request>(&mut cursor).expect("second"),
            Request::SetLanguage(Language::English)
        );
    }

    #[test]
    fn another_version_is_named_as_such_not_a_decode_error() {
        let mut frame = encode_frame(&Request::Status).expect("encodes");
        frame[..2].copy_from_slice(&(PROTOCOL_VERSION + 1).to_le_bytes());
        match decode_frame::<Request>(&frame) {
            Err(FrameError::Version { daemon, peer }) => {
                assert_eq!(daemon, PROTOCOL_VERSION);
                assert_eq!(peer, PROTOCOL_VERSION + 1);
            }
            other => panic!("expected a version error, got {other:?}"),
        }
    }

    #[test]
    fn an_oversized_frame_is_refused_before_reading_a_payload() {
        let header = Header {
            version: PROTOCOL_VERSION,
            len: u32::try_from(MAX_FRAME_BYTES + 1).expect("fits"),
        };
        let mut cursor = std::io::Cursor::new(header.to_bytes().to_vec());
        match read_message::<_, Request>(&mut cursor) {
            Err(FrameError::TooLarge(len)) => {
                assert_eq!(len as usize, MAX_FRAME_BYTES + 1)
            }
            other => panic!("expected an oversize error, got {other:?}"),
        }
    }
}
