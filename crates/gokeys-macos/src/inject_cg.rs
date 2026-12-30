//! `CGEventTap` posting: the fallback injection path.
//!
//! # Which mechanism, and why
//!
//! `docs/03-platform-migration.md` §5.1 picks a proper input method
//! (`IMKServer` plus `IMKInputController`) for the shipping app: real marked
//! text instead of synthesized Backspaces, works inside sandboxed/Electron
//! clients, needs no Accessibility grant for typing, and survives the 27.3
//! permission split. The cost is a product change — the user selects "goKeys"
//! as an input source, exactly like the built-in Vietnamese one — and it cannot
//! see keys outside text clients, so macros and global hotkeys still need this
//! tap.
//!
//! This module is therefore the **Global mode** fallback: the tap captures,
//! the engine decides, and the edit is applied by posting synthetic keyboard
//! events marked with [`EVENT_MARKER`] so the tap can tell its own output from
//! the user's and never re-enters the engine.
//!
//! # Order, which is the whole bug
//!
//! The replacement is posted with `CGEventTapPostEvent` through the proxy of
//! the callback that is running, never with `CGEventPost` at the HID tap and
//! never from another thread. An event posted through the proxy enters the
//! stream at *this tap's position*: it cannot overtake the key being handled
//! and the next real key cannot overtake it (`OpenKey.mm`, `OpenKeyCallback`,
//! `_proxy`). Posting at the HID tap from a helper thread after a sleep — what
//! this module used to do — let the user's next key land first, so `a r r` in
//! Chromium applied the replace before the `r` it was rewriting and the field
//! ended up as `ảa`. No pacing sleep is needed, or wanted, inside the callback.
//!
//! # One engine unit is not one character
//!
//! [`Edit::text`] carries one character per engine *unit*, and what a unit puts
//! on screen depends on the charset (`gokeys_core::Encoding`, "one character
//! per unit"): Unicode writes the character, Unicode compound writes a base
//! letter and then its combining mark, and VNI Windows / CP1258 write a low byte
//! and then a high byte when it carries anything. The split lives once, on
//! [`Encoding::typed`](gokeys_core::Encoding::typed); this module consumes it
//! for both the text it posts and the length it records for the Backspace count
//! ([`SyncState`]). Posting the packed unit is what made VNI Windows and
//! Unicode compound type garbage.
//!
//! # The Backspace count
//!
//! In VNI Windows, Unicode compound and CP1258 one character can occupy two
//! codes on screen, so deleting it takes two Backspaces. The transport keeps one
//! length per character it put in the field ([`SyncState`]), fed by three
//! sources: the replacement it posted, the character `replay` typed, and every
//! key the engine let through ([`Injector::passed_through`]). A click, an app
//! switch (`Injector::new_session`) or a charset change forgets the stack,
//! because it then describes a caret somewhere else.
//!
//! # Limits, stated plainly
//!
//! * No preedit. Replacement is delete-N-then-insert, so a rewrite of a long
//!   word is several events and is visible to the app as such.
//! * Synthetic Unicode events are dropped by some renderers (historically
//!   Chromium/Electron). [`Strategy::StepByStep`] posts one event per character
//!   and [`Strategy::Unicode`] posts up to 16 UTF-16 units per event; the
//!   setting `send_key_step_by_step` / `fix_chromium_browser` selects between
//!   them. This is a mitigation, not a guarantee `[INFERENCE — per-app
//!   behaviour varies]`.
//! * Secure Input (password prompts, `security` in Terminal) suppresses posted
//!   events; the preflight cannot see it. The transport therefore probes it on
//!   the watchdog tick and reports it as `Degraded::SecureInput`, so an edit
//!   that lands in a secure field is explained rather than silently dropped.
//! * Posting needs the Accessibility/`PostEvent` grant; without it every edit
//!   fails the preflight and the original key goes through
//!   ([`gokeys_platform::Disposition::PassThrough`]), so nothing is swallowed.

use std::cell::Cell;

use gokeys_core::{AppId, Code, Config, Edit, Encoding, Ext, Key};
use gokeys_platform::Injector;

use crate::ffi;
use crate::inject::{plan, Plan};

/// User-data tag on every event this injector posts.
///
/// The tap callback compares it with the `kCGEventSourceUserData` field and
/// passes its own events straight through: posting from inside a tap callback
/// is the documented way to replace a keystroke, but without this tag the tap
/// would capture its own output and feed it to the engine forever.
pub const EVENT_MARKER: i64 = 0x5649_4b59; // "VIKY"

/// UTF-16 units one Unicode event carries, the legacy `_j >= 16` chunking.
///
/// Some clients drop a longer synthetic string whole, and the legacy app split
/// at 16 words for the same reason (`OpenKey.mm:423`, `SendNewCharString`).
/// The split happens after the charset split, so both the chunk and the
/// `_syncKey` lengths are counted in characters the field will hold.
const CHUNK_UNITS: usize = 16;

thread_local! {
    // The proxy of the tap callback that is running, if any. Set for the whole
    // callback (`enter_callback`) so posting from anywhere inside it —
    // `Injector::apply`, `Injector::replay`, the workaround steps — lands at
    // the tap's own position in the event stream.
    static PROXY: Cell<usize> = const { Cell::new(0) };
}

/// Set only by a test that installed [`SINK`].
///
/// Production reads one relaxed atomic per posted event and never takes the
/// lock; the sink exists so a test can observe the real posting path without a
/// window server.
static SINK_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where posted events go instead of the window server.
///
/// Deliberately process-global rather than thread-local: a test asserts that
/// the events for one edit are already here when `apply` returns, which is
/// exactly what a posting helper thread would break. If posting moved to
/// another thread, that thread still records — late — and the assertion fails
/// on an empty (or short) list instead of typing into someone's desktop.
static SINK: std::sync::OnceLock<std::sync::Mutex<Option<Sink>>> = std::sync::OnceLock::new();

/// Receives every event the injector would post, in posting order, and answers
/// whether the post went out.
///
/// Returning `false` is the OS refusing the event (`CGEventCreate*` gave NULL,
/// or the process lost post-event access): the edit is then reported as not
/// posted and the user's key passes through, which is what the end-to-end
/// typing test exercises.
pub type Sink = Box<dyn Fn(Posted<'_>) -> bool + Send>;

/// Install a sink; `None` removes it.
///
/// Public so the daemon's end-to-end typing test can drive the real injector
/// without a window server; see [`crate::probe`].
pub fn set_sink(sink: Option<Sink>) {
    let slot = SINK.get_or_init(|| std::sync::Mutex::new(None));
    let active = sink.is_some();
    *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = sink;
    SINK_ACTIVE.store(active, std::sync::atomic::Ordering::SeqCst);
}

/// True when a test installed a sink.
fn sink_active() -> bool {
    SINK_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// What one delivered event is, as the sink sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posted<'a> {
    /// A virtual keycode pressed and released, with these modifier flags.
    Key(u16, u64),
    /// A string typed as one Unicode event pair.
    Text(&'a str),
}

/// What one posted event does to a text field.
///
/// The injector knows its own keycodes; a test that replays the posting stream
/// into a field should not. [`typing`] does that translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typing<'a> {
    /// A ⌫: delete one code.
    Backspace,
    /// A ⇧←: extend the selection one character left.
    SelectLeft,
    /// The space bar.
    Space,
    /// Return.
    Return,
    /// A string typed as one event pair.
    Text(&'a str),
    /// A key that changes no text (a caret move, Tab, Escape).
    Nothing,
}

/// Classify one posted event for the field model.
pub fn typing(posted: Posted<'_>) -> Typing<'_> {
    match posted {
        Posted::Key(ffi::KVK_DELETE, _) => Typing::Backspace,
        Posted::Key(ffi::KVK_LEFT, flags) if flags & ffi::K_CG_EVENT_FLAG_MASK_SHIFT != 0 => {
            Typing::SelectLeft
        }
        Posted::Key(ffi::KVK_SPACE, _) => Typing::Space,
        Posted::Key(ffi::KVK_RETURN, _) => Typing::Return,
        Posted::Key(_, _) => Typing::Nothing,
        Posted::Text(text) => Typing::Text(text),
    }
}

/// How a replacement string is posted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strategy {
    /// One event carrying the whole string (default).
    #[default]
    Unicode,
    /// One event per character, the legacy `SendKeyStepByStep` workaround.
    StepByStep,
}

/// Keeps [`PROXY`] set for the duration of one callback.
///
/// The proxy is only valid while the callback runs, so this is a plain
/// thread-local rather than shared state: the tap thread is the only thread
/// that can legitimately post in order with the user's keys.
pub(crate) struct ProxyGuard {
    previous: usize,
}

/// Record `proxy` as the current one; the guard restores the previous value on
/// drop, so a nested callback (never expected) cannot leave it stale.
pub(crate) fn enter_callback(proxy: ffi::CGEventTapProxy) -> ProxyGuard {
    let previous = PROXY.with(|slot| slot.replace(proxy as usize));
    ProxyGuard { previous }
}

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        PROXY.with(|slot| slot.set(self.previous));
    }
}

