//! The engine: one keystroke in, one [`Edit`] out.
//!
//! Scaffold only. [`Engine::feed`] is the seam the transformation port fills;
//! everything else (config, macro table, reset semantics) is already here so the
//! port lands behind a stable API.

use crate::config::Config;
use crate::edit::Edit;
use crate::key::Key;
use crate::macro_table::MacroTable;

/// The Vietnamese input engine.
///
/// Deterministic and side-effect free: the same sequence of keys and the same
/// [`Config`] always produce the same [`Edit`]s. The daemon owns one engine per
/// input session; the engine keeps the in-flight word, so it must never be
/// shared across apps without [`Engine::reset`].
#[derive(Clone, Debug)]
pub struct Engine {
    config: Config,
    macros: MacroTable,
}

impl Engine {
    /// A fresh engine with no in-flight word.
    pub fn new(config: Config) -> Self {
        Self {
            config,
            macros: MacroTable::new(),
        }
    }

    /// The active configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Replace the configuration.
    ///
    /// The engine keeps mutable spell-checking state (`vTempOffSpellChecking`
    /// restores the *previous* value on the next session), so the caller should
    /// reset the engine when the method or encoding changes rather than
    /// mid-word.
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
    }

    /// The macro table used for word-break expansion.
    pub fn macros(&self) -> &MacroTable {
        &self.macros
    }

    /// Replace the macro table.
    pub fn set_macros(&mut self, macros: MacroTable) {
        self.macros = macros;
    }

    /// Feed one key press and get the edit the transport must apply.
    ///
    /// # Panics
    ///
    /// Panics with `todo!` until the transformation port lands: the word model,
    /// spelling gate, mark placement and encoder are still to be written (the
    /// `transform`, `spelling` and `encode` modules, plus
    /// `docs/02-input-pipeline.md` §10). Behaviour is pinned by
    /// `docs/harness/golden.json`.
    pub fn feed(&mut self, key: Key) -> Edit {
        let _ = key;
        todo!("engine port in progress: docs/02-input-pipeline.md §10")
    }

    /// Drop the in-flight word. The host calls this on an app or window switch,
    /// on focus loss and after applying a smart-switch language change.
    pub fn reset(&mut self) {
        // TODO(engine-port): clear the word, key history, typing states, the
        // long-word / special-key latches and restore the pre-temp-off
        // spell-checking value, once the state type exists.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Platform;
    use crate::macro_table::Macro;

    #[test]
    fn new_engine_uses_the_given_config() {
        let config = Config::legacy_defaults(Platform::Windows);
        let engine = Engine::new(config.clone());
        assert_eq!(engine.config(), &config);
        assert!(engine.macros().is_empty());
    }

    #[test]
    fn config_and_macros_are_replaceable() {
        let mut engine = Engine::new(Config::default());
        let vni = Config {
            method: crate::Method::Vni,
            ..Config::default()
        };
        engine.set_config(vni.clone());
        assert_eq!(engine.config().method, crate::Method::Vni);

        engine.set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
        assert_eq!(engine.macros().len(), 1);
        engine.reset();
        assert_eq!(engine.macros().len(), 1, "reset keeps configuration");
    }
}
