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
use std::time::{Duration, Instant};

use gokeys_core::{
    Code, Config, Edit, Encoding, Engine, Ext, InFlight, Key, Language, Modifiers, Replay,
};
use gokeys_platform::{AppId, Disposition, Injector, KeyOutcome, KeyProcessor, Permission};

use crate::apps::{self, AppAction, AppEntry, AppTable, UseOptions};
use crate::hotkey::{Chord, Hotkeys, SMART_FLIP};
use crate::smart::{separator_of, SmartTyping};
use gokeys_smart::{Learned, Typed};

/// Something the tap callback learned that the daemon must act on off the hot
/// path: persist a change, or touch the clipboard.
///
/// The callback never does file or pasteboard I/O (`docs/01-liveness.md` §6
/// rules 1 and 6); it queues one of these and the run loop drains them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// The user toggled Vietnamese/English with the switch chord.
    ///
    /// No language travels with it: the engine already holds the new mode (the
    /// chord fired against it on the hot path), and a queued copy of an older
    /// mode would undo a second press that landed while this one waited. The
    /// daemon mirrors what the engine holds when it drains this.
    ///
    /// The APP travels with it: the switch belongs to the app it was made in,
    /// and by the time the queue is drained the person may be in another one.
    /// `remember_current_app` used the daemon's idea of the frontmost app, which
    /// is exactly what is stale at that moment.
    Language {
        /// The app the chord fired in.
        app: Option<AppId>,
        /// The mode the switch produced, at the moment it fired.
        ///
        /// This is what the app's `apps.json` entry records: by the time the
        /// queue is drained, another app may have restored a different mode, and
        /// saving that one for this app would be the opposite of remembering.
        language: Language,
        /// The charset in force when it fired (a switch never changes it, but
        /// the entry stores the pair).
        encoding: Encoding,
    },
    /// The user fired the convert chord: convert the clipboard in place.
    QuickConvert,
    /// The frontmost app changed and the per-app decision was applied to this
    /// engine here, on the hot path.
    ///
    /// The tap only ever calls the processor, so this event is the *only* way
    /// the daemon learns what the switch did: without it, `Daemon::config` stays
    /// on the old mode and the next config write pushes the stale language back
    /// into the engine.
    AppEntered {
        /// The app that came forward.
        app: AppId,
        /// Language now in force, after the app's entry was applied.
        language: Language,
        /// Charset now in force.
        encoding: Encoding,
        /// Every key passes through in this app.
        excluded: bool,
        /// The app had no entry and one was recorded at the state in force.
        recorded: bool,
    },
}

/// The system's own counts of the events that could have been the person's
/// real intent while a modifier-only chord was held: a key typed into another
/// app, a click, or a scroll that this tap never saw.
///
/// A `⌃⇧` press is a gesture only if NOTHING else happened between the press and
/// the release. macOS delivers ⌘Tab, Raycast's keys and the like to other
/// processes; a shortcut there still leaves the person's fingers on ⌃⇧, and
/// firing the V/E switch after a ⌘Tab is the bug the reports name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCounters {
    /// `kCGEventKeyDown` count.
    pub key_down: u32,
    /// `kCGEventFlagsChanged` count (modifier presses, other than our gesture).
    pub flags_changed: u32,
    /// The three mouse-down counts summed.
    pub mouse_down: u32,
    /// `kCGEventScrollWheel` count.
    pub scroll: u32,
}

impl InputCounters {
    /// Did anything happen besides this gesture?
    ///
    /// This is the ONLY thing that cancels a shortcut. "A key arrived here" is
    /// not enough: ⌘Tab and Raycast consume their keys before this tap can see
    /// them, and a click inside another app is swallowed the same way.
    ///
    /// `flags_delivered` is how many `flagsChanged` events THIS tap handled
    /// since `earlier` was taken, the gesture's own included. That makes the
    /// modifier count readable: the window server already counted the release
    /// (and, when our sample landed before it, the press too), so a clean
    /// gesture's `flags_changed` grows by one more than the events we delivered.
    ///
    /// Two more means a modifier event this tap never saw. One more is left
    /// alone: it is indistinguishable from the sample landing before the system
    /// counted that same press, and the must-fix is that a clean `⌃⇧` fires
    /// (`verifier #342`, measured on macOS). A foreign modifier press on its own
    /// is also what typing in a secure field looks like, and the key that always
    /// goes with a real shortcut is counted strictly.
    pub fn moved_since(self, earlier: Self, flags_delivered: u32) -> bool {
        // Keys, clicks and scrolls are strict: no gesture of ours produces one.
        if self.key_down != earlier.key_down
            || self.mouse_down != earlier.mouse_down
            || self.scroll != earlier.scroll
        {
            return true;
        }
        // Wrapping: the counter is a `u32` the window server keeps, not ours.
        let grown = self.flags_changed.wrapping_sub(earlier.flags_changed);
        grown > flags_delivered.saturating_add(1)
    }
}

/// The counters as the window server reports them right now.
///
/// Cheap (four exported calls, no locks) and called only on a modifier press and
/// release, never per key. `0` everywhere off macOS, where no chord can fire on
/// a bare modifier release in the first place.
fn system_input_counters() -> InputCounters {
    #[cfg(target_os = "macos")]
    {
        let state = gokeys_macos::ffi::K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE;
        let count = |event_type: u32| unsafe {
            gokeys_macos::ffi::CGEventSourceCounterForEventType(state, event_type)
        };
        InputCounters {
            key_down: count(gokeys_macos::ffi::K_CG_EVENT_KEY_DOWN),
            flags_changed: count(gokeys_macos::ffi::K_CG_EVENT_FLAGS_CHANGED),
            // Every button's DOWN: 1 left, 3 right, 25 other (middle). The
            // paired ups and the drags are left out on purpose — a mouse that
            // merely moves must not cancel a gesture, a click must.
            mouse_down: count(1).saturating_add(count(3)).saturating_add(count(25)),
            scroll: count(22), // kCGEventScrollWheel
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        InputCounters::default()
    }
}

/// The `HAS_BEEP` side of a chord: the mode-change sound, silence elsewhere.
///
/// Started from the main queue, never from the tap callback: `NSSound` is
/// AppKit, and no player may block the key that asked for it.
fn switch_sound(language: Language) {
    #[cfg(target_os = "macos")]
    gokeys_macos::menu::play_switch_sound(language);
    #[cfg(not(target_os = "macos"))]
    let _ = language;
}

/// One processed key, for `gokeysd run --verbose` and the settings trace.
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
    /// Macros actually expanded into the field (an applied `Edit::Macro`).
    pub macros_expanded: u64,
    /// Vietnamese/English switches, counted wherever the language really changes.
    pub language_switches: u64,
}

