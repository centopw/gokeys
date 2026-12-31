//! goKeys core: the Vietnamese input engine.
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
//! The transformation engine is ported: [`Engine::feed`] is a faithful port of
//! `vKeyHandleEvent` and its helpers, pinned by the 503 vectors in
//! `docs/harness/golden.json` (`tests/golden.rs` replays them).
//!
//! Around it sit the parts of the legacy engine app that are not per-key:
//! [`convert::convert`] (the bulk converter), [`MacroTable`] with the legacy
//! file formats, [`SmartSwitch`], and [`Config`], the single settings document
//! the daemon and the settings window share.
//!
//! # Modules
//!
//! | module | legacy source | state |
//! |---|---|---|
//! | [`key`] | `platforms/*.h` keycodes | done |
//! | [`edit`] | `DataType.h` `vKeyHookState` | done |
//! | [`method`] / [`encoding`] | `vInputType` / `vCodeTable` | done |
//! | [`config`] | the 13 engine globals + host settings | done |
//! | [`convert`] | `ConvertTool.cpp` convert tool | done |
//! | [`legacy`] | `NSUserDefaults` / registry import | done |
//! | [`macro_table`] | `Macro.cpp` macros, `.txt` and blob import | done |
//! | [`smart_switch`] | `SmartSwitchKey.cpp` | done |
//! | [`engine`] | `Engine.cpp` `vKeyHandleEvent` | done |
//! | [`transform`] | `Engine.cpp:1055 handleMainKey` | done |
//! | [`spelling`] | `Engine.cpp:176 checkSpelling` | done |
//! | [`encode`] | `Engine.cpp:501 getCharacterCode` | done |
//! | [`cell`] | `DataType.h` cell flags | done |
//! | `tables` | `Vietnamese.cpp` | generated |

#![deny(missing_docs)]

pub mod config;
pub mod convert;
pub mod edit;
pub mod encoding;
pub mod engine;
pub mod key;
pub mod legacy;
pub mod macro_table;
pub mod method;
pub mod smart_switch;

mod cell;
mod encode;
mod spelling;
mod tables;
mod transform;

pub use config::{Config, Language, Platform, SCHEMA_VERSION};
pub use convert::{convert, CaseChange, ConvertOptions};
pub use edit::{Edit, Ext, Replay};
pub use encoding::Encoding;
pub use engine::{BracketWord, Engine, InFlight};
pub use key::{Code, Key, Modifiers};
pub use macro_table::{Macro, MacroTable};
pub use method::Method;
pub use smart_switch::{AppId, LegacyBlobError, SmartSwitch};