/// One thing to post, in the order the field must see it.
///
/// The list is a value, built on the stack, so the callback neither allocates
/// nor loops: [`Steps`] holds at most four entries because a plan is at most
/// "move the selection, delete, insert".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<'a> {
    /// Press ⌫ this many times.
    Backspace(u16),
    /// Extend the selection one character left (⇧←) this many times.
    SelectLeft(u16),
    /// Type these characters exactly as they are: they are already the
    /// characters the field will hold (the workaround sentinel).
    Text(&'a str),
    /// Type this engine text: one character per engine unit, packed, to be
    /// split into the field's characters with the charset before posting.
    Units(&'a str),
}

/// A plan is never longer: a sentinel *or* a preselection, a selection
/// replacement, one backspace batch, one string.
const STEPS_CAPACITY: usize = 4;

/// An ordered list of [`Step`]s, on the stack, never longer than four.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps<'a> {
    items: [Step<'a>; STEPS_CAPACITY],
    len: usize,
}

impl<'a> Steps<'a> {
    /// How many steps a plan can hold.
    pub const CAPACITY: usize = STEPS_CAPACITY;

    fn new() -> Self {
        Self {
            items: [Step::Text(""); STEPS_CAPACITY],
            len: 0,
        }
    }

    fn push(&mut self, step: Step<'a>) {
        debug_assert!(self.len < Self::CAPACITY, "plan overflow: {step:?}");
        if self.len < Self::CAPACITY {
            self.items[self.len] = step;
            self.len += 1;
        }
    }

    /// The steps, in posting order.
    pub fn iter(&self) -> impl Iterator<Item = Step<'a>> + '_ {
        self.items[..self.len].iter().copied()
    }
}

/// Lengths of the characters this injector put in the field, the legacy
/// `_syncKey`.
///
/// One entry per character on screen, holding how many codes that character
/// occupies (1, or 2 in the charset that needs a second code). Deleting it takes
/// that many Backspaces. The legacy app pushed one length per inserted
/// character (`InsertKeyLength`) and popped one per deletion; this is the same
/// stack with the same rules, and the length comes from
/// [`Encoding::typed`](gokeys_core::Encoding::typed) rather than from a guess
/// about the character.
///
/// The stack is bounded, which legacy was not. When it is full the *oldest*
/// entry goes, not the newest: the entries that matter are the characters just
/// before the caret, and dropping the newest would make every later pop read a
/// length that belongs to a different character — deleting the user's text.
#[derive(Clone, Debug)]
pub struct SyncState {
    keys: [u8; MAX_SYNC_KEYS],
    start: usize,
    len: usize,
}

/// Bound on the stack, a ring buffer so the memory is fixed and the callback
/// never reallocates.
const MAX_SYNC_KEYS: usize = 512;

impl SyncState {
    /// An empty stack.
    pub fn new() -> Self {
        Self {
            keys: [0; MAX_SYNC_KEYS],
            start: 0,
            len: 0,
        }
    }

    fn push(&mut self, length: u8) {
        if self.len == MAX_SYNC_KEYS {
            // Full: forget the oldest character, keep the ones near the caret.
            self.keys[self.start] = length;
            self.start = (self.start + 1) % MAX_SYNC_KEYS;
            return;
        }
        let index = (self.start + self.len) % MAX_SYNC_KEYS;
        self.keys[index] = length;
        self.len += 1;
    }

    fn take(&mut self) -> u8 {
        if self.len == 0 {
            // Nothing we typed is in the field: a caller must not invent a
            // second deletion for a character it never inserted.
            return 1;
        }
        self.len -= 1;
        let index = (self.start + self.len) % MAX_SYNC_KEYS;
        self.keys[index]
    }

    fn clear(&mut self) {
        self.len = 0;
        self.start = 0;
    }

    /// How many characters are remembered.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.len
    }

    /// The lengths recorded so far, oldest first (tests).
    #[cfg(test)]
    pub fn entries(&self) -> Vec<u8> {
        (0..self.len)
            .map(|offset| self.keys[(self.start + offset) % MAX_SYNC_KEYS])
            .collect()
    }
}

impl Default for SyncState {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything a plan's events depend on besides the edit itself.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    /// Bundle identifier of the app being typed into.
    pub app: Option<&'a str>,
    /// Host settings.
    pub config: &'a Config,
}

/// Apps that mis-handle a two-code character in Unicode Compound, and that
/// take the Chromium autocomplete workaround (`OpenKey.mm:52-60`).
///
/// The legacy list is the Blink family plus the Edge channels; the additions
/// are the Chromium- and Electron-based browsers that share the same text
/// input path and are in use now. Edge's stable bundle id is
/// `com.microsoft.edgemac` (lower case, as it ships); the capitalised spelling
/// is kept for the builds that use it.
const CHROMIUM_APPS: &[&str] = &[
    "com.google.Chrome",
    "com.google.Chrome.beta",
    "com.google.Chrome.dev",
    "com.google.Chrome.canary",
    "org.chromium.Chromium",
    "com.brave.Browser",
    "com.brave.Browser.beta",
    "com.brave.Browser.nightly",
    "com.microsoft.edgemac",
    "com.microsoft.Edgemac",
    "com.microsoft.edgemac.Dev",
    "com.microsoft.edgemac.Beta",
    "com.microsoft.Edge",
    "com.microsoft.Edge.Dev",
    "com.microsoft.Edge.Beta",
    "com.microsoft.Edge.Canary",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "com.operasoftware.OperaGX",
    "company.thebrowser.Browser",
    "com.ardia.browser",
];

/// Apps that need `U+200C` instead of `U+202F` as the empty character
/// (`_niceSpaceApp`).
const NICE_SPACE_APPS: &[&str] = &["com.sublimetext.3", "com.sublimetext.2"];

/// The one app with a selection-based replacement instead of Backspaces
/// (`_recommendWorkaroundDisabledApp`).
const SPOTLIGHT: &str = "com.apple.Spotlight";

/// The empty character that defeats autocomplete on word replacement.
const EMPTY_CHARACTER: &str = "\u{202F}";

/// The variant the Sublime family needs.
const NICE_SPACE_CHARACTER: &str = "\u{200C}";

/// True for the Chromium text-input family.
///
/// An exact bundle id, or one of its per-web-app children
/// (`com.google.Chrome.app.<id>`): Chrome routes those through the same text
/// input path, which is why the legacy `containUnicodeCompoundApp` used
/// `hasPrefix`.
fn is_chromium_app(app: Option<&str>) -> bool {
    let Some(app) = app else {
        return false;
    };
    CHROMIUM_APPS.iter().any(|known| {
        app == *known
            || app
                .strip_prefix(known)
                .is_some_and(|rest| rest.starts_with(".app."))
    })
}

/// True when a two-code character must be deleted with a single Backspace:
/// Unicode Compound in the apps that already handle the second code
/// (`containUnicodeCompoundApp`, whose list is `com.apple.` as a prefix plus
/// the Chromium ids).
fn is_compound_app(app: Option<&str>) -> bool {
    app.is_some_and(|app| app.starts_with("com.apple.") || is_chromium_app(Some(app)))
}

/// True when the app deletes a base letter and its combining marks as one
/// character, so one Backspace is enough for a compound character.
///
/// The legacy `containUnicodeCompoundApp` decides this, and it is the only
/// reason `presses_for` ever answers one press for a two-code character. A test
/// that replays the posting stream into a field needs the same answer.
pub fn app_clusters_combining_marks(encoding: Encoding, app: Option<&str>) -> bool {
    encoding == Encoding::UnicodeCompound && is_compound_app(app)
}

/// True when `vFixRecommendBrowser` applies (`shouldUseRecommendWorkaround`).
fn uses_autocomplete_workaround(config: &Config, app: Option<&str>) -> bool {
    config.fix_recommend_browser && app != Some(SPOTLIGHT)
}

/// True when the app gets a selection replacement (`shouldUseSelectionReplacement`).
fn uses_selection_replacement(app: Option<&str>) -> bool {
    app == Some(SPOTLIGHT)
}

/// True when the app needs the Chromium variant of the workaround
/// (`vFixChromiumBrowser` plus the app being a member of the list).
fn uses_chromium_workaround(config: &Config, app: Option<&str>) -> bool {
    config.fix_chromium_browser && is_chromium_app(app)
}

/// True for the charsets where one character can occupy two codes on screen.
///
/// The legacy `IS_DOUBLE_CODE` covered VNI Windows and Unicode compound; CP1258
/// has the same shape (a low byte and sometimes a high one) and the transport
/// must bookkeep it too, or the stack misaligns and a rewrite deletes text the
/// user typed instead of its own character.
fn is_two_code_charset(encoding: Encoding) -> bool {
    matches!(
        encoding,
        Encoding::VniWindows | Encoding::UnicodeCompound | Encoding::Cp1258
    )
}

/// How many characters one engine unit puts on screen, and their lengths.
///
/// The split is [`Encoding::typed`](gokeys_core::Encoding::typed): a unit is
/// one character in Unicode and TCVN3, a base plus a combining mark in Unicode
/// compound, and one or two bytes in VNI Windows / CP1258.
fn unit_characters(unit: char, encoding: Encoding) -> ([char; 2], usize) {
    let (first, second) = encoding.typed(u32::from(unit));
    match second {
        Some(second) => ([first, second], 2),
        None => ([first, '\0'], 1),
    }
}

/// How many physical presses one logical move or deletion takes.
///
/// Legacy `SendBackspace`/`SendShiftAndLeftArrow`: one press, plus a second one
/// when the character in the buffer was two codes wide — except in Unicode
/// Compound inside the apps that expect the second code.
fn presses_for(sync: &mut SyncState, characters: u16, compound_exempt: bool) -> u16 {
    let mut presses = 0u16;
    for _ in 0..characters {
        let unit = sync.take();
        presses += if unit > 1 && !compound_exempt { 2 } else { 1 };
    }
    presses
}