/// Engine plus injector plus counters.
pub struct Processor {
    engine: Engine,
    injector: Box<dyn Injector>,
    counters: ProcessCounters,
    trace: Option<SyncSender<TraceFrame>>,
    hotkeys: Hotkeys,
    host: Option<SyncSender<HostEvent>>,
    /// The run loop's thread, woken when a host event is queued: the daemon
    /// sleeps for a whole tick otherwise, and a switch waited that long.
    wake: Option<Arc<std::thread::Thread>>,
    /// When the window's shortcut recorder stops holding the chords off; `None`
    /// when nothing holds them.
    hold_until: Option<Instant>,
    /// A modifier went down and no key has arrived since: only then is a bare
    /// modifier a gesture (`OpenKey.mm:619-621`).
    modifier_press: bool,
    /// The system's own input counters when the gesture started, and how they
    /// are read. A key, click or scroll that another app or macOS took first
    /// never reaches this tap, so "no key arrived here" is not proof the person
    /// did nothing: the counter says so. `None` while no gesture is in flight.
    gesture_counters: Option<InputCounters>,
    /// How many `flagsChanged` events this tap handled since that sample: the
    /// ones the counter may legitimately show, the gesture's own release among
    /// them.
    gesture_flags: u32,
    /// Where the counters come from. A field so a test can inject them.
    counters_probe: fn() -> InputCounters,
    /// The per-app table, as a snapshot: deciding for one key must not read a
    /// file or wait for the daemon's lock.
    apps: AppTable,
    /// `use_smart_switch_key` and `remember_encoding`.
    app_rules: UseOptions,
    /// True while the frontmost app is excluded: every key passes through.
    excluded: bool,
    /// The app whose entry is in force, for the exclusion test above.
    current_app: Option<AppId>,
    /// Smart typing, loaded when `config.smart_typing` is on: the word lists,
    /// the sentence so far and the word the flip key can still change. `None`
    /// when the setting is off, and then no key behaves differently.
    smart: Option<SmartTyping>,
    /// Another app holds Secure Input (a password prompt): the OS drops what
    /// this daemon posts, and a field that hides its text is the last place to
    /// rewrite a word. Set by the run loop from the transport's health.
    secure_input: bool,
    /// Smart typing put a `[` back in front of a number (`a[0`), so the bracket
    /// that closes it is a bracket too.
    open_index: bool,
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
        let smart = config.smart_typing.then(|| {
            let mut smart = SmartTyping::new();
            smart.set_method(smart_method(&config));
            smart.set_learning(config.learn_typing);
            smart
        });
        Self {
            app_rules: UseOptions {
                use_language: config.use_smart_switch_key,
                use_encoding: config.remember_encoding,
            },
            hotkeys: Hotkeys::from_config(&config),
            engine: Engine::new(engine_config(&config)),
            injector,
            counters: ProcessCounters::default(),
            trace: None,
            host: None,
            wake: None,
            hold_until: None,
            modifier_press: false,
            gesture_counters: None,
            gesture_flags: 0,
            counters_probe: system_input_counters,
            apps: AppTable::new(),
            excluded: false,
            current_app: None,
            smart,
            secure_input: false,
            open_index: false,
        }
    }

    /// Replace the per-app table this processor decides with.
    pub fn set_apps(&mut self, apps: AppTable) {
        self.excluded = self
            .current_app
            .as_ref()
            .is_some_and(|app| apps.is_excluded(app));
        self.apps = apps;
    }

    /// True while every key in the frontmost app passes through untouched.
    pub fn is_excluded(&self) -> bool {
        self.excluded
    }

    /// The per-app table this processor holds, as it is now.
    ///
    /// The processor records a first-sight app on the hot path; the daemon's
    /// copy learns about it from the queued event. Handing the daemon's older
    /// table back before that event is drained would forget the record, so
    /// `push_apps` merges this in first.
    pub fn apps(&self) -> &AppTable {
        &self.apps
    }

    /// Queue host events (language switches, quick convert) for the run loop.
    pub fn with_host_events(mut self, sender: SyncSender<HostEvent>) -> Self {
        self.host = Some(sender);
        self
    }

    /// The thread that drains the queue, woken as soon as one event is queued.
    ///
    /// Without it the run loop sleeps a whole tick after the key: a switch that
    /// the person does not see land within a tenth of a second looks missed,
    /// and a second press then flips the mode back.
    pub fn with_wake(mut self, thread: Arc<std::thread::Thread>) -> Self {
        self.wake = Some(thread);
        self
    }

    /// Wake the run loop: an event it must act on was just queued.
    pub fn wake_run_loop(&mut self, thread: Arc<std::thread::Thread>) {
        self.wake = Some(thread);
    }

    /// Read the system input counters from somewhere else. A test injects them;
    /// shipping code uses [`system_input_counters`].
    pub fn with_counter_probe(mut self, probe: fn() -> InputCounters) -> Self {
        self.counters_probe = probe;
        self
    }

    /// Hold both chords off, or release them, for the window's recorder.
    ///
    /// Bounded by [`HOLD_TIMEOUT`] so a window that dies mid-recording cannot
    /// leave the toggle dead: the hold outlives nothing.
    pub fn hold_hotkeys(&mut self, hold: bool) {
        self.hold_hotkeys_for(hold, HOLD_TIMEOUT);
    }

    /// The same, with the window chosen: the expiry is what a test needs to
    /// reach without sleeping fifteen seconds.
    pub fn hold_hotkeys_for(&mut self, hold: bool, window: Duration) {
        self.hold_until = hold.then(|| Instant::now() + window);
    }

    /// True while the recorder holds the chords and the hold has not run out.
    fn holding(&mut self) -> bool {
        match self.hold_until {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                self.hold_until = None;
                false
            }
            None => false,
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

    /// Whether smart typing is loaded: the word lists are the one thing that is
    /// only in memory while the setting is on.
    pub fn smart_typing(&self) -> bool {
        self.smart.is_some()
    }

    /// Counters observed so far.
    pub fn counters(&self) -> ProcessCounters {
        self.counters
    }

    /// Replace the configuration; resets the engine, because a method or
    /// encoding change mid-word has no meaning.
    pub fn set_config(&mut self, config: Config) {
        self.app_rules = UseOptions {
            use_language: config.use_smart_switch_key,
            use_encoding: config.remember_encoding,
        };
        // The language can change without the chord: the menu, the window, the
        // CLI and a per-app restore all arrive here. Counting in one place keeps
        // the number honest whatever changed it.
        if self.engine.config().language != config.language {
            self.counters.language_switches = self.counters.language_switches.saturating_add(1);
        }
        self.injector.set_config(&config);
        self.hotkeys = Hotkeys::from_config(&config);
        // Turning smart typing on loads the word lists here, off the key path
        // and once; turning it off frees them. The sentence it remembered
        // belonged to a setting that is no longer in force.
        match (config.smart_typing, self.smart.is_some()) {
            (true, false) => self.smart = Some(SmartTyping::new()),
            (false, true) => self.smart = None,
            _ => {}
        }
        if let Some(smart) = self.smart.as_mut() {
            smart.set_method(smart_method(&config));
            smart.clear();
            smart.set_learning(config.learn_typing);
        }
        self.engine.set_config(engine_config(&config));
        self.engine.reset();
    }

    /// What typing taught; `None` unless smart typing and learning are both on.
    pub fn learned(&self) -> Option<&Learned> {
        self.smart.as_ref()?.learned()
    }

    /// Forget a word.
    pub fn forget_learned(&mut self, word: &str) {
        if let Some(smart) = self.smart.as_mut() {
            smart.forget(word);
        }
    }

    /// What was learned is still to be written.
    pub fn learned_unsaved(&mut self) {
        if let Some(smart) = self.smart.as_mut() {
            smart.learned_unsaved();
        }
    }

    /// Go on from what was learned before. Does nothing while learning is off.
    pub fn set_learned(&mut self, learned: Learned) {
        if let Some(smart) = self.smart.as_mut() {
            smart.set_learned(learned);
        }
    }

    /// Was anything learned since this was last asked?
    pub fn learned_changed(&mut self) -> bool {
        self.smart
            .as_mut()
            .is_some_and(SmartTyping::learned_changed)
    }

    /// The chords currently configured.
    pub fn hotkeys(&self) -> Hotkeys {
        self.hotkeys
    }

    /// Replace the macro table the engine expands.
    pub fn set_macros(&mut self, macros: gokeys_core::MacroTable) {
        self.engine.set_macros(macros);
    }

    /// Fire a matched chord: act, then the sound that says it fired.
    fn fire(&mut self, action: HotkeyAction, chord: Chord) {
        match action {
            HotkeyAction::Switch => {
                self.counters.language_switches = self.counters.language_switches.saturating_add(1);
                // The sentence was in the other language: the flip's table
                // stays (it is per word), the sentence does not.
                if let Some(smart) = self.smart.as_mut() {
                    smart.clear();
                }
                let mut config = self.engine.config().clone();
                config.language = match config.language {
                    Language::Vietnamese => Language::English,
                    Language::English => Language::Vietnamese,
                };
                // The word in flight belonged to the old mode (`startNewSession`
                // in the legacy `switchLanguage`).
                self.injector.set_config(&config);
                self.engine.set_config(config.clone());
                self.engine.reset();
                // The sound names the mode the person is in now, so it is
                // queued after the switch and never instead of it.
                if chord.beep {
                    switch_sound(config.language);
                }
                self.queue(HostEvent::Language {
                    app: self.current_app.clone(),
                    language: config.language,
                    encoding: config.encoding,
                });
            }
            HotkeyAction::Convert => {
                if chord.beep {
                    switch_sound(self.engine.config().language);
                }
                self.queue(HostEvent::QuickConvert);
            }
        }
    }

    /// Hand one event to the run loop and wake it: the queue alone would sit
    /// there until the next tick.
    fn queue(&self, event: HostEvent) {
        let Some(host) = &self.host else {
            return;
        };
        // A full queue drops the event, never the key.
        if host.try_send(event).is_ok() {
            if let Some(wake) = &self.wake {
                wake.unpark();
            }
        }
    }

    /// Feed a key without applying the edit, for the settings UI's trace.
    pub fn feed(&mut self, key: Key) -> Edit {
        self.engine.feed(key)
    }

    /// The word the break key is about to end, read before the key is fed:
    /// smart typing's input, and nothing when the setting is off, the mode is
    /// English, the field may be a password or the key ends no word.
    fn word_at_break(&mut self, key: &Key) -> Option<InFlight> {
        if self.smart.is_none()
            || self.secure_input
            || self.engine.config().encoding != Encoding::Unicode
            || self.engine.config().language != Language::Vietnamese
            || !may_end_a_word(key)
        {
            return None;
        }
        let mut word = self.engine.in_flight()?;
        // A word the field no longer holds (a second separator after it) is not
        // this key's: deciding it again would count it twice in the sentence.
        //
        // Two shapes cannot be decided at all, whatever the word lists say:
        // a macro expansion still under the keys (the trigger is gone from the
        // field, so `btw <<(` holds `by the wa` under `bt`), and a word that
        // reached the engine's buffer, whose front has spilled out of it
        // (`tieengs` and 27 more letters came back as `ếng…`). In the one
        // charset smart typing works in, the field's count is the word's.
        let shown = word.composed.chars().count();
        let typed = word.keys.chars().count();
        if shown > typed || typed >= MAX_WORD_KEYS || word.on_field == 0 {
            return None;
        }
        word.composed = text_on_field(self.engine.config(), &word)?;
        Some(word)
    }

    /// Smart typing for a word a bracket opens (`[test]`, `a[0]`).
    ///
    /// Telex types `ơ` for the bracket and composes what follows as part of that
    /// word, so an English word there loses letters (`[Garfield]` ended as
    /// `[Gaìeld]`). The word behind the bracket is decided like any other; when it
    /// is English, the bracket and the keys go back as typed. A Vietnamese word is
    /// left to the engine, which splits those itself (`[tooi` is `[tôi`).
    ///
    /// `true` when the key is on the field already: a closing bracket goes there
    /// with the word, because on its own it would type `ư`.
    fn settle_bracket(&mut self, key: &Key) -> bool {
        let open_index = std::mem::take(&mut self.open_index);
        if self.smart.is_none()
            || self.secure_input
            || self.engine.config().encoding != Encoding::Unicode
            || self.engine.config().language != Language::Vietnamese
            || self.engine.config().method != gokeys_core::Method::Telex
            || !may_end_a_word(key)
        {
            return false;
        }
        let closes = match key.code {
            Code::Char(c @ (']' | '}')) => Some(c),
            _ => None,
        };
        if let (true, Some(closing)) = (open_index, closes) {
            return self.post_replacement(0, &closing.to_string());
        }
        let digit = matches!(key.code, Code::Char(c) if c.is_ascii_digit());
        self.open_index = open_index && digit;
        // `a[` is one word to the engine, with the bracket's `ơ` at its end.
        let text = if digit && self.engine.in_flight().is_some_and(|word| ends_open(&word)) {
            Some((1, "[".to_owned()))
        } else {
            let word = self.engine.bracket_word(closes.is_some());
            // After a space the bracket is no longer the word's.
            word.filter(|word| word.on_field > 0).and_then(|word| {
                if word.keys.is_empty() {
                    let bare = digit && word.closing.is_none();
                    return bare.then(|| (word.on_field, word.mark.to_string()));
                }
                let macros = self.engine.config().use_macro
                    && !self.engine.macros().is_empty()
                    && self.engine.macros().lookup(&word.keys, true).is_some();
                if macros || word.keys.len() >= MAX_WORD_KEYS {
                    return None;
                }
                let (composed, _) = typed_alone(self.engine.config(), &word.keys);
                // The engine parts a consonant from the bracket's vowel and composes on,
                // but not another vowel (`[anhr` is `ởanh`).
                let vowel = word
                    .keys
                    .starts_with(|c: char| "aeiouyw".contains(c.to_ascii_lowercase()));
                let smart = self.smart.as_mut()?;
                let shown = match smart.in_brackets(word.keys, composed.clone()) {
                    None if vowel => composed,
                    shown => shown?,
                };
                let closing = word.closing.into_iter().chain(closes).collect::<String>();
                Some((word.on_field, format!("{}{shown}{closing}", word.mark)))
            })
        };
        let Some((back, text)) = text else {
            return self.close_brackets(key, closes);
        };
        let posted = self.post_replacement(u16::try_from(back).unwrap_or(u16::MAX), &text);
        if posted {
            // What the field holds is plain text now, and none of it is a word
            // the engine may still change.
            self.engine.reset();
            self.open_index = digit;
            let open = text.chars().next().filter(|c| matches!(c, '[' | '{'));
            if let (Some(smart), Some(open), false) =
                (&mut self.smart, open, text.ends_with([']', '}']))
            {
                smart.brackets.opened(open, &text);
            }
        }
        posted && closes.is_some()
    }

    /// Put a pair of brackets back where the field shows its vowels (`[ ]` is `ơ ư`).
    ///
    /// Most pairs are only known when the key after the closing bracket comes, because
    /// `]` may also start `ướt`. `closes` is the key itself when it is one: nothing
    /// Vietnamese is written `ơư` or `2ư`, so there the pair is known at once, and
    /// `true` says that the key is on the field already.
    fn close_brackets(&mut self, key: &Key, closes: Option<char>) -> bool {
        let word = self.engine.in_flight().filter(|word| word.on_field > 0);
        let Some(smart) = self.smart.as_mut() else {
            return false;
        };
        // Nor is `ư` written after another vowel, and as one it would move the tone of
        // the word (`của` to `cuả`). Only `giư` is.
        let whole = word.as_ref().is_some_and(|word| {
            let keys = word.keys.to_ascii_lowercase();
            keys.contains(['a', 'e', 'i', 'o', 'u', 'y']) && !keys.starts_with("gi")
        });
        let pair = match closes {
            Some(close) => smart.brackets.closed_by(close).filter(|pair| {
                let last = pair.inner.chars().last();
                last.is_none_or(|c| c.is_ascii_digit() || "\"')]}".contains(c))
                    || (whole && !pair.vowel)
            }),
            // `][t` goes on as `ướt`.
            None if matches!(key.code, Code::Char('[' | '{')) => None,
            None => smart.brackets.closed(),
        };
        let Some(pair) = pair else {
            return false;
        };
        let mut inner = pair.inner;
        let shown = inner.chars().count();
        let letters = inner.trim_end_matches(char::is_alphabetic).len();
        if letters < inner.len() {
            // `[a, b]`, and not `[ơn thư`.
            let Some((keys, vowel)) = word
                .filter(|word| {
                    !pair.vowel && (closes.is_some() || !smart.is_vietnamese(&word.composed))
                })
                .and_then(|word| {
                    let count = word.composed.chars().count();
                    Some(match closes {
                        Some(_) => (word.keys, count),
                        None => (word.keys.strip_suffix(pair.close)?.to_owned(), count - 1),
                    })
                })
            else {
                return false;
            };
            let (composed, _) = typed_alone(self.engine.config(), &keys);
            if inner[letters..].chars().count() != vowel {
                return false;
            }
            let word = smart
                .in_brackets(keys, composed.clone())
                .unwrap_or(composed);
            inner.replace_range(letters.., &word);
        } else if pair.vowel && !inner.contains(|c: char| c.is_ascii_digit() || "\"':=".contains(c))
        {
            // `ơ thế ư` is a sentence, `[ name ]` is not.
            let mut words = inner.split(|c: char| !c.is_alphabetic());
            if words.any(|word| word.chars().count() > 1 && smart.is_vietnamese(word)) {
                return false;
            }
        }
        let back = shown + 1 + usize::from(closes.is_none());
        let text = format!("{}{inner}{}", pair.open, pair.close);
        if !self.post_replacement(u16::try_from(back).unwrap_or(u16::MAX), &text) {
            return false;
        }
        // What the field holds is plain text now.
        self.engine.reset();
        if let Some(smart) = self.smart.as_mut() {
            smart.brackets.settled();
            smart.clear_flip();
            smart.leave_before();
            smart.separated_by(pair.close);
            smart.passed(Some(pair.close));
        }
        closes.is_some()
    }

    /// Did the key just fed end the word? The engine keeps an ended word for a
    /// Backspace restore with nothing of it left on the field, so "no
    /// characters of it there" is what says the key ended it.
    ///
    /// A character that only joins the word (`[`, `-`) leaves those characters
    /// on the field, and then the word is not this key's to decide.
    fn word_ended(&mut self) -> bool {
        self.engine
            .in_flight()
            .is_none_or(|word| word.on_field == 0)
    }

    /// Decide the word the break ended and put the answer on the field. Only
    /// called when the key's edit let the character through: a macro, or the
    /// engine's own restore, owns the break and its word.
    fn settle_break(&mut self, word: InFlight, separator: Option<String>) {
        let short = self
            .learned()
            .and_then(|_| without_second_press(&word.keys))
            .map(|keys| Typed {
                keys: keys.to_owned(),
                composed: typed_alone(self.engine.config(), keys).0,
                undone: None,
            });
        let Some(at_break) = self
            .smart
            .as_mut()
            .map(|smart| smart.at_break(word, separator))
        else {
            return;
        };
        let replaced = match at_break.replace_with.as_deref() {
            Some(text) => {
                let posted = self.post_replacement(at_break.back, text);
                if posted {
                    // The field no longer shows the word the break saved, and
                    // its saved count would delete the wrong characters on a
                    // Backspace over the separator.
                    self.engine.forget_last_saved_word();
                }
                posted
            }
            None => false,
        };
        if let Some(smart) = self.smart.as_mut() {
            smart.settled(at_break, replaced, short);
        }
    }

    /// The flip key: the other reading of the word the last break decided.
    ///
    /// The word is only remembered as flipped once the post reached the field:
    /// a refused flip leaves everything as it was, so the next one asks for the
    /// same reading again instead of the opposite of one nobody saw.
    fn flip_last_word(&mut self) -> Disposition {
        let flip = self.smart.as_ref().and_then(SmartTyping::flip);
        let Some(flip) = flip else {
            // Nothing to flip, or the other reading is already on the field.
            // The chord is still ours: it must not reach the application.
            return Disposition::Consumed;
        };
        if self.post_replacement(flip.back, &flip.text) {
            if flip.forget {
                self.engine.forget_last_saved_word();
            }
            if let Some(smart) = self.smart.as_mut() {
                smart.flipped(flip);
            }
        }
        Disposition::Consumed
    }

    /// Secure Input came on or went off. While it is on the OS drops what this
    /// daemon posts, and the field belongs to an app that asked for its text to
    /// be hidden: smart typing does nothing there at all.
    pub fn note_secure_input(&mut self, on: bool) {
        self.secure_input = on;
        if on {
            if let Some(smart) = self.smart.as_mut() {
                smart.clear();
            }
        }
    }

    /// The injector's three ways to the field, each remembered for the brackets on it.
    fn apply(&mut self, edit: &Edit) -> bool {
        let applied = self.injector.apply(edit);
        if let Some(smart) = self.smart.as_mut().filter(|_| applied) {
            smart.brackets.edited(edit);
        }
        applied
    }

    fn passed_through(&mut self, key: Key, ext: Ext) {
        self.injector.passed_through(key, ext);
        if let Some(smart) = self.smart.as_mut() {
            smart.brackets.typed(&key);
        }
    }

    fn replay(&mut self, key: Key) -> bool {
        let replayed = self.injector.replay(key);
        if let Some(smart) = self.smart.as_mut().filter(|_| replayed) {
            smart.brackets.typed(&key);
        }
        replayed
    }

    /// Post a replacement the engine did not produce (smart typing's answer),
    /// through the injector and counted like any other post.
    ///
    /// A refused post changes nothing: the word keeps what the engine composed,
    /// and its history entry is still the truth.
    fn post_replacement(&mut self, back: u16, text: &str) -> bool {
        // `NormalKey`, like the engine's own restore at a word break: the
        // browser autocomplete workaround is skipped for `GrammarRewrite`, and
        // in an address bar with a suggestion selected the first Backspace then
        // removes the suggestion instead of the word (`verifier #438` item 4).
        let edit = Edit::Replace {
            back,
            text: text.to_owned(),
            replay: Replay::No,
            ext: Ext::NormalKey,
        };
        if self.apply(&edit) {
            self.counters.posted = self.counters.posted.saturating_add(1);
            true
        } else {
            self.counters.post_failures = self.counters.post_failures.saturating_add(1);
            false
        }
    }
}

