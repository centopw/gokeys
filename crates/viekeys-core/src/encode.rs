//! The encoder: packed word to bytes.
//!
//! Not ported yet. Home of the legacy `Engine.cpp:501 getCharacterCode()`, which
//! turns a packed word cell into one or two `u16` units according to
//! `vCodeTable` (`docs/02-input-pipeline.md` §8):
//!
//! * Unicode: one `u16` per character;
//! * Unicode compound: base character plus a separate combining mark, which is
//!   why a character can occupy two platform units;
//! * TCVN3, VNI Windows, CP1258: one byte per character, sent as a `u16` unit.
//!
//! The generated const tables (`_codeTable[5]`, `_unicodeCompoundMark`,
//! `_characterMap` and its inverse, all from `Vietnamese.cpp`) belong in
//! `tables/` and must be generated from the C++ source, not retyped: one wrong
//! entry changes output silently.