/// Build the ordered event list for one plan: the pure part of the injector.
///
/// `edit + app + config + sync state -> events`. Deterministic, no OS call and
/// no allocation; `sync` is the injector's bookkeeping and is the only thing
/// this writes. The order is the legacy one (`OpenKey.mm:738-790`):
///
/// 1. the autocomplete workaround — an empty character, or a one-character
///    preselection in Chromium — unless the engine rewrote grammar (`ext` 4);
/// 2. a selection replacement in Spotlight, which needs no Backspace at all;
/// 3. the Backspaces;
/// 4. the replacement text.
pub fn steps<'a>(plan: &Plan<'a>, context: &Context<'_>, sync: &mut SyncState) -> Steps<'a> {
    let app = context.app;
    let config = context.config;
    let compound_exempt = config.encoding == Encoding::UnicodeCompound && is_compound_app(app);

    let mut back = plan.deletes;
    let mut steps = Steps::new();

    if plan.ext != Ext::GrammarRewrite && uses_autocomplete_workaround(config, app) {
        if uses_chromium_workaround(config, app) {
            // Select the character before the caret; the inserted text replaces
            // it. For one deletion that is the whole job. For more, the first
            // Backspace deletes the selection — one press, and it consumes no
            // more of the stack because the selection already did — and only the
            // remaining `back - 1` characters pop their own lengths. Popping
            // `back` after the selection read one character too far back and
            // deleted half of the word before it.
            if back > 0 {
                // One entry for the character being selected, then the rest:
                // the first Backspace deletes the selection and is not an extra
                // character beyond `back`.
                let selected = presses_for(sync, 1, compound_exempt);
                if back == 1 {
                    steps.push(Step::SelectLeft(selected));
                } else {
                    let rest = presses_for(sync, back - 1, compound_exempt);
                    steps.push(Step::SelectLeft(selected));
                    steps.push(Step::Backspace(1 + rest));
                }
                back = 0;
            }
        } else {
            let character = if app.is_some_and(|app| NICE_SPACE_APPS.contains(&app)) {
                NICE_SPACE_CHARACTER
            } else {
                EMPTY_CHARACTER
            };
            steps.push(Step::Text(character));
            // The sentinel is a character in the buffer, and it is deleted with
            // the rest: that is the extra `back` the legacy app counted.
            sync.push(1);
            back += 1;
        }
    }

    if uses_selection_replacement(app) && back > 0 {
        steps.push(Step::SelectLeft(presses_for(sync, back, compound_exempt)));
        back = 0;
    }

    if back > 0 {
        steps.push(Step::Backspace(presses_for(sync, back, compound_exempt)));
    }

    if !plan.text.is_empty() {
        // The step carries the packed text; the posting side splits it with the
        // same `Encoding::typed`, and the lengths recorded here are that split.
        steps.push(Step::Units(plan.text));
        for unit in plan.text.chars() {
            let (_, length) = unit_characters(unit, config.encoding);
            sync.push(length as u8);
        }
    }

    steps
}

/// Record one key the engine let through, the legacy `vDoNothing` bookkeeping.
///
/// `OpenKey.mm:720-736`: in a double-code charset, an ordinary key pushes one
/// length, a word break clears the stack, and Delete pops one — sending one
/// extra Backspace when the popped length was two codes and the app does not
/// expect the second one. Without this the stack misses every character the OS
/// typed itself, and the next replacement deletes one character too many.
///
/// Returns the extra Backspace the Delete needs, or 0.
pub fn record_pass_through(
    sync: &mut SyncState,
    key: Key,
    ext: Ext,
    config: &Config,
    app: Option<&str>,
) -> u16 {
    // Every charset that can put two codes on screen for one character keeps a
    // stack: VNI Windows, Unicode compound and CP1258. Leaving CP1258 out made
    // the stack misalign, so a space or a letter typed after a Vietnamese
    // character was deleted by the next rewrite.
    if !is_two_code_charset(config.encoding) {
        return 0;
    }
    match ext {
        Ext::WordBreak => {
            sync.clear();
            0
        }
        // `DeleteKey` is the engine's bookkeeping for the Backspace key, and it
        // is what the engine leaves behind: its Space branch never sets `ext`,
        // so the Space right after a Backspace also arrives marked DeleteKey.
        // Trusting the code alone made that Space pop a two-code length and
        // post an extra Backspace, deleting a tone mark or a letter. The key
        // itself is the only honest discriminator: only a Backspace deletes.
        Ext::DeleteKey if key.code == Code::Backspace => {
            if sync.len == 0 {
                // Nothing we typed is in the field: the OS deletes its own
                // character and we have nothing to correct.
                return 0;
            }
            let length = sync.take();
            let exempt = config.encoding == Encoding::UnicodeCompound && is_compound_app(app);
            u16::from(length > 1 && !exempt)
        }
        _ => {
            // An ordinary key: the OS types one keystroke, one character, one
            // code (legacy `InsertKeyLength(1)` — the engine only passes through
            // keys the keyboard produces, and a keyboard key is one cell).
            let _ = key;
            sync.push(1);
            0
        }
    }
}

/// The event source every posted event is created from.
///
/// Tagging the *source* is what makes every event made from it carry the
/// marker: a source's user data is inherited by the events it creates, and it
/// survives the trip through the event stream, which a value written on one
/// event does not (`CGEventSourceSetUserData`; the legacy app compared
/// `kCGEventSourceStateID` the same way). Without it the tap would read 0, take
/// our own output for a user key and feed it back into the engine.
fn event_source() -> ffi::CGEventSourceRef {
    use std::sync::OnceLock;
    static SOURCE: OnceLock<usize> = OnceLock::new();
    let pointer = *SOURCE.get_or_init(|| unsafe {
        let source = ffi::CGEventSourceCreate(ffi::K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
        if !source.is_null() {
            ffi::CGEventSourceSetUserData(source, EVENT_MARKER);
        }
        source as usize
    });
    pointer as ffi::CGEventSourceRef
}

/// Mark a synthetic event for the tap, and keep the window server from merging
/// it with the events posted around it.
///
/// The source already carries [`EVENT_MARKER`]; setting it per event too is
/// belt and braces for the taps that read the field from the event.
/// [`ffi::K_CG_EVENT_FLAG_MASK_NON_COALESCED`] is the part that matters:
/// without it Chromium and Electron apply only the last event of a burst, so the
/// delete half of a replacement is dropped and the field keeps the old text
/// while gaining the new one: `ả` then `r` renders `ảa` instead of `ar`.
unsafe fn stamp_event(event: ffi::CGEventRef) {
    ffi::CGEventSetIntegerValueField(event, ffi::K_CG_EVENT_SOURCE_USER_DATA, EVENT_MARKER);
    let flags = ffi::CGEventGetFlags(event) | ffi::K_CG_EVENT_FLAG_MASK_NON_COALESCED;
    ffi::CGEventSetFlags(event, flags);
}

/// Post one event: to the test sink when one is installed, otherwise to the
/// window server.
///
/// `create` builds the real event; it is only called when nothing records, so a
/// test never needs a window server, a permission or a real event. Every post in
/// this module goes through here, which is what makes the sink observe the same
/// order production posts in.
fn post(
    posted: Posted<'_>,
    down: impl FnOnce() -> ffi::CGEventRef,
    up: impl FnOnce() -> ffi::CGEventRef,
) -> bool {
    if sink_active() {
        let slot = SINK.get().expect("a sink is installed");
        let sink = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(sink) = sink.as_ref() {
            return sink(posted);
        }
    }
    let down = down();
    if down.is_null() {
        return false;
    }
    let up = up();
    unsafe {
        deliver(down);
        ffi::CFRelease(down);
        if !up.is_null() {
            deliver(up);
            ffi::CFRelease(up);
        }
    }
    true
}

/// Deliver one real event: through the running tap's proxy when there is one,
/// and at the HID tap only when the caller is not inside a callback.
///
/// Posting through the proxy is what orders our output with the user's keys.
unsafe fn deliver(event: ffi::CGEventRef) {
    let proxy = PROXY.with(Cell::get) as ffi::CGEventTapProxy;
    if proxy.is_null() {
        ffi::CGEventPost(ffi::K_CG_HID_EVENT_TAP, event);
    } else {
        ffi::CGEventTapPostEvent(proxy, event);
    }
}

/// Split off the next chunk of at most [`CHUNK_UNITS`] UTF-16 units.
fn next_chunk(text: &str) -> (&str, &str) {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        let width = character.len_utf16();
        if units + width > CHUNK_UNITS {
            return text.split_at(index);
        }
        units += width;
    }
    (text, "")
}

/// Posts an [`Edit`] with `CGEvent`. Implements
/// [`Injector`](gokeys_platform::Injector).
#[derive(Clone, Debug)]
pub struct CgEventInjector {
    strategy: Strategy,
    config: Config,
    app: Option<AppId>,
    sync: SyncState,
}

impl Default for CgEventInjector {
    fn default() -> Self {
        Self::new()
    }
}

impl CgEventInjector {
    /// The default injector: whole-string Unicode events.
    pub fn new() -> Self {
        Self {
            strategy: Strategy::Unicode,
            config: Config::default(),
            app: None,
            sync: SyncState::new(),
        }
    }

    /// The injector that posts one character per event.
    pub fn step_by_step() -> Self {
        Self {
            strategy: Strategy::StepByStep,
            ..Self::new()
        }
    }

    /// Read the posting workarounds from the host settings.
    ///
    /// A charset change invalidates the stack: the lengths in it were counted in
    /// the old charset, and applying them to text typed in the new one deletes
    /// the wrong number of characters.
    pub fn apply_settings(&mut self, config: &Config) {
        self.strategy = if config.send_key_step_by_step || config.fix_chromium_browser {
            Strategy::StepByStep
        } else {
            Strategy::Unicode
        };
        if self.config.encoding != config.encoding {
            self.sync.clear();
        }
        self.config = config.clone();
    }