/// The engine's word buffer: past these keys its saved word no longer describes
/// the field (the front spills into a side buffer), and a correction that
/// counts the visible word would delete a letter the person typed.
const MAX_WORD_KEYS: usize = 32;

/// What the word's keys put on the field, or `None` when something else stands
/// among them.
///
/// A correction deletes this text and types `keys`, so both must describe the
/// same characters of the field. They do not after a shortcut the word was
/// joined to (`ko/card`: keys `kocard`, word `cảd`). The keys typed into an
/// empty engine tell: same word, and the same count on the field.
///
/// The engine can put a letter of the word outside it (`week`: word `êk`, field
/// `ưêk`), so the text is read off that empty field and not from the word.
/// What stands before the word (`(test`) may only make the count larger.
fn text_on_field(config: &Config, word: &InFlight) -> Option<String> {
    let (field, mut engine) = typed_alone(config, &word.keys);
    let alone = engine.in_flight()?;
    let length = field.chars().count();
    (alone.composed == word.composed && alone.on_field == length && word.on_field >= length)
        .then_some(field)
}

/// Is this word's last key a `[` that typed an `ơ` (`a[`)?
fn ends_open(word: &InFlight) -> bool {
    word.keys.ends_with('[') && word.composed.ends_with('ơ')
}

