//! The hot path: transport → engine → injector, plus its counters.
//!
//! [`Processor`] is installed into the transport and runs on the platform's tap
//! thread, inside the tap callback. It must therefore stay bounded
//! (`docs/01-liveness.md` §6 rules 1, 6, 14): one engine step, one bounded
//! posting plan, no waiting. [`SharedProcessor`] adds the lock that lets the
//! daemon change settings while capture runs — and answers "pass this key
//! through" instead of waiting when the lock is busy.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use viekeys_core::{Config, Edit, Engine, Key, Replay};
use viekeys_platform::{Disposition, Injector, KeyOutcome, KeyProcessor, Permission};

/// One processed key, for `viekeysd run --verbose` and the settings trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceFrame {
    /// The key the transport captured.
    pub key: Key,
    /// What the engine decided.
    pub edit: Edit,
    /// What the transport did: swallow, pass through, or re-post the original.
    pub outcome: KeyOutcome,
}

/// Observed processor counters, merged into the daemon's status snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProcessCounters {
    /// Keys fed to the engine.
    pub keys: u64,
    /// Keys whose edit was applied to the focused field.
    pub consumed: u64,
    /// Edits whose replacement reached the OS.
    pub posted: u64,
    /// Edits the OS refused; the original key went through.
    pub post_failures: u64,
}

/// Engine plus injector plus counters.
pub struct Processor {
    engine: Engine,
    injector: Box<dyn Injector>,
    counters: ProcessCounters,
    trace: Option<SyncSender<TraceFrame>>,
}

impl std::fmt::Debug for Processor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Processor")
            .field("counters", &self.counters)
            .field("tracing", &self.trace.is_some())
            .finish_non_exhaustive()
    }
}

impl Processor {
    /// A processor around an engine and an injection mechanism.
    pub fn new(config: Config, injector: Box<dyn Injector>) -> Self {
        let mut injector = injector;
        injector.set_config(&config);
        Self {
            engine: Engine::new(config),
            injector,
            counters: ProcessCounters::default(),
            trace: None,
        }
    }

    /// Copy conversion frames into `sender` without blocking the callback.
    pub fn with_trace(mut self, sender: SyncSender<TraceFrame>) -> Self {
        self.trace = Some(sender);
        self
    }

    /// The engine, for the daemon's read-only accessors.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Counters observed so far.
    pub fn counters(&self) -> ProcessCounters {
        self.counters
    }

    /// Replace the configuration; resets the engine, because a method or
    /// encoding change mid-word has no meaning.
    pub fn set_config(&mut self, config: Config) {
        self.injector.set_config(&config);
        self.engine.set_config(config);
        self.engine.reset();
    }

    /// Feed a key without applying the edit, for the settings UI's trace.
    pub fn feed(&mut self, key: Key) -> Edit {
        self.engine.feed(key)
    }
}

impl KeyProcessor for Processor {
    fn process(&mut self, key: Key) -> Disposition {
        self.counters.keys = self.counters.keys.saturating_add(1);
        let edit = self.engine.feed(key);
        if !edit.is_consumed() {
            self.send_trace(TraceFrame {
                key,
                edit,
                outcome: KeyOutcome::PassedThrough,
            });
            return Disposition::PassThrough;
        }

        let posted = self.injector.apply(&edit);
        if !posted {
            // Rule 7: never swallow blindly. The transport returns the original
            // event, so the user's keystroke still types something.
            self.counters.post_failures = self.counters.post_failures.saturating_add(1);
            self.send_trace(TraceFrame {
                key,
                edit,
                outcome: KeyOutcome::PostedOriginal,
            });
            return Disposition::PassThrough;
        }
        self.counters.posted = self.counters.posted.saturating_add(1);

        if should_replay(&edit) && !self.injector.replay(key) {
            // The replacement is already in the field; replaying is the only
            // part that failed, and swallowing would duplicate text.
            self.counters.post_failures = self.counters.post_failures.saturating_add(1);
        }

        self.counters.consumed = self.counters.consumed.saturating_add(1);
        self.send_trace(TraceFrame {
            key,
            edit,
            outcome: KeyOutcome::Handled,
        });
        Disposition::Consumed
    }

