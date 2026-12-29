//! The spelling gate: may this word be transformed at all?
//!
//! Not ported yet. Home of the legacy `Engine.cpp:176 checkSpelling()`, which
//! returns whether the vowels and the consonant layout are plausible Vietnamese
//! (`docs/02-input-pipeline.md` §6), including the known quirks in §6.1 that the
//! golden vectors pin:
//!
//! * the gate accepts a few unspellable words and rejects a few spellable ones;
//! * `vAllowConsonantZFWJ` widens the consonant table;
//! * the gate is consulted on every transformation and temporarily disabled by
//!   `vTempOffSpellChecking` / `vSetCheckSpelling`, which the engine must undo on
//!   the next session.