/// `car` for `carr`: the keys without the last one, when it was pressed twice.
fn without_second_press(keys: &str) -> Option<&str> {
    let mut from_the_end = keys.char_indices().rev();
    let (at, last) = from_the_end.next()?;
    let (_, before) = from_the_end.next()?;
    last.eq_ignore_ascii_case(&before).then(|| &keys[..at])
}

/// What `keys` put on an empty field, and the engine that put it there. No
/// shortcut expands.
fn typed_alone(config: &Config, keys: &str) -> (String, Engine) {
    let mut config = config.clone();
    config.use_macro = false;
    let mut engine = Engine::new(config);
    let mut field = String::new();
    for c in keys.chars() {
        let shift = c.is_uppercase() || "~!@#$%^&*()_+{}|:\"<>?".contains(c);
        let edit = engine.feed(Key::new(Code::Char(c)).with_mods(gokeys_core::Modifiers {
            shift,
            ..gokeys_core::Modifiers::NONE
        }));
        for _ in 0..edit.back() {
            field.pop();
        }
        field.push_str(edit.text().unwrap_or_default());
        let replayed = match &edit {
            Edit::PassThrough { .. } => true,
            Edit::Replace { replay, .. } | Edit::Macro { replay, .. } => *replay != Replay::No,
        };
        if replayed {
            field.push(c);
        }
    }
    (field, engine)
}

/// True when the key may end a word, for the gate that keeps the engine call off
/// the hot path: a letter never does, and everything else may (the engine has
/// the last word — [`Engine::in_flight`] and [`Processor::word_ended`] answer
/// for it). The unit test `every_break_the_engine_takes_is_a_candidate` keeps
/// this list honest if the engine's own break set changes.
fn may_end_a_word(key: &Key) -> bool {
    match key.code {
        Code::Space | Code::Return | Code::Tab | Code::Escape => true,
        Code::Char(c) => !c.is_alphabetic(),
        _ => false,
    }
}

/// How smart typing reads the keys: only VNI writes its marks in digits.
fn smart_method(config: &Config) -> gokeys_smart::Method {
    match config.method {
        gokeys_core::Method::Vni => gokeys_smart::Method::Vni,
        _ => gokeys_smart::Method::Telex,
    }
}

/// The configuration the engine sees.
///
/// Smart typing decides the word break with the word lists, so the engine's own
/// "put the keys back" policy is off while it is on: one policy for the break is
/// what keeps the two from fighting (`gokeys-smart` measured its numbers with
/// that policy off). With smart typing off this is the caller's config, byte for
/// byte, so nothing about the engine changes.
fn engine_config(config: &Config) -> Config {
    let mut config = config.clone();
    if config.smart_typing
        && config.encoding == Encoding::Unicode
        && config.language == Language::Vietnamese
    {
        config.restore_if_wrong_spelling = false;
    }
    config
}

/// How long the window may hold the chords off. A window that dies while
/// recording must not leave the toggle dead, so the hold is never permanent.
const HOLD_TIMEOUT: Duration = Duration::from_secs(15);

/// What a matched chord does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyAction {
    Switch,
    Convert,
}