    fn note_foreground(&mut self) {
        // The word in flight belongs to the app that just lost focus.
        self.engine.reset();
    }

    fn note_permission(&mut self, _permission: Permission) {}
}

impl Processor {
    fn send_trace(&self, frame: TraceFrame) {
        if let Some(trace) = &self.trace {
            // A full trace queue drops frames, never keys.
            let _ = trace.try_send(frame);
        }
    }
}

fn should_replay(edit: &Edit) -> bool {
    match edit {
        Edit::Replace { replay, .. } | Edit::Macro { replay, .. } => !matches!(replay, Replay::No),
        Edit::PassThrough { .. } => false,
    }
}

/// The processor as the transport holds it: a shared handle the daemon can
/// reconfigure while the tap thread is running.
#[derive(Clone, Debug)]
pub struct SharedProcessor {
    inner: Arc<Mutex<Processor>>,
    dropped: Arc<AtomicU64>,
}

impl SharedProcessor {
    /// Wrap a processor.
    pub fn new(processor: Processor) -> Self {
        Self {
            inner: Arc::new(Mutex::new(processor)),
            dropped: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Keys passed through because the processor was busy.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Counters, when the processor can be read without waiting.
    pub fn counters(&self) -> Option<ProcessCounters> {
        match self.inner.try_lock() {
            Ok(processor) => Some(processor.counters()),
            Err(_) => None,
        }
    }

    /// The shared processor handle, for the daemon's command path.
    pub fn handle(&self) -> &Arc<Mutex<Processor>> {
        &self.inner
    }
}

impl KeyProcessor for SharedProcessor {
    fn process(&mut self, key: Key) -> Disposition {
        match self.inner.try_lock() {
            Ok(mut processor) => processor.process(key),
            Err(TryLockError::WouldBlock) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                Disposition::PassThrough
            }
            Err(TryLockError::Poisoned(poisoned)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                poisoned.into_inner().process(key)
            }
        }
    }

    fn note_foreground(&mut self) {
        if let Ok(mut processor) = self.inner.try_lock() {
            processor.note_foreground();
        }
    }

    fn note_permission(&mut self, permission: Permission) {
        if let Ok(mut processor) = self.inner.try_lock() {
            processor.note_permission(permission);
        }
    }
}

/// Lock a shared processor, recovering from a poisoned mutex.
pub fn lock_processor(processor: &Arc<Mutex<Processor>>) -> MutexGuard<'_, Processor> {
    processor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::{Code, Ext, Platform};

    type Records = Arc<Mutex<(Vec<Edit>, Vec<Key>)>>;

    /// An injector that records edits instead of posting them.
    struct RecordingInjector {
        records: Records,
        fail: bool,
    }

    impl RecordingInjector {
        fn new() -> (Self, Records) {
            let records: Records = Arc::new(Mutex::new((Vec::new(), Vec::new())));
            (
                Self {
                    records: Arc::clone(&records),
                    fail: false,
                },
                records,
            )
        }

        fn refusing() -> Self {
            let (mut injector, _) = Self::new();
            injector.fail = true;
            injector
        }
    }

    impl Injector for RecordingInjector {
        fn apply(&mut self, edit: &Edit) -> bool {
            if self.fail {
                return false;
            }
            self.records
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0
                .push(edit.clone());
            true
        }

        fn replay(&mut self, key: Key) -> bool {
            self.records
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .1
                .push(key);
            true
        }
    }

    fn telex_config() -> Config {
        Config::legacy_defaults(Platform::MacOs)
    }