    /// The strategy in use.
    pub fn strategy(&self) -> Strategy {
        self.strategy
    }

    /// The app the workarounds are following, if known.
    pub fn app(&self) -> Option<&AppId> {
        self.app.as_ref()
    }

    /// Whether posting can happen now: the OS grants it, or a test installed a
    /// recording sink, which takes the place of the window server.
    pub fn can_post(&self) -> bool {
        sink_active() || unsafe { ffi::CGPreflightPostEventAccess() }
    }

    /// Post the ordered steps of one plan. Thin on purpose: no decisions here.
    fn post_steps(&mut self, steps: &Steps<'_>) -> bool {
        for step in steps.iter() {
            let posted = match step {
                Step::Backspace(times) => (0..times).all(|_| self.post_key(ffi::KVK_DELETE, 0)),
                Step::SelectLeft(times) => (0..times)
                    .all(|_| self.post_key(ffi::KVK_LEFT, ffi::K_CG_EVENT_FLAG_MASK_SHIFT)),
                Step::Text(text) => self.post_literal(text),
                Step::Units(text) => self.post_engine_text(text),
            };
            if !posted {
                return false;
            }
        }
        true
    }

    /// One key down/up pair with `flags` added to both halves.
    fn post_key(&self, keycode: u16, flags: u64) -> bool {
        let half = |down| unsafe {
            let event = ffi::CGEventCreateKeyboardEvent(event_source(), keycode, down);
            if !event.is_null() {
                if flags != 0 {
                    ffi::CGEventSetFlags(event, ffi::CGEventGetFlags(event) | flags);
                }
                stamp_event(event);
            }
            event
        };
        post(Posted::Key(keycode, flags), || half(true), || half(false))
    }

    /// Post characters that are already what the field holds.
    fn post_literal(&self, text: &str) -> bool {
        match self.strategy {
            Strategy::Unicode => {
                let mut rest = text;
                while !rest.is_empty() {
                    let (chunk, tail) = next_chunk(rest);
                    if !self.post_str(chunk) {
                        return false;
                    }
                    rest = tail;
                }
                true
            }
            Strategy::StepByStep => text.chars().all(|character| self.post_char(character)),
        }
    }

    /// Post one engine text: split the packed units with the charset, then send
    /// the characters the field will hold.
    ///
    /// Both the split and the chunking run through a fixed stack buffer, so the
    /// callback allocates nothing on the posting path.
    fn post_engine_text(&self, text: &str) -> bool {
        let encoding = self.config.encoding;
        let mut buf = [0u16; CHUNK_UNITS];
        let mut len = 0usize;
        for unit in text.chars() {
            let (first, second) = encoding.typed(u32::from(unit));
            for character in [Some(first), second].into_iter().flatten() {
                let width = character.len_utf16();
                if len + width > CHUNK_UNITS {
                    if !self.post_units(&buf[..len]) {
                        return false;
                    }
                    len = 0;
                }
                if self.strategy == Strategy::StepByStep {
                    if !self.post_char(character) {
                        return false;
                    }
                    continue;
                }
                let encoded = character.encode_utf16(&mut buf[len..]);
                len += width;
                debug_assert_eq!(encoded.len(), width);
            }
        }
        len == 0 || self.post_units(&buf[..len])
    }

    /// One Unicode event pair carrying one character.
    fn post_char(&self, character: char) -> bool {
        let mut buf = [0u16; 2];
        let units = character.encode_utf16(&mut buf);
        self.post_units(units)
    }

    /// One Unicode event pair carrying a string, split at [`CHUNK_UNITS`].
    fn post_str(&self, text: &str) -> bool {
        let mut rest = text;
        while !rest.is_empty() {
            let (chunk, tail) = next_chunk(rest);
            let mut buf = [0u16; CHUNK_UNITS];
            let mut len = 0usize;
            for character in chunk.chars() {
                let width = character.len_utf16();
                let encoded = character.encode_utf16(&mut buf[len..]);
                len += width;
                debug_assert_eq!(encoded.len(), width);
            }
            if !self.post_units(&buf[..len]) {
                return false;
            }
            rest = tail;
        }
        true
    }

    /// One Unicode event pair carrying these UTF-16 units.
    fn post_units(&self, units: &[u16]) -> bool {
        if units.is_empty() {
            return true;
        }
        let half = |down| unsafe {
            let event = ffi::CGEventCreateKeyboardEvent(event_source(), 0, down);
            if !event.is_null() {
                if down {
                    // Only the key-down carries the text. TextKit ignores a
                    // string on key-up, but Chromium and Electron insert it
                    // again: one conversion arrived as "ââ" because both events
                    // carried it.
                    ffi::CGEventKeyboardSetUnicodeString(event, units.len(), units.as_ptr());
                }
                stamp_event(event);
            }
            event
        };
        // The conversion exists only for a test's assertion.
        let text = sink_active().then(|| String::from_utf16_lossy(units));
        let positive = text.as_deref().unwrap_or("");
        post(Posted::Text(positive), || half(true), || half(false))
    }
}

impl Injector for CgEventInjector {
    fn set_config(&mut self, config: &Config) {
        self.apply_settings(config);
    }

    fn set_app(&mut self, app: &AppId) {
        if self.app.as_ref() != Some(app) {
            self.app = Some(app.clone());
            // A different app is a different field: the character lengths
            // remembered for this one say nothing about it.
            self.sync.clear();
        }
    }

    fn new_session(&mut self) {
        // A click, an app switch or a lost session means the caret is somewhere
        // this stack cannot describe: forget every length rather than delete a
        // character the user typed in another field (legacy `RequestNewSession`).
        self.sync.clear();
    }

    fn passed_through(&mut self, key: Key, ext: Ext) {
        let app = self.app.as_ref().map(AppId::as_str);
        let extra = record_pass_through(&mut self.sync, key, ext, &self.config, app);
        if extra > 0 {
            // The user's Backspace deleted the first code; the second one is
            // ours to delete.
            for _ in 0..extra {
                if !self.post_key(ffi::KVK_DELETE, 0) {
                    break;
                }
            }
        }
    }

    fn apply(&mut self, edit: &Edit) -> bool {
        let Some(plan) = plan(edit) else {
            // Pass-through or a refused batch: nothing to post.
            return matches!(edit, Edit::PassThrough { .. });
        };
        if !self.can_post() {
            return false;
        }
        let context = Context {
            app: self.app.as_ref().map(AppId::as_str),
            config: &self.config,
        };
        let steps = steps(&plan, &context, &mut self.sync);
        self.post_steps(&steps)
    }

    fn replay(&mut self, key: Key) -> bool {
        if !self.can_post() {
            return false;
        }
        // The key is replayed as the user pressed it, modifiers included:
        // Shift+Enter is a newline in a chat app while plain Enter sends, and
        // Shift+Left extends a selection where Left only moves. Only Shift can
        // be held here — Command, Control and Option make the key a shortcut,
        // and the processor passes those through before the engine sees them.
        let flags = if key.mods.shift {
            ffi::K_CG_EVENT_FLAG_MASK_SHIFT
        } else {
            0
        };
        let posted = match key.code {
            Code::Char(character) => {
                // The replay is a character in the field like any other: it
                // goes on the stack, or the next replacement under-deletes.
                let length = unit_characters(character, self.config.encoding).1;
                let mut buffer = [0u8; 4];
                let text = character.encode_utf8(&mut buffer);
                if self.post_engine_text(text) {
                    self.sync.push(length as u8);
                    true
                } else {
                    false
                }
            }
            Code::Space => self.replay_named(ffi::KVK_SPACE, flags),
            Code::Backspace => self.replay_named(ffi::KVK_DELETE, flags),
            Code::Return => self.replay_named(return_keycode(), flags),
            Code::Tab => self.replay_named(ffi::KVK_TAB, flags),
            Code::Escape => self.replay_named(ffi::KVK_ESCAPE, flags),
            Code::Left => self.replay_named(ffi::KVK_LEFT, flags),
            Code::Right => self.replay_named(ffi::KVK_RIGHT, flags),
            Code::Up => self.replay_named(ffi::KVK_UP, flags),
            Code::Down => self.replay_named(ffi::KVK_DOWN, flags),
            Code::Unknown(_) => false,
            _ => false,
        };
        if posted
            && matches!(
                &key.code,
                Code::Return
                    | Code::Tab
                    | Code::Left
                    | Code::Right
                    | Code::Up
                    | Code::Down
                    | Code::Escape
            )
        {
            // The caret left the text this stack describes. The pass-through
            // path clears it for a word break (`record_pass_through`,
            // `Ext::WordBreak`); the replayed key must do the same, or the
            // next replacement measures its deletes from the old line.
            self.sync.clear();
        }
        posted
    }
}

/// Return or keypad Enter, whichever the person pressed.
///
/// Both mean `Code::Return` to the engine, so the code alone cannot tell them
/// apart; the tap recorded the physical key of this press (`crate::physical`).
/// Anything that is neither (a test, a synthetic key) is posted as Return.
fn return_keycode() -> u16 {
    match crate::physical::current() {
        Some(ffi::KVK_RETURN) => ffi::KVK_RETURN,
        Some(76) => 76,
        _ => ffi::KVK_RETURN,
    }
}