impl KeyProcessor for Processor {
    fn process(&mut self, key: Key) -> Disposition {
        // The window's shortcut recorder is listening: the key is its, both
        // chords stay off, and no gesture survives the hold.
        if self.holding() {
            self.modifier_press = false;
            self.gesture_counters = None;
            self.gesture_flags = 0;
            return Disposition::PassThrough;
        }

        // Any key ends a bare-modifier gesture: the modifiers-only chord needs
        // the modifiers held with nothing typed in between (`OpenKey.mm:619`).
        self.modifier_press = false;

        if let Some(chord) = self.hotkeys.switch {
            if chord.matches_key(&key) {
                self.fire(HotkeyAction::Switch, chord);
                return Disposition::Consumed;
            }
        }
        if let Some(chord) = self.hotkeys.convert {
            if chord.matches_key(&key) {
                self.fire(HotkeyAction::Convert, chord);
                return Disposition::Consumed;
            }
        }
        // The flip key owns its chord only while smart typing is doing something
        // in this app: loaded, Vietnamese mode, not an excluded app (which is
        // promised every key), not a password prompt. In every other state the
        // chord is a shortcut like any other, and the key goes where it went
        // before the feature existed (`verifier #438` item 3).
        if self.smart.is_some()
            && !self.secure_input
            && !self.excluded
            && self.engine.config().language == Language::Vietnamese
            && SMART_FLIP.matches_key(&key)
        {
            return self.flip_last_word();
        }
        let inside = !self.word_ended();
        if let Some(smart) = self.smart.as_mut() {
            // The word the flip could still change belonged to the last break;
            // any other key settles the sentence elsewhere. A modifier alone is
            // part of the flip chord itself and changes nothing.
            match key.code {
                Code::Left | Code::Right | Code::Up | Code::Down | Code::Escape => smart.clear(),
                // `Unknown` is where Home, End and the forward Delete arrive.
                Code::Backspace | Code::Unknown(_) => {
                    smart.clear_flip();
                    smart.leave_before();
                    if key.code == Code::Backspace {
                        smart.backspace(inside);
                    } else {
                        smart.caret_lost();
                    }
                }
                _ => smart.clear_flip(),
            }
        }

        // An excluded application gets every key untouched. Nothing is fed, so
        // the injector's bookkeeping is not told either: the field never saw a
        // character this engine produced.
        if self.excluded {
            return Disposition::PassThrough;
        }

        // A shortcut chord (Cmd+C, Ctrl+Left, Option+Z) belongs to the OS. The
        // tap delivers these too, because the toggle hotkey is one of them.
        //
        // A shortcut still ENDS the word, even though the engine never sees it:
        // the legacy host fed `otherControlKey` through `on_word_break`
        // (`Engine.cpp:1322`), which clears the typed characters. Without this,
        // `a`, Cmd+V pasting "xyz", `s` rewrites across the paste and deletes
        // the z. The two-code charsets need the bookkeeping cleared too, which
        // is what `Ext::WordBreak` tells the injector.
        if key.is_shortcut() {
            self.engine.reset();
            self.injector.new_session();
            self.passed_through(key, Ext::WordBreak);
            if let Some(smart) = self.smart.as_mut() {
                smart.clear();
            }
            return Disposition::PassThrough;
        }
        self.counters.keys = self.counters.keys.saturating_add(1);
        if let Some(smart) = self.smart.as_mut() {
            smart.brackets.typing(&key, !inside);
        }
        if self.settle_bracket(&key) {
            self.counters.consumed = self.counters.consumed.saturating_add(1);
            return Disposition::Consumed;
        }
        let at_break = self.word_at_break(&key);
        let edit = self.engine.feed(key);
        let inside = !self.word_ended();
        // A word this key ended is heard when it is settled, and a key that only put a
        // mark on it (VNI's digits) parts nothing.
        let settles = at_break.is_some() && !edit.is_consumed() && !inside;
        if may_end_a_word(&key) && !settles && !(edit.is_consumed() && inside) {
            if let Some(smart) = self.smart.as_mut() {
                smart.passed(separator_of(&key).and_then(|mark| mark.chars().next()));
            }
        }
        if may_end_a_word(&key) && (at_break.is_none() || edit.is_consumed()) {
            // A second separator, a bracket, a macro that expanded: the word
            // before is no longer one space away from the one being typed.
            if let Some(smart) = self.smart.as_mut() {
                smart.leave_before();
                if let Code::Char(mark) = key.code {
                    smart.separated_by(mark);
                }
            }
        }
        if !edit.is_consumed() {
            // Smart typing decides the word this key ends. The key's own text
            // is the OS's (it is not consumed), so the correction goes first:
            // the field holds the word, and the separator lands after it.
            if let Some(word) = at_break {
                // The correction is posted before this key's own character is
                // let through, so `back` counts the word alone and the
                // separator lands after it.
                if self.word_ended() {
                    self.settle_break(word, separator_of(&key));
                }
            }
            // The OS types this character; the injector still has to remember
            // it, or the next replacement deletes the wrong count (VNI Windows
            // and Unicode compound take two Backspaces per character).
            self.passed_through(key, edit.ext());
            self.send_trace(TraceFrame {
                key,
                edit,
                outcome: KeyOutcome::PassedThrough,
            });
            return Disposition::PassThrough;
        }

        let posted = self.apply(&edit);
        if !posted {
            // Rule 7: never swallow blindly. The transport returns the original
            // event, so the user's keystroke still types something.
            //
            // The field now holds something the engine did not write, so both
            // sides must forget the word: the engine, or the next key composes
            // on top of text that is not there (`toans` with a refused post for
            // `s` then `f` gave `tooàn`); the injector, because the caret is no
            // longer where its backspace count says. Telling the injector alone
            // is not enough (`#74` item 6).
            self.counters.post_failures = self.counters.post_failures.saturating_add(1);
            self.engine.reset();
            self.injector.new_session();
            self.passed_through(key, edit.ext());
            self.send_trace(TraceFrame {
                key,
                edit,
                outcome: KeyOutcome::PostedOriginal,
            });
            return Disposition::PassThrough;
        }
        self.counters.posted = self.counters.posted.saturating_add(1);
        if matches!(edit, Edit::Macro { .. }) {
            // The expansion reached the field: this is a macro the user saw.
            self.counters.macros_expanded = self.counters.macros_expanded.saturating_add(1);
        }

        if should_replay(&edit) && !self.replay(key) {
            // `Injector::replay` answers `false` only when nothing of this key
            // was posted, so the key still owes the app its one arrival: the
            // replacement is in the field, the key is not, and swallowing it
            // lost every Return that ended a restored word (`#146`). Passing
            // the original through delivers exactly one key — never zero, never
            // two — and is rule 7's "post, then swallow": a replacement that was
            // not posted must not be swallowed for.
            self.counters.post_failures = self.counters.post_failures.saturating_add(1);
            // The injector's bookkeeping follows what the field will hold: the
            // OS types this key, so it is recorded as a pass-through.
            self.passed_through(key, edit.ext());
            self.send_trace(TraceFrame {
                key,
                edit,
                outcome: KeyOutcome::PostedOriginal,
            });
            return Disposition::PassThrough;
        }

        self.counters.consumed = self.counters.consumed.saturating_add(1);
        self.send_trace(TraceFrame {
            key,
            edit,
            outcome: KeyOutcome::Handled,
        });
        Disposition::Consumed
    }

    fn note_pointer(&mut self) {
        // A click ends the word, and the caret moved somewhere the injector's
        // bookkeeping cannot describe: forget both (`_syncKey`, the legacy
        // `mouseDown` branch).
        self.engine.reset();
        self.injector.new_session();
        // The sentence ended where the click landed, and the word behind the
        // caret is not the one the last break decided.
        if let Some(smart) = self.smart.as_mut() {
            smart.clear();
        }
        // A click is also "the person was doing something else": a bare-modifier
        // chord held through it must not fire on the release, so the gesture is
        // disarmed here as well as by the counter (a click this tap saw needs no
        // counter, and a drag inside another app only shows up there).
        self.modifier_press = false;
        self.gesture_counters = None;
        self.gesture_flags = 0;
    }

    fn modifiers_changed(&mut self, before: Modifiers, after: Modifiers) -> Disposition {
        // A modifier-only chord fires on release, so the recorder's hold covers
        // this branch too: the gesture is the window's.
        if self.holding() {
            self.modifier_press = false;
            self.gesture_counters = None;
            self.gesture_flags = 0;
            return Disposition::PassThrough;
        }
        let before_held = held(before);
        let after_held = held(after);
        if after_held > before_held {
            self.modifier_press = true;
            // What the whole system's input looked like the moment the gesture
            // started; anything that moved before the release cancels it.
            self.gesture_counters = Some((self.counters_probe)());
            self.gesture_flags = 0;
            return Disposition::PassThrough;
        }
        if after_held == before_held {
            // A modifier event that changed nothing we can name: still one this
            // tap saw, so the counter's growth is accounted for.
            if self.gesture_counters.is_some() {
                self.gesture_flags = self.gesture_flags.saturating_add(1);
            }
            return Disposition::PassThrough;
        }

        // The release branch of the legacy `flagsChanged`, and only for a
        // gesture: a modifier held while a key was typed is that key's modifier.
        if !self.modifier_press {
            self.gesture_counters = None;
            self.gesture_flags = 0;
            return Disposition::PassThrough;
        }
        self.modifier_press = false;

        // ⌘Tab, Raycast, a click or a scroll that another app or macOS took
        // first: this tap saw none of them, but the system counted them. A
        // shortcut the person was really using elsewhere must not switch the
        // typing mode on its way up.
        let started = self.gesture_counters.take();
        self.gesture_flags = self.gesture_flags.saturating_add(1); // the release
        let delivered = self.gesture_flags;
        let moved =
            started.is_some_and(|earlier| (self.counters_probe)().moved_since(earlier, delivered));
        if moved {
            return Disposition::PassThrough;
        }

        if let Some(chord) = self.hotkeys.switch {
            if chord.matches_release(before) {
                self.fire(HotkeyAction::Switch, chord);
                return Disposition::Consumed;
            }
        }
        if let Some(chord) = self.hotkeys.convert {
            if chord.matches_release(before) {
                self.fire(HotkeyAction::Convert, chord);
                return Disposition::Consumed;
            }
        }

        // `vTempOffSpelling` (hold Ctrl) and `vTempOffOpenKey` (hold Cmd): the
        // modifier itself is the gesture, so the OS still sees it go up.
        let config = self.engine.config().clone();
        if config.temp_off_spelling && before.ctrl {
            self.engine.temp_off_spell_checking();
        }
        if config.temp_off_open_key && before.cmd {
            self.engine.temp_off_engine(true);
        }
        Disposition::PassThrough
    }

    fn note_foreground(&mut self) {
        // The word in flight belonged to the window that just lost focus, and
        // the caret may be anywhere now: an app with no bundle id only ever
        // reports this hook, so the injector's lengths must be dropped here too
        // (`#65` item 2).
        self.engine.reset();
        self.injector.new_session();
        // The sentence was the previous window's.
        if let Some(smart) = self.smart.as_mut() {
            smart.clear();
        }
        // Nothing is known about which app came forward; the next `note_app`
        // decides. Keeping `excluded` would leave every key passing through for
        // an app we no longer know is frontmost.
        self.excluded = false;
        self.current_app = None;
    }