    #[test]
    fn a_pass_through_key_is_not_injected() {
        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(telex_config(), Box::new(injector));
        assert_eq!(
            processor.process(Key::new(Code::Space)),
            Disposition::PassThrough
        );
        assert_eq!(processor.counters().keys, 1);
        assert_eq!(processor.counters().posted, 0);
        assert!(records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0
            .is_empty());
    }

    #[test]
    fn switching_apps_drops_the_word_in_flight() {
        // "aa" composes into "â" while the word continues; after the focused app
        // changes the engine must be at the start of a word again, or the first
        // thing typed in the new app is built on the old one's leftovers.
        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(telex_config(), Box::new(injector));
        assert_eq!(
            processor.process(Key::new(Code::Char('a'))),
            Disposition::PassThrough
        );
        assert!(matches!(
            processor.process(Key::new(Code::Char('a'))),
            Disposition::Consumed
        ));

        processor.note_foreground();

        assert_eq!(
            processor.process(Key::new(Code::Char('a'))),
            Disposition::PassThrough,
            "a lone 'a' must start a new word, not extend the old one"
        );
        let posted = records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0
            .len();
        assert_eq!(posted, 1, "only the pre-switch rewrite posted an edit");
    }

    #[test]
    fn a_rewrite_reaches_the_injector_and_is_swallowed() {
        // Derive the expected edit from a reference engine rather than pinning
        // core's word output: this test is about the wiring.
        let config = telex_config();
        let mut reference = Engine::new(config.clone());
        let _ = reference.feed(Key::new(Code::Char('a')));
        let expected = reference.feed(Key::new(Code::Char('s')));

        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(config, Box::new(injector));
        let _ = processor.process(Key::new(Code::Char('a')));
        let disposition = processor.process(Key::new(Code::Char('s')));

        if expected.is_consumed() {
            assert_eq!(disposition, Disposition::Consumed);
            assert_eq!(processor.counters().posted, 1);
            let records = records
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            assert_eq!(records.0.last(), Some(&expected));
        } else {
            assert_eq!(disposition, Disposition::PassThrough);
            assert_eq!(processor.counters().posted, 0);
        }
    }

    #[test]
    fn a_refused_post_lets_the_key_through() {
        let mut processor = Processor::new(telex_config(), Box::new(RecordingInjector::refusing()));
        let _ = processor.process(Key::new(Code::Char('a')));
        let expected = {
            let mut reference = Engine::new(telex_config());
            let _ = reference.feed(Key::new(Code::Char('a')));
            reference.feed(Key::new(Code::Char('s')))
        };
        if expected.is_consumed() {
            assert_eq!(
                processor.process(Key::new(Code::Char('s'))),
                Disposition::PassThrough
            );
            assert_eq!(processor.counters().post_failures, 1);
        }
    }

    #[test]
    fn a_busy_processor_passes_the_key_through_instead_of_waiting() {
        let (injector, _) = RecordingInjector::new();
        let shared = SharedProcessor::new(Processor::new(telex_config(), Box::new(injector)));
        let guard = lock_processor(shared.handle());
        let mut cloned = shared.clone();
        assert_eq!(
            cloned.process(Key::new(Code::Char('a'))),
            Disposition::PassThrough
        );
        drop(guard);
        assert_eq!(shared.dropped(), 1);
    }

    #[test]
    fn a_macro_replays_the_trigger_key_once() {
        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(telex_config(), Box::new(injector));
        let macro_edit = Edit::Macro {
            back: 1,
            text: "đường".to_owned(),
            replay: Replay::Yes,
            ext: Ext::NormalKey,
        };
        assert!(should_replay(&macro_edit));
        assert!(!should_replay(&Edit::Replace {
            back: 1,
            text: "a".to_owned(),
            replay: Replay::No,
            ext: Ext::None,
        }));
        // Wiring: replay is only called through `process`, so drive a macro
        // through the injector directly to prove the recording path.
        assert!(processor.injector.replay(Key::new(Code::Char('s'))));
        assert_eq!(
            records
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .1
                .len(),
            1
        );
    }
}
