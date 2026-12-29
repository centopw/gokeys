//! VieKeys core: the Vietnamese input engine.
//!
//! Pure Rust. No OS types, no I/O, no globals — every keystroke in, one
//! [`Edit`] out, so the whole engine is testable and fuzzable on any host.
//!
//! # Shape of the API
//!
//! ```text
//! transport (per OS) --Key--> Engine::feed --Edit--> transport (per OS)
//! ```
//!
//! The engine never decides *how* text reaches the focused field: it says
//! "delete N characters, insert this string, optionally replay the key" and
//! the transport turns that into `CGEventTapPostEvent`, `SendInput`,
//! `insertText:`, `CommitText` or nothing. That seam keeps the macOS
//! fake-IME-vs-IMK and Windows hook-vs-TSF decisions inside one crate.
//!
//! # Status
//!
//! This crate is a scaffold. Types, config, legacy settings import and the
//! macro / smart-switch tables are real and tested; [`Engine::feed`] is
//! [`todo!`] because the transformation port is the next slice. Behaviour is
//! pinned by `docs/harness/golden.json` (503 vectors) and
//! `tests/golden.rs` replays it once the transform lands.
//!
//! # Modules
//!
//! | module | legacy source | state |
//! |---|---|---|
//! | [`key`] | `platforms/*.h` keycodes | done |
//! | [`edit`] | `DataType.h` `vKeyHookState` | done |
//! | [`method`] / [`encoding`] | `vInputType` / `vCodeTable` | done |
//! | [`config`] | the 13 engine globals + host settings | done |
//! | [`legacy`] | `NSUserDefaults` / registry import | done |
//! | [`macro_table`] | `Macro.cpp` | table only |
//! | [`smart_switch`] | `SmartSwitchKey.cpp` | table only |
//! | [`engine`] | `Engine.cpp` | scaffold |
//! | [`transform`] | `Engine.cpp:1055 handleMainKey` | to port |
//! | [`spelling`] | `Engine.cpp:176 checkSpelling` | to port |
//! | [`encode`] | `Engine.cpp:501 getCharacterCode` | to port |

#![deny(missing_docs)]

pub mod config;
pub mod edit;
pub mod encoding;
pub mod engine;
pub mod key;
pub mod legacy;
pub mod macro_table;
pub mod method;
pub mod smart_switch;

mod encode;
mod spelling;
mod transform;

pub use config::{Config, Language, Platform, SCHEMA_VERSION};
pub use edit::{Edit, Ext, Replay};
pub use encoding::Encoding;
pub use engine::Engine;
pub use key::{Code, Key, Modifiers};
pub use macro_table::{Macro, MacroTable};
pub use method::Method;
pub use smart_switch::{AppId, LegacyBlobError, SmartSwitch};