    fn note_app(&mut self, app: &AppId) {
        if apps::is_own_app(app) {
            // goKeys' own window is not an app the memory describes
            // (`OpenKey.mm:157`): nothing is resolved, applied or recorded, no
            // `AppEntered` reaches the daemon, and the daemon's last real app
            // stays the one a change made here is remembered for. The word in
            // flight still ends, and the injector still names the app it types
            // into, so the search box and the macro editor work as before.
            self.injector.set_app(app);
            self.engine.reset();
            if let Some(smart) = self.smart.as_mut() {
                smart.clear();
            }
            self.excluded = false;
            // No app's entry is in force: a table change must not re-apply the
            // last real app's exclusion to our own window.
            self.current_app = None;
            return;
        }
        // Per-app posting workarounds live in the injector.
        // `set_app` forgets the injector's lengths when the app actually
        // changes; the word in flight belonged to the previous one either way.
        self.injector.set_app(app);
        // Another app, another sentence: the words before the switch say
        // nothing about the one being typed now.
        if let Some(smart) = self.smart.as_mut() {
            smart.clear();
        }
        self.current_app = Some(app.clone());
        self.engine.reset();

        let mut recorded = false;
        match self.apps.resolve(app, self.app_rules) {
            AppAction::Excluded => {
                self.excluded = true;
            }
            AppAction::FirstSight => {
                self.excluded = false;
                // Recorded at the current state: the next switch back restores
                // it, and nothing changes on this one.
                if self.app_rules.use_language || self.app_rules.use_encoding {
                    self.apps.set(
                        app,
                        AppEntry::recording(
                            self.engine.config().language,
                            self.engine.config().encoding,
                        ),
                    );
                    recorded = true;
                }
            }
            AppAction::Apply { language, encoding } => {
                self.excluded = false;
                let mut config = self.engine.config().clone();
                if let Some(language) = language {
                    config.language = language;
                }
                if let Some(encoding) = encoding {
                    config.encoding = encoding;
                }
                if config != *self.engine.config() {
                    // A restore is a real switch, and it does not go through
                    // `set_config`, so it is counted here too (`verifier #117`
                    // item 1). Counted only when the language actually differs:
                    // an app that only pins the charset is not a switch.
                    if config.language != self.engine.config().language {
                        self.counters.language_switches =
                            self.counters.language_switches.saturating_add(1);
                    }
                    self.injector.set_config(&config);
                    self.engine.set_config(config);
                }
            }
        }
        // Report what is in force now, so the daemon's copy of the config and
        // the menu follow the engine instead of drifting from it.
        let config = self.engine.config().clone();
        self.queue(HostEvent::AppEntered {
            app: app.clone(),
            language: config.language,
            encoding: config.encoding,
            excluded: self.excluded,
            recorded,
        });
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

/// How many modifiers are held.
fn held(modifiers: Modifiers) -> u8 {
    u8::from(modifiers.ctrl)
        + u8::from(modifiers.alt)
        + u8::from(modifiers.shift)
        + u8::from(modifiers.cmd)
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
        self.locked().map(|processor| processor.counters())
    }

    /// Secure Input came on or went off (`note_secure_input` on the processor).
    pub fn note_secure_input(&mut self, on: bool) {
        if let Some(mut processor) = self.locked() {
            processor.note_secure_input(on);
        }
    }

    /// The shared processor handle, for the daemon's command path.
    pub fn handle(&self) -> &Arc<Mutex<Processor>> {
        &self.inner
    }
}

impl SharedProcessor {
    /// The inner processor, or `None` while another thread holds it.
    ///
    /// A poisoned lock is recovered: one panic inside the processor must not
    /// silence clicks, app switches and permission updates for the rest of the
    /// process. Clearing the poison is deliberate — the state the panic left
    /// behind is the engine's, and the notifications below only reset it.
    fn locked(&self) -> Option<MutexGuard<'_, Processor>> {
        match self.inner.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(poisoned)) => {
                // Take the guard, then clear the flag so the next caller gets a
                // normal lock instead of recovering again.
                let guard = poisoned.into_inner();
                self.inner.clear_poison();
                Some(guard)
            }
        }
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
                // A recovered key is still processed; only a *busy* lock counts
                // as dropped. The transport already counted the panic.
                let mut guard = poisoned.into_inner();
                self.inner.clear_poison();
                guard.process(key)
            }
        }
    }

    fn note_foreground(&mut self) {
        if let Some(mut processor) = self.locked() {
            processor.note_foreground();
        }
    }

    fn note_app(&mut self, app: &AppId) {
        if let Some(mut processor) = self.locked() {
            processor.note_app(app);
        }
    }

    fn note_pointer(&mut self) {
        if let Some(mut processor) = self.locked() {
            processor.note_pointer();
        }
    }

    fn modifiers_changed(&mut self, before: Modifiers, after: Modifiers) -> Disposition {
        match self.locked() {
            Some(mut processor) => processor.modifiers_changed(before, after),
            // A busy processor must not delay the callback.
            None => Disposition::PassThrough,
        }
    }

    fn note_permission(&mut self, permission: Permission) {
        if let Some(mut processor) = self.locked() {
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
    use gokeys_core::{Code, Ext, Platform};
    use std::sync::mpsc;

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
    fn every_break_the_engine_takes_is_a_candidate() {
        // `may_end_a_word` is the gate that keeps `Engine::in_flight` off the
        // hot path: it must never skip a key the engine treats as a word break.
        // Probed per character: type "ab", press the character, and ask the
        // engine whether the word left the field (its `on_field` count is 0).
        let mut breaks = Vec::new();
        let mut missed = Vec::new();
        for code in 0x20u8..=0x7e {
            let c = char::from(code);
            let key = Key::new(Code::Char(c));
            let mut engine = Engine::new(telex_config());
            for typed in "ab".chars() {
                engine.feed(Key::new(Code::Char(typed)));
            }
            engine.in_flight().expect("a word in flight");
            engine.feed(key);
            // The engine keeps the word it ended with nothing of it on the
            // field, and leaves a word it only added to on the field.
            let ended = engine
                .in_flight()
                .is_none_or(|word| word.on_field == 0 || word.on_field < 2);
            if ended {
                breaks.push(c);
                if !may_end_a_word(&key) {
                    missed.push(c);
                }
            }
        }
        assert!(missed.is_empty(), "the gate misses {missed:?}");
        // The probe really found breaks, and only punctuation is among them:
        // no letter and no digit ends a word.
        assert!(breaks.contains(&','), "punctuation ends a word: {breaks:?}");
        assert!(
            breaks.iter().all(|c| !c.is_alphanumeric()),
            "a letter or digit is not a word break: {breaks:?}"
        );
    }

    #[test]
    fn a_shortcut_ends_the_word_and_is_not_recorded_as_a_typed_key() {
        // #65 item 1: `a`, Cmd+V pasting "xyz", `s` must not rewrite across the
        // paste. The legacy host fed `otherControlKey` through `on_word_break`.
        #[derive(Default)]
        struct Recording {
            passed: Arc<Mutex<Vec<(Key, Ext)>>>,
            sessions: Arc<Mutex<u32>>,
        }
        impl Injector for Recording {
            fn apply(&mut self, _edit: &Edit) -> bool {
                true
            }
            fn replay(&mut self, _key: Key) -> bool {
                true
            }
            fn new_session(&mut self) {
                *self.sessions.lock().unwrap_or_else(|p| p.into_inner()) += 1;
            }
            fn passed_through(&mut self, key: Key, ext: Ext) {
                self.passed
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push((key, ext));
            }
        }

        let injector = Recording::default();
        let sessions = Arc::clone(&injector.sessions);
        let passed = Arc::clone(&injector.passed);
        let mut processor = Processor::new(telex_config(), Box::new(injector));

        let _ = processor.process(Key::new(Code::Char('a')));
        let paste = Key::new(Code::Char('v')).with_mods(Modifiers {
            cmd: true,
            ..Modifiers::NONE
        });
        assert_eq!(processor.process(paste), Disposition::PassThrough);

        // The chord is reported as a word break, not as an ordinary character.
        let passed = passed.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert_eq!(passed.last(), Some(&(paste, Ext::WordBreak)), "{passed:?}");
        // And the word in flight is gone: `s` starts a fresh word.
        assert!(matches!(
            processor.process(Key::new(Code::Char('s'))),
            Disposition::PassThrough | Disposition::Consumed
        ));
        assert_eq!(
            processor.process(Key::new(Code::Char('s'))),
            Disposition::PassThrough,
            "the second key of a fresh word, not a rewrite over the paste"
        );
        assert!(
            *sessions.lock().unwrap_or_else(|p| p.into_inner()) >= 1,
            "the injector was told the session restarted"
        );
    }

    #[test]
    fn a_focus_loss_forgets_the_injector_lengths_and_the_app() {
        // #65 item 2: an app with no bundle id only reports `note_foreground`,
        // so that is where the lengths must be dropped.
        #[derive(Default)]
        struct Recording {
            sessions: Arc<Mutex<u32>>,
        }
        impl Injector for Recording {
            fn apply(&mut self, _edit: &Edit) -> bool {
                true
            }
            fn replay(&mut self, _key: Key) -> bool {
                true
            }
            fn new_session(&mut self) {
                *self.sessions.lock().unwrap_or_else(|p| p.into_inner()) += 1;
            }
        }

        let injector = Recording::default();
        let sessions = Arc::clone(&injector.sessions);
        let mut processor = Processor::new(telex_config(), Box::new(injector));

        // An excluded app, then a focus loss: the exclusion must not survive a
        // switch to an app we know nothing about.
        let mut apps = AppTable::new();
        apps.set(
            &AppId::new("com.apple.Terminal"),
            AppEntry {
                excluded: true,
                ..AppEntry::default()
            },
        );
        processor.set_apps(apps);
        processor.note_app(&AppId::new("com.apple.Terminal"));
        assert!(processor.is_excluded());

        processor.note_foreground();
        assert!(!processor.is_excluded(), "the old app is not frontmost");
        assert!(!processor.is_excluded());
        assert_eq!(
            *sessions.lock().unwrap_or_else(|p| p.into_inner()),
            1,
            "the injector forgot the old caret"
        );
    }

    #[test]
    fn a_processor_that_panicked_once_still_receives_notifications() {
        // #26.1: after one panic the shared processor must not ignore clicks,
        // app switches or permission updates for the rest of the process.
        struct PanicOnce {
            panicked: bool,
            seen: Arc<Mutex<Vec<&'static str>>>,
        }
        impl Injector for PanicOnce {
            fn apply(&mut self, _edit: &Edit) -> bool {
                if !self.panicked {
                    self.panicked = true;
                    panic!("injected failure");
                }
                true
            }
            fn replay(&mut self, _key: Key) -> bool {
                true
            }
            fn new_session(&mut self) {
                self.seen
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push("new_session");
            }
            fn set_app(&mut self, _app: &AppId) {
                self.seen
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push("set_app");
            }
        }

        let seen = Arc::new(Mutex::new(Vec::new()));
        let shared = SharedProcessor::new(Processor::new(
            telex_config(),
            Box::new(PanicOnce {
                panicked: false,
                seen: Arc::clone(&seen),
            }),
        ));
        let mut cloned = shared.clone();

        // `as` composes and posts, which panics inside the injector.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = cloned.process(Key::new(Code::Char('a')));
            let _ = cloned.process(Key::new(Code::Char('s')));
        }));
        assert!(panicked.is_err(), "the injector panicked as arranged");

        // Notifications after the panic still reach the processor.
        let mut cloned = shared.clone();
        cloned.note_foreground();
        cloned.note_app(&AppId::new("com.example.app"));
        cloned.note_pointer();
        cloned.note_permission(Permission::Granted);
        assert!(shared.counters().is_some(), "counters are readable again");

        let seen = seen.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert!(seen.contains(&"set_app"), "{seen:?}");
        assert!(seen.contains(&"new_session"), "{seen:?}");
        assert_eq!(
            shared.dropped(),
            0,
            "a recovered key is processed, not counted as dropped"
        );
    }

    #[test]
    fn a_pass_through_key_tells_the_injector_what_the_os_typed() {
        // The VNI/compound backspace count depends on the injector knowing the
        // characters the OS typed, so every pass-through reports the key and the
        // edit's ext code.
        #[derive(Default)]
        struct PassingThrough {
            seen: Arc<Mutex<Vec<(Key, Ext)>>>,
        }
        impl Injector for PassingThrough {
            fn apply(&mut self, _edit: &Edit) -> bool {
                true
            }
            fn replay(&mut self, _key: Key) -> bool {
                true
            }
            fn passed_through(&mut self, key: Key, ext: Ext) {
                self.seen
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((key, ext));
            }
        }

        let injector = PassingThrough::default();
        let seen = Arc::clone(&injector.seen);
        let mut processor = Processor::new(telex_config(), Box::new(injector));
        let _ = processor.process(Key::new(Code::Char('a')));
        let _ = processor.process(Key::new(Code::Space));
        // A command chord is the OS's and was never fed to the engine, but the
        // injector still hears about it as an ordinary key.
        let _ = processor.process(Key::new(Code::Char('c')).with_mods(Modifiers {
            cmd: true,
            ..Modifiers::NONE
        }));

        let seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[0].0, Key::new(Code::Char('a')));
        assert_eq!(seen[1].0, Key::new(Code::Space));
        assert_eq!(seen[2].0.code, Code::Char('c'));
        // The chord is a word break, not a typed character: recording one makes
        // the next replacement delete a character the paste put there (`#65`).
        assert_eq!(
            seen[2].1,
            Ext::WordBreak,
            "a shortcut reported as an ordinary key would skew the backspace count"
        );
    }

    #[test]
    fn an_excluded_app_gets_every_key_and_nothing_is_fed() {
        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(telex_config(), Box::new(injector));
        let mut apps = AppTable::new();
        apps.set(
            &AppId::new("com.apple.Terminal"),
            AppEntry {
                excluded: true,
                ..AppEntry::default()
            },
        );
        processor.set_apps(apps);
        processor.note_app(&AppId::new("com.apple.Terminal"));
        assert!(processor.is_excluded());

        for character in ['a', 's', 'd'] {
            assert_eq!(
                processor.process(Key::new(Code::Char(character))),
                Disposition::PassThrough
            );
        }
        assert_eq!(processor.counters().keys, 0, "nothing reached the engine");
        assert!(records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0
            .is_empty());
    }

    #[test]
    fn the_switch_sound_is_not_confused_with_the_alert_beep() {
        // The chord's bit used to call `NSBeep` — the system alert — from the
        // tap callback. It is now the short named sounds on the main queue: Tink
        // for Vietnamese, Pop for English, both present on every macOS install.
        // Nothing here plays them: the mapping is the contract.
        for language in [Language::Vietnamese, Language::English] {
            let name = gokeys_macos::switch_sound_name(language);
            assert!(
                std::path::Path::new(&format!("/System/Library/Sounds/{name}.aiff")).exists(),
                "{language:?} plays {name}, which this macOS does not ship"
            );
            assert_ne!(name, "Funk", "an alert is not a switch sound");
        }
    }

    #[test]
    fn a_modifier_tap_fires_a_bare_modifier_chord_only_after_a_clean_press() {
        // cmd-only chord: pressing and releasing Command with nothing typed
        // fires it; holding Command for a Cmd+C does not.
        let config = Config {
            switch_key_status: 0x0000_04FE,
            ..telex_config()
        };
        let (injector, _records) = RecordingInjector::new();
        let (host_tx, host_rx) = mpsc::sync_channel(8);
        let mut processor = Processor::new(config, Box::new(injector)).with_host_events(host_tx);

        let cmd = Modifiers {
            cmd: true,
            ..Modifiers::NONE
        };
        // Command down, a key arrives, Command up: not a gesture.
        assert_eq!(
            processor.modifiers_changed(Modifiers::NONE, cmd),
            Disposition::PassThrough
        );
        let _ = processor.process(Key::new(Code::Char('c')).with_mods(cmd));
        assert_eq!(
            processor.modifiers_changed(cmd, Modifiers::NONE),
            Disposition::PassThrough
        );
        assert_eq!(host_rx.try_recv(), Err(mpsc::TryRecvError::Empty));

        // Command down, nothing typed, Command up: the gesture.
        processor.modifiers_changed(Modifiers::NONE, cmd);
        assert_eq!(
            processor.modifiers_changed(cmd, Modifiers::NONE),
            Disposition::Consumed,
            "the chord is swallowed"
        );
        assert_eq!(
            host_rx.try_recv(),
            Ok(HostEvent::Language {
                app: None,
                language: Language::English,
                encoding: Encoding::Unicode,
            })
        );
    }

    /// Counters a test moves by hand: `COUNTERS` is what the probe reads. One
    /// process, one static, so the tests that use it take turns.
    static COUNTERS: AtomicU64 = AtomicU64::new(0);

    /// Held for the whole of a test that drives [`COUNTERS`].
    static COUNTERS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Pack a `InputCounters` into the one word the static holds.
    fn packed(counters: InputCounters) -> u64 {
        u64::from(counters.key_down)
            | u64::from(counters.flags_changed) << 16
            | u64::from(counters.mouse_down) << 32
            | u64::from(counters.scroll) << 48
    }

    fn unpacked(value: u64) -> InputCounters {
        InputCounters {
            key_down: (value & 0xFFFF) as u32,
            flags_changed: ((value >> 16) & 0xFFFF) as u32,
            mouse_down: ((value >> 32) & 0xFFFF) as u32,
            scroll: ((value >> 48) & 0xFFFF) as u32,
        }
    }

    fn injected_counters() -> InputCounters {
        unpacked(COUNTERS.load(Ordering::SeqCst))
    }

    fn set_counters(counters: InputCounters) {
        COUNTERS.store(packed(counters), Ordering::SeqCst);
    }

    #[test]
    fn a_clean_bare_modifier_chord_fires_with_the_system_counts() {
        // Verifier #342 q3, the case that broke the first version: the window
        // server counts the modifier RELEASE itself, so the count ALWAYS moves
        // between the press and the release — and when the sample landed before
        // the system counted the press, it moves by two. A clean `⌃⇧` must fire.
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };
        let both = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        let _serial = COUNTERS_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (injector, _records) = RecordingInjector::new();
        let mut processor = Processor::new(
            Config {
                switch_key_status: 0x0000_09FE, // Ctrl+Shift, modifiers only
                language: Language::Vietnamese,
                ..telex_config()
            },
            Box::new(injector),
        )
        .with_counter_probe(injected_counters);
        set_counters(InputCounters {
            flags_changed: 100,
            ..InputCounters::default()
        });
        for (from, to) in [
            (Modifiers::NONE, ctrl),
            (ctrl, both),
            (both, ctrl),
            (ctrl, Modifiers::NONE),
        ] {
            // +1 per change, before the call — what the probe measured on this
            // Mac: the press and the release each move the counter by one.
            let now = unpacked(COUNTERS.load(Ordering::SeqCst));
            set_counters(InputCounters {
                flags_changed: now.flags_changed + 1,
                ..now
            });
            processor.modifiers_changed(from, to);
        }
        assert_eq!(
            processor.engine().config().language,
            Language::English,
            "a clean Ctrl+Shift fires the chord it is bound to"
        );
    }

    #[test]
    fn a_bare_modifier_chord_cancels_on_anything_the_tap_never_saw() {
        // `⌃⇧` is a shortcut some Mac users press all day inside OTHER apps:
        // Raycast, ⌘Tab, a click, a scroll. None of those reach this tap, so
        // "no key arrived here" is not proof that nothing happened — and firing
        // the V/E switch on its way up is what the reports name (`GN#399`,
        // `GN#407`, `OK#46`, `XK#298`). The system's own counters are the proof.
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        let baseline = InputCounters {
            key_down: 1_000,
            flags_changed: 5_000,
            mouse_down: 10,
            scroll: 3,
        };
        let _serial = COUNTERS_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let run = |before: InputCounters, after: InputCounters| {
            let (injector, _records) = RecordingInjector::new();
            let mut processor = Processor::new(
                Config {
                    switch_key_status: 0x0000_09FE,
                    ..telex_config()
                },
                Box::new(injector),
            )
            .with_counter_probe(injected_counters);
            set_counters(before);
            processor.modifiers_changed(Modifiers::NONE, ctrl_shift);
            set_counters(after);
            let disposition = processor.modifiers_changed(ctrl_shift, Modifiers::NONE);
            (disposition, processor.engine().config().language)
        };
        // macOS counts the release, and the press too when the sample landed
        // before it: a clean gesture is +1 or +2 on the modifier count.
        for growth in [1u32, 2] {
            assert_eq!(
                run(
                    baseline,
                    InputCounters {
                        flags_changed: baseline.flags_changed + growth,
                        ..baseline
                    }
                ),
                (Disposition::Consumed, Language::English),
                "a clean ⌃⇧ (+{growth} on the system's modifier count) fires"
            );
        }

        // A key another app took (⌘Tab, Raycast): cancelled, not fired. Strict:
        // no gesture of ours types a key.
        let mut keyed = baseline;
        keyed.key_down += 1;
        assert_eq!(
            run(baseline, keyed),
            (Disposition::PassThrough, Language::Vietnamese),
            "a key this app never saw cancels the gesture"
        );

        // A click, and a scroll: cancelled. Also strict.
        for moved in [
            InputCounters {
                mouse_down: baseline.mouse_down + 1,
                ..baseline
            },
            InputCounters {
                scroll: baseline.scroll + 1,
                ..baseline
            },
        ] {
            assert_eq!(run(baseline, moved).0, Disposition::PassThrough);
        }

        // The modifier count beyond the two the release can account for: a
        // modifier event this tap never saw.
        assert_eq!(
            run(
                baseline,
                InputCounters {
                    flags_changed: baseline.flags_changed + 3,
                    ..baseline
                }
            )
            .0,
            Disposition::PassThrough,
            "a modifier event past the release and the press cancels"
        );
    }

    #[test]
    fn a_click_cancels_a_bare_modifier_gesture() {
        // Even a click this tap SAW must not leave the gesture armed: the person
        // clicked somewhere, whatever the counters say.
        let config = Config {
            switch_key_status: 0x0000_09FE,
            ..telex_config()
        };
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        let (injector, _records) = RecordingInjector::new();
        let mut processor = Processor::new(config, Box::new(injector));
        processor.modifiers_changed(Modifiers::NONE, ctrl_shift);
        processor.note_pointer();
        assert_eq!(
            processor.modifiers_changed(ctrl_shift, Modifiers::NONE),
            Disposition::PassThrough,
            "Ctrl+Shift+click is not a shortcut"
        );
        assert_eq!(processor.engine().config().language, Language::Vietnamese);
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
    fn the_two_window_counters_count_what_really_happened() {
        // The approved design shows "macros expanded" and "Vietnamese/English
        // switches" on Tong quan, and nothing measured them. Both are counted
        // where the event happens: an applied macro edit, and a real language
        // change (chord, menu, per-app restore or CLI, all reaching `set_config`).
        let mut macros = gokeys_core::MacroTable::new();
        macros.insert(gokeys_core::Macro::new("btw", "by the way"));
        let mut config = telex_config();
        config.use_macro = true;

        let (injector, records) = RecordingInjector::new();
        let mut processor = Processor::new(config, Box::new(injector));
        processor.set_macros(macros);

        assert_eq!(processor.counters().macros_expanded, 0);
        assert_eq!(processor.counters().language_switches, 0);

        // Typing the trigger and completing it expands the macro once.
        for character in "btw".chars() {
            let _ = processor.process(Key::new(Code::Char(character)));
        }
        let _ = processor.process(Key::new(Code::Space));
        let expansions = records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0
            .iter()
            .filter(|edit| matches!(edit, Edit::Macro { .. }))
            .count();
        assert_eq!(
            processor.counters().macros_expanded as usize,
            expansions,
            "the counter equals the macro edits that reached the field"
        );
        assert_eq!(processor.counters().macros_expanded, 1);

        // The toggle chord switches once.
        let mut config = processor.engine().config().clone();
        config.switch_key_status = 0x7A00_0206;
        processor.set_config(config);
        let _ = processor.process(Key::new(Code::Char('z')).with_mods(Modifiers {
            alt: true,
            ..Modifiers::NONE
        }));
        assert_eq!(processor.counters().language_switches, 1, "the chord");

        // A menu/CLI change counts too; setting the language it already has does not.
        let mut config = processor.engine().config().clone();
        config.language = match config.language {
            Language::Vietnamese => Language::English,
            Language::English => Language::Vietnamese,
        };
        processor.set_config(config.clone());
        assert_eq!(processor.counters().language_switches, 2, "the menu path");
        processor.set_config(config);
        assert_eq!(
            processor.counters().language_switches,
            2,
            "setting the language it already has is not a switch"
        );

        // A per-app restore does not go through `set_config`, and it is a real
        // switch: entering an app remembered as English while typing Vietnamese
        // counts one (`verifier #117` item 1).
        let mut apps = AppTable::new();
        let b = AppId::new("com.example.b");
        apps.set(
            &b,
            AppEntry::recording(Language::English, gokeys_core::Encoding::Unicode),
        );
        let only_encoding = AppId::new("com.example.encoding");
        apps.set(
            &only_encoding,
            AppEntry {
                language: None,
                encoding: Some(gokeys_core::Encoding::Tcvn3),
                excluded: false,
            },
        );
        processor.set_apps(apps);
        // The engine is Vietnamese here; B is remembered as English.
        assert_eq!(processor.engine().config().language, Language::Vietnamese);
        processor.note_app(&b);
        assert_eq!(processor.engine().config().language, Language::English);
        assert_eq!(
            processor.counters().language_switches,
            3,
            "a per-app restore is counted"
        );
        // Coming back to B changes nothing, so it counts nothing.
        processor.note_app(&b);
        assert_eq!(
            processor.counters().language_switches,
            3,
            "re-entering an app with the same language is not a switch"
        );
        // An app that pins only the charset is not a language switch either.
        processor.note_app(&only_encoding);
        assert_eq!(
            processor.engine().config().encoding,
            gokeys_core::Encoding::Tcvn3
        );
        assert_eq!(
            processor.counters().language_switches,
            3,
            "an encoding-only restore is not a language switch"
        );
    }

    #[test]
    fn a_refused_post_forgets_the_word_on_both_sides() {
        // #74 item 6: when the replacement cannot be posted, the original key
        // goes through and the field now holds text the engine did not write.
        // The engine must forget the word, or the next key composes on top of
        // it: "toans" with a refused post for `s`, then `f`, gave "tooàn".
        struct Records {
            sessions: Arc<Mutex<u32>>,
            passed: Arc<Mutex<Vec<Ext>>>,
            refuse: bool,
        }
        impl Injector for Records {
            fn apply(&mut self, _edit: &Edit) -> bool {
                !self.refuse
            }
            fn replay(&mut self, _key: Key) -> bool {
                true
            }
            fn new_session(&mut self) {
                *self.sessions.lock().unwrap_or_else(|p| p.into_inner()) += 1;
            }
            fn passed_through(&mut self, _key: Key, ext: Ext) {
                self.passed
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(ext);
            }
        }

        let injector = Records {
            sessions: Arc::new(Mutex::new(0)),
            passed: Arc::new(Mutex::new(Vec::new())),
            refuse: true,
        };
        let sessions = Arc::clone(&injector.sessions);
        let passed = Arc::clone(&injector.passed);
        let mut processor = Processor::new(telex_config(), Box::new(injector));

        for character in "toans".chars() {
            let _ = processor.process(Key::new(Code::Char(character)));
        }
        // The refused post forgot the word and started a new session.
        assert!(
            *sessions.lock().unwrap_or_else(|p| p.into_inner()) > 0,
            "the injector was told the session restarted"
        );
        assert!(
            !passed.lock().unwrap_or_else(|p| p.into_inner()).is_empty(),
            "the key that failed was reported to the injector"
        );
        // The engine is at the start of a word: `f` is a fresh key, so the edit
        // must not re-render the earlier letters.
        let after = processor.process(Key::new(Code::Char('f')));
        let _ = after;
        assert_eq!(
            processor.engine().debug_index(),
            1,
            "a new word holds exactly the one key just typed"
        );
        assert_eq!(processor.engine().config().language, Language::Vietnamese);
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