impl CgEventInjector {
    /// Replay a named key with `flags`, recording what it puts in the field.
    fn replay_named(&mut self, keycode: u16, flags: u64) -> bool {
        if !self.post_key(keycode, flags) {
            return false;
        }
        match keycode {
            ffi::KVK_SPACE => self.sync.push(1),
            ffi::KVK_DELETE => {
                self.sync.take();
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Engine, Method, Replay};
    use std::sync::{Arc, Mutex};

    fn config() -> Config {
        Config {
            method: Method::Telex,
            spell_checking: true,
            ..Config::default()
        }
    }

    fn replace(back: u16, text: &str, ext: Ext) -> Edit {
        Edit::Replace {
            back,
            text: text.to_owned(),
            replay: Replay::No,
            ext,
        }
    }

    fn only(recommend: bool, chromium: bool) -> Config {
        Config {
            fix_recommend_browser: recommend,
            fix_chromium_browser: chromium,
            ..config()
        }
    }

    fn steps_for<'a>(edit: &'a Edit, app: Option<&str>, config: &Config) -> Vec<Step<'a>> {
        let mut sync = SyncState::new();
        steps_for_sync(edit, app, config, &mut sync)
    }

    fn steps_for_sync<'a>(
        edit: &'a Edit,
        app: Option<&str>,
        config: &Config,
        sync: &mut SyncState,
    ) -> Vec<Step<'a>> {
        let plan = plan(edit).expect("a plan for this edit");
        let context = Context { app, config };
        steps(&plan, &context, sync).iter().collect()
    }

    // ---- recording sink -------------------------------------------------

    thread_local! {
        // The current test's log, so a mid-run assertion can read it.
        static CURRENT_LOG: std::cell::RefCell<Option<Arc<Mutex<Vec<Event>>>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The events posted so far in this test.
    fn events_now() -> Vec<Event> {
        CURRENT_LOG.with(|slot| {
            slot.borrow()
                .as_ref()
                .map(|log| log.lock().unwrap().clone())
                .unwrap_or_default()
        })
    }

    /// What the injector posted, in order.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Event {
        Backspace,
        SelectLeft,
        Space,
        Text(String),
    }

    /// Install a sink for the duration of `body` and return what it saw.
    ///
    /// The workarounds are off unless `settings` says otherwise: the counts
    /// these tests assert on are the charset bookkeeping alone, and the matrix
    /// has its own test.
    fn record_with<R>(
        settings: &Config,
        body: impl FnOnce(&mut CgEventInjector) -> R,
    ) -> (R, Vec<Event>) {
        let _serial = sink_lock();
        let log = Arc::new(Mutex::new(Vec::new()));
        CURRENT_LOG.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&log)));
        let sink_log = Arc::clone(&log);
        set_sink(Some(Box::new(move |posted: Posted<'_>| {
            let event = match typing(posted) {
                Typing::Backspace => Event::Backspace,
                Typing::SelectLeft => Event::SelectLeft,
                Typing::Space => Event::Space,
                Typing::Text(text) => Event::Text(text.to_owned()),
                other => panic!("unexpected posted event {other:?}"),
            };
            sink_log.lock().unwrap().push(event);
            true
        })));
        let mut injector = CgEventInjector::new();
        injector.apply_settings(settings);
        let result = body(&mut injector);
        set_sink(None);
        let events = log.lock().unwrap().clone();
        (result, events)
    }

    /// Serializes the tests that install the process-wide sink.
    fn sink_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| std::sync::Mutex::new(()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `record_with` with the workarounds off.
    fn record<R>(body: impl FnOnce(&mut CgEventInjector) -> R) -> (R, Vec<Event>) {
        record_with(&only(false, false), body)
    }

    /// The field these tests type into. One model, shared with the daemon's
    /// end-to-end typing test, so "what the user sees" means the same thing in
    /// both.
    type Field = gokeys_platform::testing::TextField;

    /// Apply one recorded event to the field.
    fn apply(field: &mut Field, event: &Event) {
        match event {
            Event::Backspace => field.backspace(),
            Event::SelectLeft => field.select_left(),
            Event::Space => field.insert(" "),
            Event::Text(text) => field.insert(text),
        }
    }

    /// Type `input` key by key through the real engine and injector, applying
    /// everything to a field, and return what the field holds.
    ///
    /// This is the whole path: `Engine::feed` -> `plan` -> `steps` ->
    /// `Injector::apply` / `Injector::replay` / `Injector::passed_through`
    /// -> `post_*` -> the sink. A pass-through key is typed by the OS, which the
    /// same branch models.
    fn type_in_field(input: &str, config: &Config) -> String {
        type_in_app(input, config, None)
    }

    /// The same, typing into `app` so the per-app workarounds are exercised.
    fn type_in_app(input: &str, config: &Config, app: Option<&str>) -> String {
        let _serial = sink_lock();
        let mut engine = Engine::new(config.clone());
        let mut field = Field::default();
        let log: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
        CURRENT_LOG.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&log)));
        let sink_log = Arc::clone(&log);
        set_sink(Some(Box::new(move |posted: Posted<'_>| {
            let event = match typing(posted) {
                Typing::Backspace => Event::Backspace,
                Typing::SelectLeft => Event::SelectLeft,
                Typing::Space => Event::Space,
                Typing::Text(text) => Event::Text(text.to_owned()),
                other => panic!("unexpected posted event {other:?}"),
            };
            sink_log.lock().unwrap().push(event);
            true
        })));
        let mut injector = CgEventInjector::new();
        injector.apply_settings(config);
        if let Some(app) = app {
            injector.set_app(&AppId::new(app));
        }
        let drain = |field: &mut Field, log: &Arc<Mutex<Vec<Event>>>| {
            let mut log = log.lock().unwrap();
            for event in log.iter() {
                apply(field, event);
            }
            log.clear();
        };
        for character in input.chars() {
            let key = Key::new(match character {
                ' ' => Code::Space,
                '\u{8}' => Code::Backspace,
                other => Code::Char(other),
            });
            if key.code == Code::Backspace {
                // The user pressed ⌫. Usually the engine just records it and
                // lets the OS delete (`vDoNothing`), and the injector may delete
                // the second code of a two-code character. But the engine *can*
                // rewrite on ⌫ (`toans`, ⌫): then the edit is the whole action
                // and the OS deletes nothing.
                let edit = engine.feed(key);
                if edit.is_consumed() {
                    assert!(injector.apply(&edit), "a ⌫ edit must post");
                    drain(&mut field, &log);
                } else {
                    injector.passed_through(key, edit.ext());
                    drain(&mut field, &log);
                    field.backspace();
                }
                continue;
            }
            let edit = engine.feed(key);
            if edit.is_consumed() {
                assert!(injector.apply(&edit), "the edit must post");
                if matches!(
                    &edit,
                    Edit::Replace {
                        replay: Replay::Yes | Replay::YesAndStartNewSession,
                        ..
                    } | Edit::Macro {
                        replay: Replay::Yes | Replay::YesAndStartNewSession,
                        ..
                    }
                ) {
                    injector.replay(key);
                }
                drain(&mut field, &log);
            } else {
                // The OS types the key itself, and the injector records what
                // that puts in the field.
                injector.passed_through(key, edit.ext());
                drain(&mut field, &log);
                if key.code == Code::Space {
                    field.insert(" ");
                } else if let Some(text) = key.text() {
                    field.insert(&text.to_string());
                }
            }
        }
        set_sink(None);
        field.text()
    }

    /// Decode what a field holds in `encoding` back to Unicode text.
    ///
    /// A legacy charset's field holds bytes, not the letters the user reads:
    /// the app draws them with the charset's font. Round-tripping through the
    /// converter is how two fields can be compared.
    fn decoded(field: &str, encoding: Encoding) -> String {
        gokeys_core::convert(
            field,
            &gokeys_core::ConvertOptions {
                from: encoding,
                to: Encoding::Unicode,
                ..Default::default()
            },
        )
    }

    // ---- the tests ------------------------------------------------------

    #[test]
    fn settings_choose_the_workaround_strategy() {
        let mut injector = CgEventInjector::new();
        assert_eq!(injector.strategy(), Strategy::Unicode);

        let stepped = Config {
            send_key_step_by_step: true,
            ..Config::default()
        };
        injector.apply_settings(&stepped);
        assert_eq!(injector.strategy(), Strategy::StepByStep);

        let chromium = Config {
            fix_chromium_browser: true,
            ..stepped
        };
        injector.apply_settings(&chromium);
        assert_eq!(injector.strategy(), Strategy::StepByStep);

        injector.apply_settings(&Config::default());
        assert_eq!(injector.strategy(), Strategy::Unicode);
    }

    /// The tap must recognise our own output, or it feeds it back into the
    /// engine forever. The marker is set on the *source*, which every event made
    /// from it inherits and which survives the stream; the per-event field is
    /// only belt and braces.
    #[test]
    fn the_event_source_carries_the_marker() {
        let source = event_source();
        assert!(!source.is_null(), "CGEventSourceCreate");
        let user_data = unsafe { ffi::CGEventSourceGetUserData(source) };
        assert_eq!(
            user_data, EVENT_MARKER,
            "CGEventSourceSetUserData must have tagged the source, not a single event"
        );
        // An event created from it inherits the user data.
        let event = unsafe { ffi::CGEventCreateKeyboardEvent(source, ffi::KVK_DELETE, true) };
        assert!(!event.is_null());
        let inherited =
            unsafe { ffi::CGEventGetIntegerValueField(event, ffi::K_CG_EVENT_SOURCE_USER_DATA) };
        unsafe { ffi::CFRelease(event) };
        assert_eq!(inherited, EVENT_MARKER, "an event from the tagged source");
    }

    #[test]
    fn a_pass_through_edit_needs_no_posting_and_always_succeeds() {
        let mut injector = CgEventInjector::new();
        assert!(injector.apply(&Edit::PassThrough { ext: Ext::None }));
    }

    #[test]
    fn an_edit_is_refused_before_posting_when_the_budget_is_exceeded() {
        let mut injector = CgEventInjector::new();
        let edit = replace(crate::inject::MAX_DELETES + 1, "x", Ext::None);
        assert!(!injector.apply(&edit));
    }

    /// Chromium's preselection in a two-code charset must not reach one
    /// character too far back (#56): the first Backspace deletes the selection,
    /// so only `back - 1` characters pop their own lengths.
    #[test]
    fn the_chromium_preselection_does_not_over_delete() {
        let settings = Config {
            fix_recommend_browser: true,
            fix_chromium_browser: true,
            encoding: Encoding::VniWindows,
            ..config()
        };
        // The stack the field really has for `đất` — đ and ấ are one code each
        // in VNI, ư is two in CP1258 — plus one older character.
        let mut sync = SyncState::new();
        for width in [2, 1, 1] {
            sync.push(width);
        }
        // The verifier's probe: back=2 over a stack whose widths are [2, 1, 1].
        let edit = replace(2, "ất", Ext::None);
        let plan = plan(&edit).expect("a plan");
        let context = Context {
            app: Some("com.google.Chrome"),
            config: &settings,
        };
        let steps: Vec<Step> = steps(&plan, &context, &mut sync).iter().collect();

        // One Shift+Left selects the character under the caret (one code here);
        // one Backspace deletes the selection and consumes no further length;
        // the remaining back-1 character pops its own. Two Backspaces, and two
        // entries consumed — the older two-code character survives untouched.
        assert_eq!(
            steps,
            [Step::SelectLeft(1), Step::Backspace(2), Step::Units("ất")]
        );
        // The oldest two-code character was never popped, and the replacement's
        // own two characters were recorded on top of it.
        assert_eq!(
            sync.entries(),
            [2, 1, 1],
            "the character before the word survived, and `ất` was recorded"
        );
    }

    /// The workaround matrix of `docs/05-feature-parity.md` §6, against
    /// `OpenKey.mm:738-790`.
    #[test]
    fn per_app_workarounds_match_legacy() {
        let both = only(true, true);
        let recommend_only = only(true, false);
        let off = only(false, false);
        let edit = replace(3, "ả", Ext::None);

        // Chromium with the Chromium fix: preselect one character, delete the
        // rest, insert.
        assert_eq!(
            steps_for(&edit, Some("com.google.Chrome"), &both),
            [Step::SelectLeft(1), Step::Backspace(3), Step::Units("ả"),]
        );

        // The Chromium fix off: the empty character, and one extra deletion.
        assert_eq!(
            steps_for(&edit, Some("com.google.Chrome"), &recommend_only),
            [
                Step::Text(EMPTY_CHARACTER),
                Step::Backspace(4),
                Step::Units("ả"),
            ]
        );

        // A single-character rewrite in Chromium needs no Backspace at all.
        assert_eq!(
            steps_for(
                &replace(1, "ả", Ext::None),
                Some("com.google.Chrome"),
                &both
            ),
            [Step::SelectLeft(1), Step::Units("ả")]
        );

        // A Chrome web app goes through the same text input path.
        assert_eq!(
            steps_for(
                &edit,
                Some("com.google.Chrome.app.fmgjjgmmbhjnmkjbbmp"),
                &both
            ),
            [Step::SelectLeft(1), Step::Backspace(3), Step::Units("ả"),]
        );

        // Stable Edge is `com.microsoft.edgemac`, lower case.
        assert_eq!(
            steps_for(&edit, Some("com.microsoft.edgemac"), &both),
            [Step::SelectLeft(1), Step::Backspace(3), Step::Units("ả"),]
        );

        // Sublime needs the other empty character.
        assert_eq!(
            steps_for(&edit, Some("com.sublimetext.3"), &recommend_only),
            [
                Step::Text(NICE_SPACE_CHARACTER),
                Step::Backspace(4),
                Step::Units("ả"),
            ]
        );

        // Safari is `com.apple.` but not in the Chromium list: empty character.
        assert_eq!(
            steps_for(&edit, Some("com.apple.Safari"), &both),
            [
                Step::Text(EMPTY_CHARACTER),
                Step::Backspace(4),
                Step::Units("ả"),
            ]
        );

        // Spotlight replaces a selection: no Backspace, no empty character.
        assert_eq!(
            steps_for(&edit, Some(SPOTLIGHT), &both),
            [Step::SelectLeft(3), Step::Units("ả")]
        );

        // A grammar rewrite already fixed the word: no workaround at all.
        assert_eq!(
            steps_for(
                &replace(3, "ả", Ext::GrammarRewrite),
                Some("com.google.Chrome"),
                &both
            ),
            [Step::Backspace(3), Step::Units("ả")]
        );

        // The setting off means plain delete and insert everywhere.
        assert_eq!(
            steps_for(&edit, Some("com.google.Chrome"), &off),
            [Step::Backspace(3), Step::Units("ả")]
        );

        // An unknown app gets the empty character, as legacy did for nil.
        assert_eq!(
            steps_for(&edit, None, &recommend_only),
            [
                Step::Text(EMPTY_CHARACTER),
                Step::Backspace(4),
                Step::Units("ả"),
            ]
        );

        // No plan is ever longer than `Steps::CAPACITY`.
        for app in [
            Some("com.google.Chrome"),
            Some(SPOTLIGHT),
            Some("com.sublimetext.3"),
            None,
        ] {
            assert!(steps_for(&edit, app, &both).len() <= Steps::CAPACITY);
        }
    }

    /// The charset split: every encoding puts the same text in the field.
    #[test]
    fn every_encoding_types_the_same_word() {
        for input in ["arr", "ddas", "tieengs", "vieejt", "dduwowngf"] {
            let unicode = type_in_field(input, &config());
            for encoding in Encoding::ALL {
                let settings = Config {
                    encoding,
                    ..config()
                };
                let field = type_in_field(input, &settings);
                // Case-insensitive: the one-byte charsets store the byte, and
                // which case that byte draws is the app font's business (the
                // converter infers it from the table column, and gets `Á` for
                // 0xB8 where the font draws `á`). This test is about the
                // charset mapping, not about case.
                assert_eq!(
                    decoded(&field, encoding).to_lowercase(),
                    unicode.to_lowercase(),
                    "{input:?} in {encoding:?} holds {field:?}"
                );
            }
        }
    }

    /// A two-code character takes two Backspaces, a one-code character one.
    /// The counts come from the charset split, not from a guess about the
    /// character.
    #[test]
    fn the_deletion_count_follows_the_charset_split() {
        // `đ` is one code in VNI Windows; `ư` (ö) is one; a marked vowel is two.
        let vni = Config {
            encoding: Encoding::VniWindows,
            ..config()
        };
        let compound = Config {
            encoding: Encoding::UnicodeCompound,
            ..config()
        };

        for settings in [&vni, &compound] {
            let (_, events) = record(|injector| {
                let mut engine = Engine::new(settings.clone());
                let mut log = Vec::new();
                for character in "ddas".chars() {
                    let edit = engine.feed(Key::new(Code::Char(character)));
                    if edit.is_consumed() {
                        injector.apply(&edit);
                    } else {
                        injector.passed_through(Key::new(Code::Char(character)), edit.ext());
                    }
                    log.push(edit);
                }
                log
            });
            // d pass, d -> đ, a pass, s -> á with back=1.
            // Deleting one character of "đa" must be one Backspace: both are one
            // code each, so neither the `đ` nor the `a` may be deleted.
            // `d d` -> đ (one Backspace for the first d), `a` passes through,
            // `s` -> á (one Backspace for the a). Four would mean the stack
            // still held the two-code length of đ, which is the bug: the
            // replacement then deletes đ as well.
            let backspaces = events
                .iter()
                .filter(|event| matches!(event, Event::Backspace))
                .count();
            assert_eq!(
                backspaces, 2,
                "one Backspace per replaced character, none for đ: {events:?}"
            );
        }

        // A user Backspace over a two-code character needs a second one.
        let quiet = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let (_, events) = record_with(&quiet, |injector| {
            let mut engine = Engine::new(quiet.clone());
            // `as` -> á, so the field holds the two codes of á.
            for character in "as".chars() {
                let edit = engine.feed(Key::new(Code::Char(character)));
                if edit.is_consumed() {
                    injector.apply(&edit);
                } else {
                    injector.passed_through(Key::new(Code::Char(character)), edit.ext());
                }
            }
            let delete = engine.feed(Key::new(Code::Backspace));
            assert!(matches!(delete, Edit::PassThrough { .. }), "{delete:?}");
            injector.passed_through(Key::new(Code::Backspace), delete.ext());
        });
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Backspace))
                .count(),
            2,
            "the user deleted one code, the transport deletes the other: {events:?}"
        );
    }

    /// A replacement that follows characters the engine let through must
    /// delete only its own characters.
    #[test]
    fn pass_through_keys_keep_the_deletion_count_aligned() {
        // `ddas` in VNI Windows: `đ` then `a` then `s` rewrites the `a` only.
        let settings = Config {
            encoding: Encoding::VniWindows,
            ..config()
        };
        let field = type_in_field("ddas", &settings);
        assert_eq!(decoded(&field, Encoding::VniWindows), "đá");
        assert_eq!(
            type_in_field("ddas", &config()),
            "đá",
            "the same word in Unicode, which is the reference"
        );
    }

    /// Keys arrive back to back; the posting order must keep them that way.
    ///
    /// This drives the real injector: `apply`, `replay` and `passed_through`
    /// post synchronously through the recording sink, which is where `deliver`
    /// would put them in the stream. The old poster thread posted from another
    /// thread after a sleep, so the next key overtook the replacement and the
    /// field kept the character it was supposed to delete.
    #[test]
    fn fast_typing_keeps_key_order() {
        assert_eq!(type_in_field("arr", &config()), "ar");
        assert_eq!(type_in_field("tieengs", &config()), "tiếng");
        assert_eq!(type_in_field("vieejt", &config()), "việt");
        assert_eq!(type_in_field("tieengs vieejt", &config()), "tiếng việt");
        // A word that ends in a replayed key: `ddd` restores `dd` and replays
        // the third `d`, and the golden vectors pin the result.
        assert_eq!(type_in_field("ddd", &config()), "dd");
        assert_eq!(type_in_field("aaa", &config()), "aa");
        assert_eq!(type_in_field("dddd", &config()), "dđ");
    }

    /// Everything an edit posts, in order, through the real path.
    #[test]
    fn an_edit_posts_synchronously_in_count_order() {
        let (posted, events) = record(|injector| {
            let edit = replace(3, "ả", Ext::None);
            let posted = injector.apply(&edit);
            // The assertion is *here*, before anything else can happen: a
            // posting helper thread would leave this empty and fail, which is
            // what the old posting thread did to `a r r` in Chromium.
            assert_eq!(
                events_now(),
                [
                    Event::Backspace,
                    Event::Backspace,
                    Event::Backspace,
                    Event::Text("ả".to_owned()),
                ],
                "every event of one edit must be posted before apply returns"
            );
            posted
        });
        assert!(posted);
        assert_eq!(
            events,
            [
                Event::Backspace,
                Event::Backspace,
                Event::Backspace,
                Event::Text("ả".to_owned()),
            ]
        );

        // A mode that re-runs the engine before the previous edit was posted
        // would interleave: nothing is queued, so the next call starts after
        // the last event of the previous one.
        let (_, events) = record(|injector| {
            injector.apply(&replace(1, "â", Ext::None));
            injector.apply(&replace(1, "ấ", Ext::None));
        });
        assert_eq!(
            events,
            [
                Event::Backspace,
                Event::Text("â".to_owned()),
                Event::Backspace,
                Event::Text("ấ".to_owned()),
            ]
        );
    }

    /// The user's text survives a rewrite: whole sentences with spaces, in every
    /// charset, including CP1258 (a two-code charset the pass-through hook used
    /// to ignore, so a rewrite deleted the space or the next letter).
    #[test]
    fn sentences_survive_in_every_encoding() {
        for input in [
            "as as as aa",
            "ddaast nuwowcs",
            "muoons ddi hocj tieengs vieejt",
            "tieengs vieejt laf mootj ngon nguwj ddasc bietj",
        ] {
            let unicode = type_in_field(input, &config());
            for encoding in Encoding::ALL {
                let settings = Config {
                    encoding,
                    ..config()
                };
                assert_eq!(
                    decoded(&type_in_field(input, &settings), encoding).to_lowercase(),
                    unicode.to_lowercase(),
                    "{input:?} in {encoding:?}"
                );
            }
        }
    }

    /// Space right after a Backspace: the engine leaves `Ext::DeleteKey` on the
    /// Space edit, and trusting it popped a two-code length and posted an extra
    /// Backspace, deleting the tone mark or the letter before the caret.
    #[test]
    fn a_space_after_a_backspace_keeps_the_text() {
        for encoding in [
            Encoding::VniWindows,
            Encoding::UnicodeCompound,
            Encoding::Cp1258,
        ] {
            let settings = Config {
                encoding,
                ..config()
            };
            let typed = type_in_field("nuwowcs\u{8} ", &settings);
            let unicode = type_in_field("nuwowcs\u{8} ", &config());
            assert_eq!(
                decoded(&typed, encoding).to_lowercase(),
                unicode.to_lowercase(),
                "{encoding:?} holds {typed:?}; the space must not delete a character"
            );
        }
    }

    /// A user Backspace inside a word: the transport deletes the second code,
    /// and only that.
    #[test]
    fn a_user_backspace_deletes_one_character_in_every_encoding() {
        // Type `as` (one character, á) then ⌫: the whole character goes, in
        // every charset — including the ones where á occupies two codes, where
        // the transport has to delete the second code itself.
        for encoding in Encoding::ALL {
            let settings = Config {
                encoding,
                ..config()
            };
            let typed = type_in_field("as\u{8}", &settings);
            assert_eq!(
                decoded(&typed, encoding),
                "",
                "{encoding:?} holds {typed:?}; nothing of á may be left behind"
            );
        }
    }

    /// More than the stack's capacity of characters without a word break.
    ///
    /// The entries that matter are the characters nearest the caret, so a full
    /// stack must forget the oldest. The long line here is chosen so the two
    /// ends differ: the first 600 characters are one code each, the last one is
    /// two codes (`á` in CP1258), so with the newest dropped and the oldest kept
    /// the Backspace under-deletes and leaves half a character behind.
    #[test]
    fn the_bookkeeping_survives_a_line_longer_than_its_capacity() {
        // Drive the stack itself: fill it past its capacity with the length of
        // a two-code character, then pop every entry. Dropping the newest
        // pushes keeps 1s at the top and every pop under-deletes; keeping the
        // newest keeps the 2s.
        let settings = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let mut sync = SyncState::new();
        // Fill it with one-code lengths, then push two-code ones past the
        // capacity: the two-code entries are the newest and must be the ones
        // kept, or the next rewrite pops a 1 where the field needs a 2.
        for _ in 0..MAX_SYNC_KEYS {
            sync.push(1);
        }
        for _ in 0..5 {
            sync.push(2);
        }
        assert_eq!(sync.len(), MAX_SYNC_KEYS, "bounded, fixed memory");
        for expected in [2, 2, 2, 2, 2] {
            assert_eq!(
                sync.take(),
                expected,
                "the newest lengths must be on top, not dropped"
            );
        }
        assert_eq!(sync.take(), 1, "the old entries are still underneath");
        assert_eq!(sync.len(), MAX_SYNC_KEYS - 6);

        // And through the real engine: a line longer than the stack typed with
        // no word break must still rewrite correctly at its end.
        let input = format!("{}as ", "a".repeat(MAX_SYNC_KEYS + 40));
        for encoding in [
            Encoding::VniWindows,
            Encoding::UnicodeCompound,
            Encoding::Cp1258,
        ] {
            let typed = type_in_field(
                &input,
                &Config {
                    encoding,
                    ..settings.clone()
                },
            );
            assert_eq!(
                decoded(&typed, encoding).to_lowercase(),
                type_in_field(&input, &config()).to_lowercase(),
                "{encoding:?}"
            );
        }
    }

    /// A click moves the caret somewhere the stack cannot describe: it must be
    /// forgotten, or the next Backspace deletes a character from another field.
    #[test]
    fn a_new_session_forgets_the_stack() {
        let quiet = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let mut claimed: Vec<Event> = Vec::new();
        let (_, events) = record_with(&quiet, |injector| {
            let mut engine = Engine::new(quiet.clone());
            for character in "as".chars() {
                let edit = engine.feed(Key::new(Code::Char(character)));
                if edit.is_consumed() {
                    injector.apply(&edit);
                } else {
                    injector.passed_through(Key::new(Code::Char(character)), edit.ext());
                }
            }
            // The user clicked into another field.
            injector.new_session();
            let before = events_now().len();
            // Backspace there: nothing of ours is in front of that caret, so the
            // transport must not post a second Backspace.
            injector.passed_through(Key::new(Code::Backspace), Ext::DeleteKey);
            claimed = events_now()[before..].to_vec();
        });
        assert!(
            !claimed.iter().any(|event| matches!(event, Event::Backspace)),
            "a click must forget the lengths, so ⌫ posts nothing extra: {claimed:?} (all {events:?})"
        );
    }

    /// Switching charset changes what one character costs: the old lengths are
    /// meaningless and must not be applied to text typed afterwards.
    #[test]
    fn a_charset_change_forgets_the_stack() {
        let vni = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let mut claimed: Vec<Event> = Vec::new();
        let (_, events) = record_with(&vni, |injector| {
            let mut engine = Engine::new(vni.clone());
            for character in "as".chars() {
                let edit = engine.feed(Key::new(Code::Char(character)));
                if edit.is_consumed() {
                    injector.apply(&edit);
                } else {
                    injector.passed_through(Key::new(Code::Char(character)), edit.ext());
                }
            }
            // The user switched to another two-code charset. Switching to a
            // one-code charset would make the hook return early and hide a
            // stale length, so VNI -> CP1258 is the case that tests the clear.
            let cp1258 = Config {
                encoding: Encoding::Cp1258,
                ..vni.clone()
            };
            injector.apply_settings(&cp1258);
            let before = events_now().len();
            injector.passed_through(Key::new(Code::Backspace), Ext::DeleteKey);
            claimed = events_now()[before..].to_vec();
        });
        assert!(
            !claimed
                .iter()
                .any(|event| matches!(event, Event::Backspace)),
            "the old charset's lengths must not be applied: {claimed:?} (all {events:?})"
        );
    }

    /// A word-break key forgets the stack (legacy `_syncKey.clear()`), or the
    /// lengths of the previous word are applied to the next one.
    #[test]
    fn a_word_break_clears_the_stack() {
        let settings = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let mut sync = SyncState::new();
        for character in "as".chars() {
            record_pass_through(
                &mut sync,
                Key::new(Code::Char(character)),
                Ext::NormalKey,
                &settings,
                None,
            );
        }
        sync.push(2);
        assert_eq!(sync.entries(), [1, 1, 2]);
        record_pass_through(
            &mut sync,
            Key::new(Code::Return),
            Ext::WordBreak,
            &settings,
            None,
        );
        assert_eq!(sync.entries(), [], "a word break forgets every length");
    }

    /// Selecting another app forgets the stack directly, not only through the
    /// daemon's `new_session` call: a different app is a different field, and if
    /// the daemon ever stops sending `new_session` this still holds.
    #[test]
    fn set_app_forgets_the_stack() {
        let settings = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let (_, posted) = record_with(&settings, |injector| {
            injector.set_app(&AppId::new("com.example.one"));
            // A real replacement: `as` in VNI Windows is one character that
            // occupies two codes, so the stack holds a 2.
            let mut engine = Engine::new(settings.clone());
            engine.feed(Key::new(Code::Char('a')));
            let edit = engine.feed(Key::new(Code::Char('s')));
            assert!(edit.is_consumed(), "{edit:?}");
            assert!(injector.apply(&edit));

            // The user switched: the recorded length describes the old field.
            injector.set_app(&AppId::new("com.example.two"));
            injector.passed_through(Key::new(Code::Backspace), Ext::DeleteKey);
        });
        // The replacement itself posted one Backspace (it replaced `a`), so
        // only what follows it matters: the Backspace in the new app.
        let after_first_replacement: Vec<&Event> = posted
            .iter()
            .skip_while(|event| !matches!(event, Event::Text(_)))
            .skip(1)
            .collect();
        assert!(
            !after_first_replacement
                .iter()
                .any(|event| matches!(event, Event::Backspace)),
            "a Backspace in the new app must not delete a second code using the \
             old app's length: {posted:?}"
        );
    }

    /// The pass-through push itself. The verifier replaced it with a no-op and
    /// the old suite stayed green, because `ddas` has no character below a
    /// pass-through key that costs two codes. `as as` does: the two-code `á` is
    /// below the space and the next `a`, so without the pushes the rewrite pops
    /// the `á` and deletes the user's space.
    #[test]
    fn a_pass_through_key_is_remembered() {
        let settings = Config {
            encoding: Encoding::VniWindows,
            ..only(false, false)
        };
        let mut sync = SyncState::new();
        let config = settings.clone();
        // A rewrite put `á` (two codes) in the field.
        record_pass_through(
            &mut sync,
            Key::new(Code::Char('a')),
            Ext::NormalKey,
            &config,
            None,
        );
        sync.clear();
        sync.push(2);
        // Then the user typed a space and a letter, both pass-throughs.
        record_pass_through(
            &mut sync,
            Key::new(Code::Space),
            Ext::NormalKey,
            &config,
            None,
        );
        record_pass_through(
            &mut sync,
            Key::new(Code::Char('a')),
            Ext::NormalKey,
            &config,
            None,
        );
        assert_eq!(sync.entries(), [2, 1, 1], "each key adds its own length");

        // The rewrite of the `a` must pop one length and delete one code; with
        // an empty push it pops the `á`'s 2 and deletes the space as well.
        assert_eq!(
            record_pass_through(
                &mut sync,
                Key::new(Code::Backspace),
                Ext::DeleteKey,
                &config,
                None
            ),
            0,
            "one Backspace for a one-code character"
        );
        assert_eq!(sync.entries(), [2, 1]);
    }

    /// The ring buffer keeps the newest lengths, not the oldest.
    #[test]
    fn a_full_stack_drops_the_oldest_entry() {
        let mut sync = SyncState::new();
        for _ in 0..MAX_SYNC_KEYS {
            sync.push(2);
        }
        // One more: the oldest goes, the newest stays, and the length is still
        // a real one.
        sync.push(1);
        assert_eq!(sync.len(), MAX_SYNC_KEYS);
        assert_eq!(sync.take(), 1, "the newest entry survives");
        for _ in 1..MAX_SYNC_KEYS {
            assert_eq!(sync.take(), 2);
        }
        assert_eq!(sync.len(), 0);
    }

    /// Chromium and Spotlight, with the corrected field model: the workarounds
    /// post what the field expects and nothing of the user's text is lost.
    #[test]
    fn the_per_app_workarounds_keep_the_words() {
        for app in [
            "com.google.Chrome",
            "com.microsoft.edgemac",
            "com.apple.Spotlight",
        ] {
            for input in ["as as as aa", "ddaast nuwowcs"] {
                let unicode = type_in_app(input, &config(), Some(app));
                for encoding in Encoding::ALL {
                    let settings = Config {
                        fix_recommend_browser: true,
                        fix_chromium_browser: true,
                        encoding,
                        ..config()
                    };
                    let typed = type_in_app(input, &settings, Some(app));
                    // Spotlight's selection replacement and Chromium's
                    // preselection consume the sentinel, so the field holds the
                    // words; compare on the decoded letters only.
                    assert_eq!(
                        decoded(&typed, encoding)
                            .to_lowercase()
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .collect::<String>(),
                        unicode
                            .to_lowercase()
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .collect::<String>(),
                        "{input:?} in {encoding:?} into {app}"
                    );
                }
            }
        }
    }
    /// `#155` item 2: keypad Enter is `Code::Return` to the engine, but the
    /// person pressed a different key. The replay must post 76, not 36, or an
    /// app that tells them apart gets the wrong key.
    #[test]
    fn a_replayed_return_is_the_key_the_person_pressed() {
        let _serial = sink_lock();
        let posted: Arc<Mutex<Vec<(u16, u64)>>> = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&posted);
        set_sink(Some(Box::new(move |event: Posted<'_>| {
            if let Posted::Key(keycode, flags) = event {
                log.lock().unwrap().push((keycode, flags));
            }
            true
        })));

        let mut injector = CgEventInjector::new();
        injector.apply_settings(&only(false, false));
        // Both presses are `Code::Return`; only the physical key differs, as
        // the tap records it from the event.
        crate::physical::set(76);
        assert!(injector.replay(Key::new(Code::Return)));
        crate::physical::set(ffi::KVK_RETURN);
        assert!(injector.replay(Key::new(Code::Return)));
        // Shift is kept, and the key is still the one pressed.
        let shift = gokeys_core::Modifiers {
            shift: true,
            ..gokeys_core::Modifiers::NONE
        };
        crate::physical::set(76);
        assert!(injector.replay(Key::new(Code::Return).with_mods(shift)));
        set_sink(None);

        assert_eq!(
            *posted.lock().unwrap(),
            vec![
                (76, 0),
                (ffi::KVK_RETURN, 0),
                (76, ffi::K_CG_EVENT_FLAG_MASK_SHIFT)
            ],
            "keypad Enter replays as 76, Return as 36, and Shift stays on it"
        );
    }

    /// `#155` item 1: a replayed break takes the caret off the line the stack
    /// describes, so the stack must be forgotten — in every encoding. Otherwise
    /// the next replacement reads a two-code length from the old line and posts
    /// an extra Backspace, deleting a character somewhere else.
    #[test]
    fn a_replayed_break_forgets_the_charset_stack_in_every_encoding() {
        for encoding in Encoding::ALL {
            let settings = Config {
                encoding,
                ..only(false, false)
            };
            let _serial = sink_lock();
            let log: Arc<Mutex<Vec<Event>>> = Arc::new(Mutex::new(Vec::new()));
            let sink_log = Arc::clone(&log);
            set_sink(Some(Box::new(move |posted: Posted<'_>| {
                match typing(posted) {
                    Typing::Backspace => sink_log.lock().unwrap().push(Event::Backspace),
                    Typing::Text(text) => {
                        sink_log.lock().unwrap().push(Event::Text(text.to_owned()));
                    }
                    // Return and a caret move change no text.
                    _ => {}
                }
                true
            })));
            let mut injector = CgEventInjector::new();
            injector.apply_settings(&settings);

            // Three two-code characters are on the line: VNI Windows, Unicode
            // compound and CP1258 put two cells on screen for one character.
            for _ in 0..3 {
                injector.sync.push(2);
            }
            // The engine rewrote the word and replayed Return: the caret left
            // that line.
            assert!(injector.apply(&Edit::Replace {
                back: 3,
                text: "tieengs".to_owned(),
                replay: Replay::YesAndStartNewSession,
                ext: Ext::WordBreak,
            }));
            assert!(injector.replay(Key::new(Code::Return)));
            set_sink(None);
            assert_eq!(
                injector.sync.len(),
                0,
                "{encoding:?}: a replayed break leaves nothing in flight"
            );
            let after_break = log.lock().unwrap().len();

            // A fresh word on the new line, one character replaced. If the old
            // lengths survived, this would take a 2 and post two Backspaces.
            set_sink({
                let sink_log = Arc::clone(&log);
                Some(Box::new(move |posted: Posted<'_>| {
                    match typing(posted) {
                        Typing::Backspace => sink_log.lock().unwrap().push(Event::Backspace),
                        Typing::Text(text) => {
                            sink_log.lock().unwrap().push(Event::Text(text.to_owned()));
                        }
                        _ => {}
                    }
                    true
                }))
            });
            assert!(injector.apply(&replace(1, "a", Ext::NormalKey)));
            set_sink(None);

            let events = log.lock().unwrap().clone();
            let deletes = events[after_break..]
                .iter()
                .filter(|event| **event == Event::Backspace)
                .count();
            assert_eq!(
                deletes,
                1,
                "{encoding:?}: the deletes are measured from the new line, got {:?}",
                &events[after_break..]
            );
        }
    }
}
