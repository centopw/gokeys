//! The transformation path: what a main key does to the in-flight word.
//!
//! Not ported yet. This module is the home of the legacy
//! `Engine.cpp:1055 handleMainKey()` and its helpers, whose contract is
//! `docs/02-input-pipeline.md` §7 (with the bug catalogue in §7.7 that must be
//! preserved, not "fixed"):
//!
//! * `z`, `[`, `]` toggle restore / spelling and are handled before anything else;
//! * `d` closes a `đ`;
//! * mark keys (§7.3) place a tone, with `handleModernMark` vs `handleOldMark`
//!   deciding where the mark lands on `oa`/`oe`/`uy`;
//! * `a`, `e`, `o`, `w` insert vowel modifiers, including double-`w`
//!   (`insertW`, §7.1);
//! * `checkGrammar` (§7.4) re-arranges the word late;
//! * `checkQuickConsonant` (§7.5) and `vQuickTelex` (§7.6) rewrite doubled
//!   consonants.
//!
//! Everything here returns an [`crate::Edit`]; nothing here knows a keycode.
