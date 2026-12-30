//! The menu-bar item: full parity with the legacy status menu
//! (`docs/05-feature-parity.md` §3) plus the one-click toggles only the Windows
//! tray had.
//!
//! The status item is the app's only permanent surface: an `LSUIElement`
//! process with no status item is invisible, which looks exactly like the
//! failure this project exists to remove (`docs/01-liveness.md` §6 rule 8).
//!
//! Everything here is a thin AppKit shell over [`MenuActions`]: the daemon
//! answers [`MenuState`] once a second, the check marks follow it, and every
//! click becomes a [`MenuCommand`] that goes through the same `Daemon::handle`
//! the settings window uses, so the menu and the window cannot disagree.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::OnceLock;

use gokeys_core::{Encoding, Language, Method};

use crate::ffi;
use crate::icon::{self, Icon};

/// What a menu click asks the daemon to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    /// Switch Vietnamese/English.
    Language(Language),
    /// Switch the input method.
    Method(Method),
    /// Switch the output encoding.
    Encoding(Encoding),
    /// Toggle spelling checking (`Bật kiểm tra chính tả`).
    ToggleSpelling,
    /// Toggle macro expansion (`Bật gõ tắt`).
    ToggleMacros,
    /// Toggle per-app memory (`Chuyển chế độ thông minh`).
    ToggleSmartSwitch,
    /// Show the convert tool window.
    ConvertTool,
    /// Convert the clipboard in place.
    QuickConvert,
    /// Bring the settings window forward.
    Settings,
    /// Bring the macro page forward.
    Macros,
    /// Show the about page.
    About,
    /// Toggle the dock icon.
    ToggleDockIcon,
    /// Toggle the grey (template) menu bar icon.
    ToggleGrayIcon,
    /// Toggle starting at login.
    ToggleLaunchAtLogin,
    /// Force the transport to verify its tap and re-arm it now
    /// (`docs/01-liveness.md` §6 rule 8).
    ReArm,
    /// Stop capture and quit.
    Quit,
}

/// What the icon says about capture, beyond the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Capture {
    /// Keys are being processed.
    #[default]
    Working,
    /// Capture stopped on purpose and nothing is broken: the session is not in
    /// front, another engine holds the keyboard, Secure Input is on, or the
    /// person turned capture off. The icon is drawn at 45%.
    Paused,
    /// The transport cannot type and a person must act: a permission is
    /// missing, partial or stale, or the tap is dead. The icon keeps its full
    /// strength and gains a `!` badge.
    CannotType,
}

/// The state the check marks and the labels are drawn from.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MenuState {
    /// Active language.
    pub language: Language,
    /// Active input method.
    pub method: Method,
    /// Active encoding.
    pub encoding: Encoding,
    /// `Bật kiểm tra chính tả`.
    pub spell_checking: bool,
    /// `Bật gõ tắt`.
    pub use_macro: bool,
    /// `Chuyển chế độ thông minh`.
    pub use_smart_switch_key: bool,
    /// `vShowIconOnDock`.
    pub show_icon_on_dock: bool,
    /// `GrayIcon`.
    pub gray_icon: bool,
    /// `launch_at_login`.
    pub launch_at_login: bool,
    /// The quick convert chord, already formatted (`⌥⌘C`), or `None` when unset.
    pub convert_chord: Option<String>,
}

/// What the menu needs from the daemon, without the menu knowing its type.
pub trait MenuActions: Send + Sync + 'static {
    /// Apply one menu command.
    fn apply(&self, command: MenuCommand);
    /// Stop capture before the process exits.
    fn quit(&self);
    /// Status-item text: `vn`, `en`, or `!` when capture is not healthy.
    ///
    /// Empty when the status item shows an image instead.
    fn title(&self) -> String;
    /// One line for the menu: tap health and what it has seen.
    fn health_line(&self) -> String;
    /// The secure-input line, when another app holds the keyboard.
    ///
    /// `None` when nothing holds Secure Input; otherwise plain Vietnamese naming
    /// the holder, because "typing does nothing" has a cause the user can see.
    fn secure_input_line(&self) -> Option<String>;
    /// Everything the check marks follow.
    fn state(&self) -> MenuState;
    /// What the icon says about capture beyond the language.
    ///
    /// The default is [`Capture::Working`]: a daemon that does not answer keeps
    /// the plain language icon rather than claiming a state it cannot know.
    fn capture(&self) -> Capture {
        Capture::Working
    }
    /// Ask the settings app for its menu-bar panel under the icon.
    ///
    /// `anchor` is the status button's frame in Cocoa screen points,
    /// `[x, y, width, height]` with the origin at its bottom left. `true` means
    /// the app confirmed the panel (or closed an open one); `false` opens the
    /// native menu instead, so the click is never silent.
    ///
    /// The daemon implements this: only it can start the settings binary and
    /// wait for its answer (`gokeys_daemon::settings_window::show_panel`). A
    /// daemon that does not is still safe — the menu opens.
    fn show_panel(&self, _anchor: [f64; 4]) -> bool {
        false
    }
    /// Problems that stop nothing but must be visible (a damaged settings file).
    fn problems(&self) -> Vec<String> {
        Vec::new()
    }
    /// Plain-text diagnostics for **Sao chép chẩn đoán** (rule 8).
    ///
    /// Counters, health words, timings and error lines only: never the text the
    /// person typed, the clipboard, a macro's contents or anything read from
    /// the field. The menu copies it verbatim to the pasteboard.
    fn diagnostics(&self) -> String {
        String::new()
    }
}

static ACTIONS: OnceLock<Box<dyn MenuActions>> = OnceLock::new();
static STATUS_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static APP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The status item's menu, detached from the item: a button that owns a menu
/// opens it on every click and never reports one, so the click handler pops
/// this itself.
static MENU: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The application delegate AppKit holds weakly; this reference keeps it alive
/// for the life of the process.
static APP_DELEGATE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The activation policy currently applied, so a tick does not re-set it.
static DOCK_POLICY: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(ACTIVATION_POLICY_ACCESSORY);

/// The menu items whose state is drawn each tick, indexed by tag.
const ITEM_SLOTS: usize = 32;
static ITEMS: [AtomicPtr<c_void>; ITEM_SLOTS] = {
    #[allow(clippy::declare_interior_mutable_const)]
    const EMPTY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    [EMPTY; ITEM_SLOTS]
};

/// `NSApplicationActivationPolicyAccessory`: no Dock icon, menu bar only.
const ACTIVATION_POLICY_ACCESSORY: isize = 1;
/// `NSApplicationActivationPolicyRegular`: a Dock icon beside the menu bar one.
const ACTIVATION_POLICY_REGULAR: isize = 0;
/// `NSVariableStatusItemLength`.
const VARIABLE_STATUS_ITEM_LENGTH: f64 = -1.0;
/// `NSControlStateValueOn`.
const STATE_ON: isize = 1;
/// `NSControlStateValueOff`.
const STATE_OFF: isize = 0;

/// Create the status item on this (main) thread.
///
/// Returns `false` when AppKit cannot create a status item (no window server:
/// CI, ssh without a session). The caller then falls back to the plain loop, so
/// capture still works even though nothing is visible.
///
/// Must be called before [`run_loop`] and on the main thread.
pub fn install(actions: Box<dyn MenuActions>) -> bool {
    if ACTIONS.set(actions).is_err() {
        // A second call would fight the first for the same menu; refuse it.
        return false;
    }

    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let app = send0(
            ffi::lookup_class(c"NSApplication".as_ptr()),
            ffi::lookup_selector(c"sharedApplication".as_ptr()),
        );
        if app.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        APP.store(app, Ordering::Relaxed);
        // Finder and Spotlight open the running instance rather than start a
        // second copy under the same bundle id, and expect its window back
        // (OpenKey's `applicationShouldHandleReopen:`). The waiting
        // `run --launchd` successor never gets here: it registers no
        // application and has no menu, so it has nothing to answer with.
        if !install_delegate(app) {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        let _ = send1_isize(
            app,
            ffi::lookup_selector(c"setActivationPolicy:".as_ptr()),
            ACTIVATION_POLICY_ACCESSORY,
        );

        let status_bar = send0(
            ffi::lookup_class(c"NSStatusBar".as_ptr()),
            ffi::lookup_selector(c"systemStatusBar".as_ptr()),
        );
        if status_bar.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        let item = send1_f64(
            status_bar,
            ffi::lookup_selector(c"statusItemWithLength:".as_ptr()),
            VARIABLE_STATUS_ITEM_LENGTH,
        );
        if item.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        retain(item);
        STATUS_ITEM.store(item, Ordering::Relaxed);

        let target = make_target();
        if target.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        retain(target);

        let menu = new_menu();
        if menu.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        send1_bool(
            menu,
            ffi::lookup_selector(c"setAutoenablesItems:".as_ptr()),
            false,
        );

        // Bật Tiếng Việt / English.
        add_item(&menu, &target, "Tiếng Việt", TAG_LANGUAGE_VI);
        add_item(&menu, &target, "English", TAG_LANGUAGE_EN);
        add_separator(&menu, &target);

        // Kiểu gõ: all four input methods in a submenu.
        let method_menu = submenu(&menu, &target, "Kiểu gõ");
        add_item(&method_menu, &target, "Telex", TAG_METHOD_TELEX);
        add_item(&method_menu, &target, "VNI", TAG_METHOD_VNI);
        add_item(&method_menu, &target, "Simple Telex 1", TAG_METHOD_SIMPLE_1);
        add_item(&method_menu, &target, "Simple Telex 2", TAG_METHOD_SIMPLE_2);

        // Bảng mã: the three every build can type, then Bảng mã khác.
        add_item(&menu, &target, "Unicode", TAG_ENCODING_UNICODE);
        add_item(&menu, &target, "TCVN3 (ABC)", TAG_ENCODING_TCVN3);
        add_item(&menu, &target, "VNI Windows", TAG_ENCODING_VNI);
        let other_menu = submenu(&menu, &target, "Bảng mã khác");
        add_item(
            &other_menu,
            &target,
            "Unicode tổ hợp",
            TAG_ENCODING_COMPOUND,
        );
        add_item(
            &other_menu,
            &target,
            "Vietnamese Locale CP 1258",
            TAG_ENCODING_CP1258,
        );
        add_separator(&menu, &target);

        // The one-click toggles the Windows tray had, which macOS only reached
        // through the panel.
        add_item(&menu, &target, "Bật kiểm tra chính tả", TAG_SPELLING);
        add_item(&menu, &target, "Bật gõ tắt", TAG_MACROS);
        add_item(&menu, &target, "Chuyển chế độ thông minh", TAG_SMART_SWITCH);
        add_separator(&menu, &target);

        // Công cụ chuyển mã… and Chuyển mã nhanh - [chord].
        add_item(&menu, &target, "Công cụ chuyển mã…", TAG_CONVERT_TOOL);
        add_item(&menu, &target, "Chuyển mã nhanh", TAG_QUICK_CONVERT);
        add_separator(&menu, &target);

        add_item(&menu, &target, "Bảng điều khiển…", TAG_SETTINGS);
        add_item(&menu, &target, "Gõ tắt…", TAG_MACRO_PAGE);
        add_separator(&menu, &target);

        // Icon and login behaviour, live.
        add_item(&menu, &target, "Hiện biểu tượng trên Dock", TAG_DOCK_ICON);
        add_item(&menu, &target, "Biểu tượng xám", TAG_GRAY_ICON);
        add_item(&menu, &target, "Khởi động cùng máy", TAG_LAUNCH_AT_LOGIN);
        add_separator(&menu, &target);

        // Information, not actions: disabled items.
        let health = new_menu_item(&current_health_line(), TAG_HEALTH);
        set_enabled(health, false);
        push_item(&menu, health);
        let secure = new_menu_item("", TAG_SECURE_INPUT);
        set_enabled(secure, false);
        set_hidden(secure, true);
        push_item(&menu, secure);
        let problem = new_menu_item("", TAG_PROBLEM);
        set_enabled(problem, false);
        set_hidden(problem, true);
        push_item(&menu, problem);
        add_separator(&menu, &target);

        // Rule 8: the two actions that turn a mystery into a report. Both run
        // on the main thread; neither can lie about the tap, because the tap
        // thread verifies it before anything is published.
        add_item(&menu, &target, "Khởi động lại bộ bắt phím", TAG_REARM);
        add_item(&menu, &target, "Sao chép chẩn đoán", TAG_DIAGNOSTICS);
        add_separator(&menu, &target);

        add_item(&menu, &target, "Giới thiệu", TAG_ABOUT);
        add_item(&menu, &target, "Thoát goKeys", TAG_QUIT);

        // Kept, not attached: a status button that owns a menu opens it for
        // every click and never reports which one. The click handler below
        // pops it for a right click, and as the panel's fallback.
        retain(menu);
        MENU.store(menu, Ordering::Relaxed);
        wire_button(item, target);
        refresh();

        // A one-second timer keeps the title, the check marks and the health
        // line honest.
        let timer = ffi::CFRunLoopTimerCreate(
            std::ptr::null_mut(),
            ffi::CFAbsoluteTimeGetCurrent() + 1.0,
            1.0,
            0,
            0,
            Some(tick),
            std::ptr::null_mut(),
        );
        if !timer.is_null() {
            ffi::CFRunLoopAddTimer(
                ffi::CFRunLoopGetCurrent(),
                timer,
                ffi::kCFRunLoopCommonModes,
            );
        }

        ffi::objc_autoreleasePoolPop(pool);
    }
    true
}

/// Run the application loop on this (main) thread; returns when the menu's Quit
/// terminates it.
pub fn run_loop() {
    let app = APP.load(Ordering::Relaxed);
    if app.is_null() {
        return;
    }
    unsafe { send0_void(app, ffi::lookup_selector(c"run".as_ptr())) };
}

const TAG_LANGUAGE_VI: isize = 1;
const TAG_LANGUAGE_EN: isize = 2;
const TAG_METHOD_TELEX: isize = 3;
const TAG_METHOD_VNI: isize = 4;
const TAG_METHOD_SIMPLE_1: isize = 5;
const TAG_METHOD_SIMPLE_2: isize = 6;
const TAG_ENCODING_UNICODE: isize = 7;
const TAG_ENCODING_TCVN3: isize = 8;
const TAG_ENCODING_VNI: isize = 9;
const TAG_ENCODING_COMPOUND: isize = 10;
const TAG_ENCODING_CP1258: isize = 11;
const TAG_SPELLING: isize = 12;
const TAG_MACROS: isize = 13;
const TAG_SMART_SWITCH: isize = 14;
const TAG_CONVERT_TOOL: isize = 15;
const TAG_QUICK_CONVERT: isize = 16;
const TAG_SETTINGS: isize = 17;
const TAG_MACRO_PAGE: isize = 18;
const TAG_DOCK_ICON: isize = 19;
const TAG_GRAY_ICON: isize = 20;
const TAG_LAUNCH_AT_LOGIN: isize = 21;
const TAG_ABOUT: isize = 22;
const TAG_REARM: isize = 23;
const TAG_DIAGNOSTICS: isize = 24;
const TAG_QUIT: isize = 99;
const TAG_HEALTH: isize = 28;
const TAG_SECURE_INPUT: isize = 29;
const TAG_PROBLEM: isize = 31;
/// The status button itself, as opposed to a menu item.
const TAG_STATUS: isize = 40;

/// What one click on the icon asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    /// Ask the settings app for its panel under the icon.
    Panel,
    /// Pop the native menu (the only item the icon has that can Quit).
    Menu,
    /// Not a click this item acts on.
    Ignore,
}

/// `NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp`: the two release events
/// the button reports. Control-click is a left release with the flag set.
const BUTTON_CLICK_MASK: usize = (1 << 2) | (1 << 4);
/// `NSEventModifierFlagControl`.
const FLAG_CONTROL: u64 = 1 << 18;

/// Classify a release event by type and the Control flag.
///
/// `event_type` is `-[NSEvent type]`: 1 left down, 2 left up, 3 right down,
/// 4 right up. A left click asks for the panel; a right click, or a left click
/// with Control held, opens the menu (SPEC §3).
fn classify(event_type: isize, control: bool) -> Click {
    match event_type {
        2 if control => Click::Menu,
        2 => Click::Panel,
        3 | 4 => Click::Menu,
        _ => Click::Ignore,
    }
}

/// The one panel request in flight: clicks while it is set are ignored.
static PANEL_PENDING: AtomicBool = AtomicBool::new(false);

/// The request slot.
///
/// Dropping it is the whole cleanup: an answered panel frees the icon at once;
/// an unanswered one — including a timeout and a panic inside the daemon —
/// hands the menu to `failed` exactly once and leaves the slot to the main
/// queue, which frees it when the menu is up. A request can therefore never
/// leave the icon dead.
struct PanelSlot<F: FnOnce() + Send + 'static> {
    pending: &'static AtomicBool,
    answered: bool,
    failed: Option<F>,
}

impl<F: FnOnce() + Send + 'static> PanelSlot<F> {
    /// Take the slot, or `None` when a request is already in flight.
    fn begin(pending: &'static AtomicBool, failed: F) -> Option<Self> {
        if pending.swap(true, Ordering::SeqCst) {
            return None;
        }
        Some(Self {
            pending,
            answered: false,
            failed: Some(failed),
        })
    }

    /// The panel answered (shown, or closed by this click): free the slot.
    fn answered(mut self) {
        self.answered = true;
    }
}

impl<F: FnOnce() + Send + 'static> Drop for PanelSlot<F> {
    fn drop(&mut self) {
        if self.answered {
            self.pending.store(false, Ordering::SeqCst);
        } else if let Some(failed) = self.failed.take() {
            failed();
        }
    }
}

/// What one click does, given whether a panel request is already in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterClick {
    /// Nothing: an event this item does not act on, or a click during a wait.
    Ignore,
    /// Pop the native menu now.
    Menu,
    /// Ask the daemon for the panel, off the main thread.
    AskPanel,
}

fn plan(click: Click, panel_pending: bool) -> AfterClick {
    if panel_pending {
        return AfterClick::Ignore;
    }
    match click {
        Click::Menu => AfterClick::Menu,
        Click::Panel => AfterClick::AskPanel,
        Click::Ignore => AfterClick::Ignore,
    }
}

unsafe fn current_title() -> String {
    ACTIONS
        .get()
        .map_or_else(|| "!".to_owned(), |actions| actions.title())
}

/// The status button's text.
///
/// The image states the language and the capture state, so beside it the title
/// is empty. Without an image the title is all there is, so it is shown in
/// full (`vn`, `vn!` when capture is not healthy).
fn status_text(title: &str, has_image: bool) -> &str {
    if has_image {
        ""
    } else {
        title
    }
}

unsafe fn current_health_line() -> String {
    ACTIONS.get().map_or_else(
        || "daemon starting".to_owned(),
        |actions| actions.health_line(),
    )
}

extern "C" fn tick(_timer: ffi::CFRunLoopTimerRef, _info: *mut c_void) {
    // The layout and the input-source language, read here because this is the
    // main thread: Text Input Sources is not thread safe, and the tap thread
    // must never call it (`docs/01-liveness.md` §6 rule 6). The notification is
    // the primary path; this closes the window if it is ever missed.
    crate::events::refresh_input_if_changed();
    refresh();
}

/// Redraw the item now, from any thread.
///
/// The one-second `tick` is the fallback; this is the path a mode change takes,
/// so the icon states the mode the person is in as soon as the tap decides it.
/// The work goes to the main queue because the status item is AppKit.
pub fn refresh_soon() {
    unsafe {
        ffi::dispatch_async_f(
            std::ptr::addr_of!(ffi::DISPATCH_MAIN_QUEUE)
                .cast_mut()
                .cast(),
            std::ptr::null_mut(),
            Some(refresh_on_main),
        );
    }
}

/// The main-queue side of [`refresh_soon`].
extern "C" fn refresh_on_main(_context: *mut c_void) {
    refresh();
}

/// Play the mode-change sound, on the main queue.
///
/// `NSSound` is AppKit and the caller is the tap thread, which must not touch
/// AppKit or wait for a player (`docs/01-liveness.md` §6 rule 6): the mode is
/// carried over and the player started on the main queue. Tink for Vietnamese
/// and Pop for English are the two short system sounds; the alert beep is for a
/// failure, never for a switch.
pub fn play_switch_sound(language: Language) {
    let context = Box::into_raw(Box::new(language)).cast::<c_void>();
    unsafe {
        ffi::dispatch_async_f(
            std::ptr::addr_of!(ffi::DISPATCH_MAIN_QUEUE)
                .cast_mut()
                .cast(),
            context,
            Some(switch_sound_on_main),
        );
    }
}

/// The main-queue side of [`play_switch_sound`]: it owns the mode.
extern "C" fn switch_sound_on_main(context: *mut c_void) {
    let language = unsafe { *Box::from_raw(context.cast::<Language>()) };
    let name = switch_sound_name(language);
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let sound = send1_id_id(
            ffi::lookup_class(c"NSSound".as_ptr()),
            ffi::lookup_selector(c"soundNamed:".as_ptr()),
            nsstring(name),
        );
        if !sound.is_null() {
            // `-[NSSound play]` starts the player and returns at once.
            let _ = send0_bool(sound, ffi::lookup_selector(c"play".as_ptr()));
        }
        ffi::objc_autoreleasePoolPop(pool);
    }
}

/// The short system sound that says which mode the person is in.
///
/// Tink for Vietnamese and Pop for English: two named sounds every macOS ships,
/// short enough to sit under a keystroke. The alert beep (`NSBeep`) is for a
/// failure and is never a switch.
pub fn switch_sound_name(language: Language) -> &'static str {
    match language {
        Language::Vietnamese => "Tink",
        Language::English => "Pop",
    }
}

/// Redraw the title, the icons, the check marks and the three information lines.
fn refresh() {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let item = STATUS_ITEM.load(Ordering::Relaxed);
        let state = ACTIONS.get().map(|actions| actions.state());
        if !item.is_null() {
            let button = send0(item, ffi::lookup_selector(c"button".as_ptr()));
            if let Some(state) = &state {
                apply_icon(button, state);
            }
            // The image carries the language and the capture state; the title
            // is only the fallback when no image could be drawn.
            let title = current_title();
            set_title(button, status_text(&title, !icon_missing(button)));
        }
        if let Some(state) = &state {
            check(state);
        }
        set_title(
            ITEMS[TAG_HEALTH as usize].load(Ordering::Relaxed),
            &current_health_line(),
        );
        let secure = ACTIONS
            .get()
            .and_then(|actions| actions.secure_input_line());
        let secure_item = ITEMS[TAG_SECURE_INPUT as usize].load(Ordering::Relaxed);
        match secure {
            Some(line) => {
                set_title(secure_item, &line);
                set_hidden(secure_item, false);
            }
            None => set_hidden(secure_item, true),
        }
        let problem = ACTIONS
            .get()
            .and_then(|actions| actions.problems().first().cloned());
        let problem_item = ITEMS[TAG_PROBLEM as usize].load(Ordering::Relaxed);
        match problem {
            Some(line) => {
                set_title(problem_item, &format!("⚠ {line}"));
                set_hidden(problem_item, false);
            }
            None => set_hidden(problem_item, true),
        }
        ffi::objc_autoreleasePoolPop(pool);
    }
}

/// Tick the items the state says are on.
unsafe fn check(state: &MenuState) {
    let set = |tag: isize, on: bool| {
        let item = ITEMS[tag as usize].load(Ordering::Relaxed);
        if !item.is_null() {
            send1_isize(
                item,
                ffi::lookup_selector(c"setState:".as_ptr()),
                if on { STATE_ON } else { STATE_OFF },
            );
        }
    };
    set(TAG_LANGUAGE_VI, state.language == Language::Vietnamese);
    set(TAG_LANGUAGE_EN, state.language == Language::English);
    set(TAG_METHOD_TELEX, state.method == Method::Telex);
    set(TAG_METHOD_VNI, state.method == Method::Vni);
    set(TAG_METHOD_SIMPLE_1, state.method == Method::SimpleTelex1);
    set(TAG_METHOD_SIMPLE_2, state.method == Method::SimpleTelex2);
    set(TAG_ENCODING_UNICODE, state.encoding == Encoding::Unicode);
    set(TAG_ENCODING_TCVN3, state.encoding == Encoding::Tcvn3);
    set(TAG_ENCODING_VNI, state.encoding == Encoding::VniWindows);
    set(
        TAG_ENCODING_COMPOUND,
        state.encoding == Encoding::UnicodeCompound,
    );
    set(TAG_ENCODING_CP1258, state.encoding == Encoding::Cp1258);
    set(TAG_SPELLING, state.spell_checking);
    set(TAG_MACROS, state.use_macro);
    set(TAG_SMART_SWITCH, state.use_smart_switch_key);
    set(TAG_DOCK_ICON, state.show_icon_on_dock);
    set(TAG_GRAY_ICON, state.gray_icon);
    set(TAG_LAUNCH_AT_LOGIN, state.launch_at_login);

    // The quick convert item names its chord, which is how a user finds out
    // what to press (`Chuyển mã nhanh - [⌥…]` in the legacy menu).
    let quick = ITEMS[TAG_QUICK_CONVERT as usize].load(Ordering::Relaxed);
    if !quick.is_null() {
        let title = match &state.convert_chord {
            Some(chord) => format!("Chuyển mã nhanh - [{chord}]"),
            None => "Chuyển mã nhanh".to_owned(),
        };
        set_title(quick, &title);
    }
}

/// The `--page` argument a menu window command opens the settings window on.
pub fn page_for(command: &MenuCommand) -> Option<&'static str> {
    match command {
        MenuCommand::Macros => Some("go-tat"),
        MenuCommand::About => Some("gioi-thieu"),
        MenuCommand::ConvertTool => Some("chuyen-ma"),
        MenuCommand::Settings => Some(""),
        _ => None,
    }
}

extern "C" fn menu_action(_self: *mut c_void, _cmd: *mut c_void, sender: *mut c_void) {
    if sender.is_null() {
        return;
    }
    let tag = unsafe { send0_isize(sender, ffi::lookup_selector(c"tag".as_ptr())) };
    if tag == TAG_STATUS {
        unsafe { status_clicked() };
        return;
    }
    let Some(actions) = ACTIONS.get() else {
        return;
    };
    if tag == TAG_DIAGNOSTICS {
        // Entirely local: the daemon hands over a text block built from
        // counters and error lines, and the menu puts it on the pasteboard.
        let text = actions.diagnostics();
        unsafe { copy_to_pasteboard(&text) };
        return;
    }
    if tag == TAG_SETTINGS {
        // One path for the menu item and the Finder reopen below, so a window
        // that is already open is raised once and not opened twice.
        open_settings();
        return;
    }
    let command = match tag {
        TAG_LANGUAGE_VI => MenuCommand::Language(Language::Vietnamese),
        TAG_LANGUAGE_EN => MenuCommand::Language(Language::English),
        TAG_METHOD_TELEX => MenuCommand::Method(Method::Telex),
        TAG_METHOD_VNI => MenuCommand::Method(Method::Vni),
        TAG_METHOD_SIMPLE_1 => MenuCommand::Method(Method::SimpleTelex1),
        TAG_METHOD_SIMPLE_2 => MenuCommand::Method(Method::SimpleTelex2),
        TAG_ENCODING_UNICODE => MenuCommand::Encoding(Encoding::Unicode),
        TAG_ENCODING_TCVN3 => MenuCommand::Encoding(Encoding::Tcvn3),
        TAG_ENCODING_VNI => MenuCommand::Encoding(Encoding::VniWindows),
        TAG_ENCODING_COMPOUND => MenuCommand::Encoding(Encoding::UnicodeCompound),
        TAG_ENCODING_CP1258 => MenuCommand::Encoding(Encoding::Cp1258),
        TAG_SPELLING => MenuCommand::ToggleSpelling,
        TAG_MACROS => MenuCommand::ToggleMacros,
        TAG_SMART_SWITCH => MenuCommand::ToggleSmartSwitch,
        TAG_CONVERT_TOOL => MenuCommand::ConvertTool,
        TAG_QUICK_CONVERT => MenuCommand::QuickConvert,
        TAG_MACRO_PAGE => MenuCommand::Macros,
        TAG_DOCK_ICON => MenuCommand::ToggleDockIcon,
        TAG_GRAY_ICON => MenuCommand::ToggleGrayIcon,
        TAG_LAUNCH_AT_LOGIN => MenuCommand::ToggleLaunchAtLogin,
        TAG_REARM => MenuCommand::ReArm,
        TAG_ABOUT => MenuCommand::About,
        TAG_QUIT => {
            actions.quit();
            let app = APP.load(Ordering::Relaxed);
            if !app.is_null() {
                unsafe {
                    send1_id(
                        app,
                        ffi::lookup_selector(c"terminate:".as_ptr()),
                        std::ptr::null_mut(),
                    );
                }
            }
            return;
        }
        _ => return,
    };
    actions.apply(command);
}

/// Point the status button at the one action, for both mouse buttons.
unsafe fn wire_button(item: ffi::ObjcObject, target: ffi::ObjcObject) {
    unsafe {
        let button = send0(item, ffi::lookup_selector(c"button".as_ptr()));
        if button.is_null() {
            return;
        }
        send1_id(button, ffi::lookup_selector(c"setTarget:".as_ptr()), target);
        send_sel(
            button,
            ffi::lookup_selector(c"setAction:".as_ptr()),
            ffi::lookup_selector(c"gokeysAction:".as_ptr()),
        );
        send1_usize(
            button,
            ffi::lookup_selector(c"sendActionOn:".as_ptr()),
            BUTTON_CLICK_MASK,
        );
        send1_isize(
            button,
            ffi::lookup_selector(c"setTag:".as_ptr()),
            TAG_STATUS,
        );
    }
}

/// What one click on the icon does (SPEC §3):
///
/// - left: ask the settings app for the panel under the icon, with the icon's
///   screen rectangle; a right or Control click never asks;
/// - right or Control: pop the native menu;
/// - if the panel has not shown within the daemon's 1.5 s limit, pop the same
///   menu, so the icon never does nothing.
unsafe fn status_clicked() {
    unsafe {
        let event = send0(
            APP.load(Ordering::Relaxed),
            ffi::lookup_selector(c"currentEvent".as_ptr()),
        );
        if event.is_null() {
            return;
        }
        let event_type = send0_isize(event, ffi::lookup_selector(c"type".as_ptr()));
        let flags = send0_u64(event, ffi::lookup_selector(c"modifierFlags".as_ptr()));
        let button = send0(
            STATUS_ITEM.load(Ordering::Relaxed),
            ffi::lookup_selector(c"button".as_ptr()),
        );
        let click = classify(event_type, flags & FLAG_CONTROL != 0);
        match plan(click, PANEL_PENDING.load(Ordering::SeqCst)) {
            AfterClick::Menu => pop_menu(event, button),
            AfterClick::AskPanel => match button_anchor(button) {
                Some(anchor) => {
                    let Some(actions) = ACTIONS.get() else {
                        return;
                    };
                    start_panel(actions.as_ref(), anchor, || dispatch_panel_failed());
                }
                None => pop_menu(event, button),
            },
            AfterClick::Ignore => {}
        }
    }
}

/// Start the daemon's panel request on its own thread.
///
/// The request may spend up to 1.5 s waiting for the settings app, so the run
/// loop (menu bar drawing, app-activation notices) keeps going and the tap
/// thread is never involved. `failed` runs when no panel answered — a timeout
/// or a panic in the daemon — and production hands that to the main queue,
/// which frees the slot and pops the native menu.
fn start_panel<F>(actions: &'static dyn MenuActions, anchor: [f64; 4], failed: F)
where
    F: FnOnce() + Send + 'static,
{
    let Some(slot) = PanelSlot::begin(&PANEL_PENDING, failed) else {
        return;
    };
    std::thread::spawn(move || {
        let slot = slot;
        if actions.show_panel(anchor) {
            slot.answered();
        }
        // Otherwise the drop reports the failure and keeps the slot busy until
        // the main queue has popped the menu.
    });
}

/// Hand a failed request to the main thread, where AppKit may pop the menu.
unsafe fn dispatch_panel_failed() {
    unsafe {
        ffi::dispatch_async_f(
            std::ptr::addr_of!(ffi::DISPATCH_MAIN_QUEUE)
                .cast_mut()
                .cast(),
            std::ptr::null_mut(),
            Some(panel_failed_on_main),
        );
    }
}

/// The main-queue side of a failed request: free the slot, then pop the menu.
extern "C" fn panel_failed_on_main(_context: *mut c_void) {
    PANEL_PENDING.store(false, Ordering::SeqCst);
    unsafe { pop_menu_at_item() };
}

/// Pop the native menu under the status item without a mouse event.
///
/// Used by the fallback, where the click that started the request is already
/// over: `-[NSMenu popUpMenuPositioningItem:atLocation:inView:]` is an
/// **instance** method (`+[NSMenu ...]` does not exist and raises), so it goes
/// to the menu, anchored at the icon's bottom edge. It returns `BOOL`.
unsafe fn pop_menu_at_item() {
    unsafe {
        let menu = MENU.load(Ordering::Relaxed);
        let button = send0(
            STATUS_ITEM.load(Ordering::Relaxed),
            ffi::lookup_selector(c"button".as_ptr()),
        );
        if menu.is_null() || button.is_null() {
            return;
        }
        // The location is in the button's own coordinates, and an `NSButton`
        // is normally flipped (y grows downward): y = 0 is then the icon's top
        // edge, which would put the menu over the icon. Open from its bottom
        // edge instead, as a right click does.
        let bounds = send_rect(button, ffi::lookup_selector(c"bounds".as_ptr()));
        let flipped = send0_bool(button, ffi::lookup_selector(c"isFlipped".as_ptr()));
        let y = if flipped { bounds.size.height } else { 0.0 };
        let send: extern "C" fn(
            ffi::ObjcObject,
            ffi::ObjcSel,
            ffi::ObjcObject,
            ffi::CGPoint,
            ffi::ObjcObject,
        ) -> i8 = std::mem::transmute(ffi::objc_msgSend as *const ());
        let _shown = send(
            menu,
            ffi::lookup_selector(c"popUpMenuPositioningItem:atLocation:inView:".as_ptr()),
            std::ptr::null_mut(),
            ffi::CGPoint { x: 0.0, y },
            button,
        );
    }
}

/// The status button's rectangle in screen points, Cocoa order: the origin is
/// the bottom-left corner of the icon.
unsafe fn button_anchor(button: ffi::ObjcObject) -> Option<[f64; 4]> {
    unsafe {
        let window = send0(button, ffi::lookup_selector(c"window".as_ptr()));
        if window.is_null() {
            return None;
        }
        let frame = send_rect(window, ffi::lookup_selector(c"frame".as_ptr()));
        if frame.size.width <= 0.0 || frame.size.height <= 0.0 {
            return None;
        }
        Some([
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
        ])
    }
}

/// Show the native menu at the button, for a right click or as the fallback.
unsafe fn pop_menu(event: ffi::ObjcObject, view: ffi::ObjcObject) {
    unsafe {
        let menu = MENU.load(Ordering::Relaxed);
        if menu.is_null() || event.is_null() || view.is_null() {
            return;
        }
        let class = ffi::lookup_class(c"NSMenu".as_ptr());
        let send: extern "C" fn(
            ffi::ObjcObject,
            ffi::ObjcSel,
            ffi::ObjcObject,
            ffi::ObjcObject,
            ffi::ObjcObject,
        ) = std::mem::transmute(ffi::objc_msgSend as *const ());
        send(
            class,
            ffi::lookup_selector(c"popUpContextMenu:withEvent:forView:".as_ptr()),
            menu,
            event,
            view,
        );
    }
}

/// Copy `text` to the general pasteboard as plain UTF-8 text.
///
/// Used by **Sao chép chẩn đoán**. Nothing is read back: the menu never inspects
/// what was on the pasteboard before, and never puts typed text there.
unsafe fn copy_to_pasteboard(text: &str) {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let pasteboard = send0(
            ffi::lookup_class(c"NSPasteboard".as_ptr()),
            ffi::lookup_selector(c"generalPasteboard".as_ptr()),
        );
        if pasteboard.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return;
        }
        send0_void(pasteboard, ffi::lookup_selector(c"clearContents".as_ptr()));
        let string_class = ffi::lookup_class(c"NSString".as_ptr());
        let Ok(c_text) = std::ffi::CString::new(text) else {
            ffi::objc_autoreleasePoolPop(pool);
            return;
        };
        let string = ffi::msg_send_id_cstr(
            string_class,
            ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
            c_text.as_ptr(),
        );
        if string.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return;
        }
        let Ok(c_type) = std::ffi::CString::new("public.utf8-plain-text") else {
            ffi::objc_autoreleasePoolPop(pool);
            return;
        };
        let kind = ffi::msg_send_id_cstr(
            string_class,
            ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
            c_type.as_ptr(),
        );
        if kind.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return;
        }
        ffi::msg_send_id_id_bool(
            pasteboard,
            ffi::lookup_selector(c"setString:forType:".as_ptr()),
            string,
            kind,
        );
        ffi::objc_autoreleasePoolPop(pool);
    }
}

/// Draw the status button's image from the language and the two icon settings.
/// Draw the status button's image from the language and the two icon settings.
unsafe fn apply_icon(button: ffi::ObjcObject, state: &MenuState) {
    if button.is_null() {
        return;
    }
    // The dock icon is the activation policy, exactly as the legacy
    // `showIconOnDock:` did (`AppDelegate.m:328-330`). Set only when it changed:
    // the tick runs once a second and a policy set on every tick would churn
    // AppKit for nothing.
    let wanted = if state.show_icon_on_dock {
        ACTIVATION_POLICY_REGULAR
    } else {
        ACTIVATION_POLICY_ACCESSORY
    };
    if DOCK_POLICY.swap(wanted, Ordering::Relaxed) != wanted {
        let app = APP.load(Ordering::Relaxed);
        if !app.is_null() {
            send1_isize(
                app,
                ffi::lookup_selector(c"setActivationPolicy:".as_ptr()),
                wanted,
            );
        }
    }

    // The language, `Biểu tượng xám` (a template image) and the menu bar's
    // appearance. Health is not part of the picture: the old `vn!` signal is
    // the title beside the image ([`status_text`]).
    let capture = ACTIONS
        .get()
        .map_or(Capture::Working, |actions| actions.capture());
    let icon = Icon {
        language: state.language,
        template: state.gray_icon,
        dark: is_dark(button),
        capture,
    };
    let image = icon::image(icon);
    if image.is_null() {
        return;
    }
    send1_id(button, ffi::lookup_selector(c"setImage:".as_ptr()), image);
    // Both the image and the button name the language: VoiceOver reads the
    // status item, and the image alone is not focusable.
    let label = nsstring(icon.label());
    send1_id(
        button,
        ffi::lookup_selector(c"setAccessibilityLabel:".as_ptr()),
        label,
    );
    send1_id(button, ffi::lookup_selector(c"setToolTip:".as_ptr()), label);
}

/// True when the button's effective appearance is a dark one.
///
/// Only the non-template colours depend on it (`#a9c0ff` on a dark menu bar);
/// a template image is macOS's own colour and needs no query.
unsafe fn is_dark(button: ffi::ObjcObject) -> bool {
    unsafe {
        let appearance = send0(
            button,
            ffi::lookup_selector(c"effectiveAppearance".as_ptr()),
        );
        appearance_is_dark(appearance)
    }
}

/// True when `appearance`'s name says dark.
///
/// `-[NSAppearance name]` returns an `NSString`, so it is read as one
/// (`NSAppearanceNameDarkAqua`, `…VibrantDark`, …); reading the object as a C
/// string yields a pointer into the object's headers and never says "Dark".
unsafe fn appearance_is_dark(appearance: ffi::ObjcObject) -> bool {
    if appearance.is_null() {
        return false;
    }
    let name = send0(appearance, ffi::lookup_selector(c"name".as_ptr()));
    crate::permission::ns_string_to_string(name).is_some_and(|name| name.contains("Dark"))
}

/// True when the button has no image, so the text must carry the state.
unsafe fn icon_missing(button: ffi::ObjcObject) -> bool {
    if button.is_null() {
        return true;
    }
    send0(button, ffi::lookup_selector(c"image".as_ptr())).is_null()
}

/// A submenu parent added to `menu`, returning the empty submenu to fill.
///
/// The parent item hits nothing (tag `0`); its children carry the tags.
unsafe fn submenu(
    menu: &ffi::ObjcObject,
    target: &ffi::ObjcObject,
    title: &str,
) -> ffi::ObjcObject {
    let item = add_heading(menu, target, title);
    if item.is_null() {
        return std::ptr::null_mut();
    }
    let sub = new_menu();
    if !sub.is_null() {
        send1_bool(
            sub,
            ffi::lookup_selector(c"setAutoenablesItems:".as_ptr()),
            false,
        );
        retain(sub);
        send1_id(item, ffi::lookup_selector(c"setSubmenu:".as_ptr()), sub);
    }
    sub
}

/// Build the Objective-C target object whose only method dispatches by tag.
/// The selector Finder sends when the app is opened while it already runs.
const REOPEN_SELECTOR: &CStr = c"applicationShouldHandleReopen:hasVisibleWindows:";

/// `-[NSApplicationDelegate applicationShouldHandleReopen:hasVisibleWindows:]`.
///
/// Opening `goKeys.app` while the daemon runs sends this to the running copy
/// instead of starting another one. The person expects the window, so the menu
/// item's own Settings action runs; `NO` tells AppKit the reopen is handled.
extern "C" fn should_handle_reopen(
    _self: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
    _has_visible_windows: bool,
) -> bool {
    open_settings();
    false
}

/// The one Settings path: the menu item and the reopen delegate both use it.
fn open_settings() {
    if let Some(actions) = ACTIONS.get() {
        actions.apply(MenuCommand::Settings);
    }
}

/// Attach the reopen delegate to the application.
///
/// AppKit holds its delegate weakly, so the object is also kept in
/// [`APP_DELEGATE`]. Installing a delegate opens nothing: only a reopen from
/// LaunchServices calls the method. A launchd start at login runs the daemon
/// binary directly (`login_item`), so LaunchServices never sends one.
unsafe fn install_delegate(app: ffi::ObjcObject) -> bool {
    if app.is_null() {
        return false;
    }
    let delegate = make_delegate();
    if delegate.is_null() {
        return false;
    }
    retain(delegate);
    APP_DELEGATE.store(delegate, Ordering::Relaxed);
    send1_id(
        app,
        ffi::lookup_selector(c"setDelegate:".as_ptr()),
        delegate,
    );
    true
}

unsafe fn make_delegate() -> ffi::ObjcObject {
    make_object(
        c"goKeysAppDelegate",
        ffi::lookup_selector(REOPEN_SELECTOR.as_ptr()),
        should_handle_reopen as *const () as *const c_void,
        c"c@:@c",
    )
}

/// Build, register and instantiate an `NSObject` subclass that answers one
/// message. An already registered class is reused, so a test can build the
/// same delegate twice; production installs it once.
unsafe fn make_object(
    name: &CStr,
    selector: ffi::ObjcSel,
    method: *const c_void,
    types: &CStr,
) -> ffi::ObjcObject {
    let mut class = ffi::lookup_class(name.as_ptr());
    if class.is_null() {
        let superclass = ffi::lookup_class(c"NSObject".as_ptr());
        if superclass.is_null() {
            return std::ptr::null_mut();
        }
        class = ffi::objc_allocateClassPair(superclass, name.as_ptr(), 0);
        if class.is_null() {
            return std::ptr::null_mut();
        }
        if !ffi::class_addMethod(class, selector, method, types.as_ptr()) {
            return std::ptr::null_mut();
        }
        ffi::objc_registerClassPair(class);
    }
    send0(class, ffi::lookup_selector(c"new".as_ptr()))
}

unsafe fn make_target() -> ffi::ObjcObject {
    make_object(
        c"goKeysMenuTarget",
        ffi::lookup_selector(c"gokeysAction:".as_ptr()),
        menu_action as *const () as *const c_void,
        c"v@:@",
    )
}

unsafe fn new_menu() -> ffi::ObjcObject {
    let allocated = send0(
        ffi::lookup_class(c"NSMenu".as_ptr()),
        ffi::lookup_selector(c"alloc".as_ptr()),
    );
    send0(allocated, ffi::lookup_selector(c"init".as_ptr()))
}

unsafe fn new_menu_item(title: &str, tag: isize) -> ffi::ObjcObject {
    let title = nsstring(title);
    let action = ffi::lookup_selector(c"gokeysAction:".as_ptr());
    let empty = nsstring("");
    let allocated = send0(
        ffi::lookup_class(c"NSMenuItem".as_ptr()),
        ffi::lookup_selector(c"alloc".as_ptr()),
    );
    let item = send3_id(
        allocated,
        ffi::lookup_selector(c"initWithTitle:action:keyEquivalent:".as_ptr()),
        title,
        action,
        empty,
    );
    send1_isize(item, ffi::lookup_selector(c"setTag:".as_ptr()), tag);
    item
}

/// Add one actionable item and remember it by tag.
unsafe fn add_item(
    menu: &ffi::ObjcObject,
    target: &ffi::ObjcObject,
    title: &str,
    tag: isize,
) -> ffi::ObjcObject {
    let item = new_menu_item(title, tag);
    if item.is_null() {
        return item;
    }
    send1_id(item, ffi::lookup_selector(c"setTarget:".as_ptr()), *target);
    send1_bool(item, ffi::lookup_selector(c"setEnabled:".as_ptr()), true);
    send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
    retain(item);
    if (0..ITEM_SLOTS).contains(&(tag as usize)) {
        ITEMS[tag as usize].store(item, Ordering::Relaxed);
    }
    item
}

/// Add an item that hits nothing (the submenu parents).
unsafe fn add_heading(
    menu: &ffi::ObjcObject,
    target: &ffi::ObjcObject,
    title: &str,
) -> ffi::ObjcObject {
    let item = new_menu_item(title, 0);
    if item.is_null() {
        return item;
    }
    send1_id(item, ffi::lookup_selector(c"setTarget:".as_ptr()), *target);
    send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
    retain(item);
    item
}

/// Add an information item (already built) to `menu`.
unsafe fn push_item(menu: &ffi::ObjcObject, item: ffi::ObjcObject) {
    if item.is_null() {
        return;
    }
    retain(item);
    send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
}

unsafe fn add_separator(menu: &ffi::ObjcObject, _target: &ffi::ObjcObject) {
    let item = send0(
        ffi::lookup_class(c"NSMenuItem".as_ptr()),
        ffi::lookup_selector(c"separatorItem".as_ptr()),
    );
    if !item.is_null() {
        retain(item);
        send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
    }
}

/// `-retain`, for objects that must outlive the setup autorelease pool.
unsafe fn retain(object: ffi::ObjcObject) {
    if !object.is_null() {
        send0_void(object, ffi::lookup_selector(c"retain".as_ptr()));
    }
}

unsafe fn set_title(object: ffi::ObjcObject, text: &str) {
    if object.is_null() {
        return;
    }
    let value = nsstring(text);
    if !value.is_null() {
        send1_id(object, ffi::lookup_selector(c"setTitle:".as_ptr()), value);
    }
}

unsafe fn set_enabled(object: ffi::ObjcObject, enabled: bool) {
    if object.is_null() {
        return;
    }
    send1_bool(
        object,
        ffi::lookup_selector(c"setEnabled:".as_ptr()),
        enabled,
    );
}

unsafe fn set_hidden(object: ffi::ObjcObject, hidden: bool) {
    if object.is_null() {
        return;
    }
    send1_bool(object, ffi::lookup_selector(c"setHidden:".as_ptr()), hidden);
}

/// `+[NSString stringWithUTF8String:]`; the object is autoreleased.
unsafe fn nsstring(text: &str) -> ffi::ObjcObject {
    let c_text = CString::new(text).unwrap_or_default();
    send1_cstr(
        ffi::lookup_class(c"NSString".as_ptr()),
        ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
        c_text.as_ptr(),
    )
}

// `objc_msgSend` with the ABI of each message. Casting one variadic-free
// function pointer per signature is the standard hand-rolled route; every
// signature below matches the Objective-C method it calls.

unsafe fn send0(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send0_isize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> isize {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> isize =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send0_void(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector);
}

unsafe fn send1_id(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: ffi::ObjcObject) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send1_isize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: isize) -> bool {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, isize) -> bool =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

/// `-(BOOL)` with no arguments.
unsafe fn send0_bool(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> bool {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> bool =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send1_bool(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: bool) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, bool) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send1_f64(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: f64,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, f64) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send1_cstr(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: *const c_char,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, *const c_char) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

/// `objc_msgSend` for an `(id, SEL, id) -> id` message, e.g.
/// `+[NSSound soundNamed:]`.
unsafe fn send1_id_id(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: ffi::ObjcObject,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send0_u64(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> u64 {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> u64 =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

/// `-(NSRect)` — `objc_msgSend` returns a 32-byte structure through a hidden
/// pointer on arm64, and through `objc_msgSend_stret` on Intel.
unsafe fn send_rect(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> ffi::CGRect {
    #[cfg(target_arch = "x86_64")]
    {
        extern "C" {
            fn objc_msgSend_stret(
                ret: *mut ffi::CGRect,
                receiver: ffi::ObjcObject,
                selector: ffi::ObjcSel,
            );
        }
        let mut rect = ffi::CGRect::default();
        unsafe { objc_msgSend_stret(&mut rect, receiver, selector) };
        rect
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::CGRect =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        send(receiver, selector)
    }
}

unsafe fn send_sel(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: ffi::ObjcSel) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcSel) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send1_usize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: usize) -> usize {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, usize) -> usize =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send3_id(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    first: ffi::ObjcObject,
    second: ffi::ObjcSel,
    third: ffi::ObjcObject,
) -> ffi::ObjcObject {
    let send: extern "C" fn(
        ffi::ObjcObject,
        ffi::ObjcSel,
        ffi::ObjcObject,
        ffi::ObjcSel,
        ffi::ObjcObject,
    ) -> ffi::ObjcObject = unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, first, second, third)
}

/// Compile-time check that the tags stay in one place.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tags_are_unique_and_fit_the_slots() {
        let tags: [isize; 24] = [
            TAG_LANGUAGE_VI,
            TAG_LANGUAGE_EN,
            TAG_METHOD_TELEX,
            TAG_METHOD_VNI,
            TAG_METHOD_SIMPLE_1,
            TAG_METHOD_SIMPLE_2,
            TAG_ENCODING_UNICODE,
            TAG_ENCODING_TCVN3,
            TAG_ENCODING_VNI,
            TAG_ENCODING_COMPOUND,
            TAG_ENCODING_CP1258,
            TAG_SPELLING,
            TAG_MACROS,
            TAG_SMART_SWITCH,
            TAG_CONVERT_TOOL,
            TAG_QUICK_CONVERT,
            TAG_SETTINGS,
            TAG_MACRO_PAGE,
            TAG_DOCK_ICON,
            TAG_GRAY_ICON,
            TAG_LAUNCH_AT_LOGIN,
            TAG_ABOUT,
            TAG_REARM,
            TAG_DIAGNOSTICS,
        ];
        let mut sorted = tags.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), tags.len(), "one tag per item");
        for tag in tags {
            assert!(
                (0..ITEM_SLOTS).contains(&(tag as usize)),
                "tag {tag} has a slot"
            );
        }
        // The information lines sit above the item range and have their own
        // slots, so a refresh cannot overwrite a clickable item.
        assert!(!tags.contains(&TAG_HEALTH));
        assert!((TAG_HEALTH as usize) < ITEM_SLOTS);
        assert!((TAG_SECURE_INPUT as usize) < ITEM_SLOTS);
        // Quit is outside the slots on purpose: nothing is drawn on it.
        assert!(TAG_QUIT as usize >= ITEM_SLOTS);
    }

    #[test]
    fn window_commands_name_their_page() {
        assert_eq!(page_for(&MenuCommand::Macros), Some("go-tat"));
        assert_eq!(page_for(&MenuCommand::About), Some("gioi-thieu"));
        assert_eq!(page_for(&MenuCommand::ConvertTool), Some("chuyen-ma"));
        assert_eq!(page_for(&MenuCommand::Settings), Some(""));
        assert_eq!(page_for(&MenuCommand::ToggleGrayIcon), None);
    }

    #[test]
    fn the_title_is_only_the_fallback_without_an_image() {
        assert_eq!(status_text("vn", true), "");
        assert_eq!(status_text("vn!", true), "");
        assert_eq!(status_text("vn!", false), "vn!");
        assert_eq!(status_text("en", false), "en");
    }

    #[test]
    fn a_click_during_the_wait_is_ignored() {
        for click in [Click::Panel, Click::Menu, Click::Ignore] {
            assert_eq!(plan(click, true), AfterClick::Ignore, "{click:?}");
        }
        assert_eq!(plan(Click::Panel, false), AfterClick::AskPanel);
        assert_eq!(plan(Click::Menu, false), AfterClick::Menu);
        assert_eq!(plan(Click::Ignore, false), AfterClick::Ignore);
    }

    #[test]
    fn left_click_asks_for_the_panel() {
        assert_eq!(classify(2, false), Click::Panel);
        // The button reports releases on purpose: a press alone opens nothing.
        assert_eq!(classify(1, false), Click::Ignore);
    }

    #[test]
    fn right_click_opens_the_menu() {
        assert_eq!(classify(3, false), Click::Menu);
        assert_eq!(classify(4, false), Click::Menu);
    }

    #[test]
    fn control_click_opens_the_menu() {
        assert_eq!(classify(2, true), Click::Menu);
        // Control does not turn a right click into a panel request either.
        assert_eq!(classify(4, true), Click::Menu);
    }

    #[test]
    fn other_events_are_not_clicks() {
        for event_type in [0, 5, 12, 13, 25, 26] {
            assert_eq!(classify(event_type, false), Click::Ignore, "{event_type}");
        }
    }

    #[test]
    fn the_menu_opens_once_when_the_panel_does_not_answer() {
        use std::sync::atomic::AtomicUsize;

        static MENUS: AtomicUsize = AtomicUsize::new(0);
        MENUS.store(0, Ordering::SeqCst);
        let pending: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let slot = PanelSlot::begin(pending, || {
            MENUS.fetch_add(1, Ordering::SeqCst);
        })
        .expect("the click asks");
        // The daemon timed out: the drop reports the failure.
        drop(slot);
        assert_eq!(MENUS.load(Ordering::SeqCst), 1, "the menu opens");
        // The main queue then frees the slot.
        pending.store(false, Ordering::SeqCst);
        assert!(!pending.load(Ordering::SeqCst));
    }

    #[test]
    fn an_answered_panel_frees_the_slot_and_opens_no_menu() {
        use std::sync::atomic::AtomicUsize;

        static MENUS: AtomicUsize = AtomicUsize::new(0);
        MENUS.store(0, Ordering::SeqCst);
        let pending: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let slot = PanelSlot::begin(pending, || {
            MENUS.fetch_add(1, Ordering::SeqCst);
        })
        .expect("the click asks");
        slot.answered();
        assert_eq!(MENUS.load(Ordering::SeqCst), 0, "no menu");
        assert!(!pending.load(Ordering::SeqCst), "the slot is free");
    }

    #[test]
    fn two_quick_clicks_make_one_request() {
        let pending: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let first = PanelSlot::begin(pending, || {}).expect("the first click asks");
        assert!(
            PanelSlot::begin(pending, || {}).is_none(),
            "the second click is ignored"
        );
        first.answered();
        assert!(
            PanelSlot::begin(pending, || {}).is_some(),
            "a later click is served again"
        );
    }

    #[test]
    fn a_panic_counts_as_not_answered_and_never_leaves_the_icon_dead() {
        use std::sync::atomic::AtomicUsize;

        static MENUS: AtomicUsize = AtomicUsize::new(0);
        MENUS.store(0, Ordering::SeqCst);
        let pending: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _slot = PanelSlot::begin(pending, || {
                MENUS.fetch_add(1, Ordering::SeqCst);
            })
            .expect("the click asks");
            panic!("the daemon panicked");
        }));
        assert!(outcome.is_err());
        assert_eq!(
            MENUS.load(Ordering::SeqCst),
            1,
            "a panic counts as not answered"
        );
        pending.store(false, Ordering::SeqCst);
        assert!(!pending.load(Ordering::SeqCst), "the icon is usable again");
    }

    #[test]
    fn a_refused_panel_opens_the_menu_without_waiting_out_the_deadline() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let actions: &'static RefusedPanel = Box::leak(Box::new(RefusedPanel));
        PANEL_PENDING.store(false, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        let started = Instant::now();
        start_panel(actions, [0.0, 0.0, 18.0, 18.0], move || {
            let _ = sender.send(());
        });
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("the refusal is reported");
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "a `no` needs no wait: the menu bar does not stall for the 1.5 s budget"
        );
        PANEL_PENDING.store(false, Ordering::SeqCst);
    }

    #[test]
    fn a_slow_panel_returns_the_caller_at_once() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let actions: &'static SlowPanel = Box::leak(Box::new(SlowPanel));
        PANEL_PENDING.store(false, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        let started = Instant::now();
        start_panel(actions, [0.0, 0.0, 18.0, 18.0], move || {
            let _ = sender.send(());
        });
        assert!(
            started.elapsed() < Duration::from_millis(50),
            "the click returns without waiting for the daemon"
        );
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("the failure is reported");
        // Production's main queue frees the slot after popping the menu.
        PANEL_PENDING.store(false, Ordering::SeqCst);
    }

    // The two tests below touch process-wide AppKit state and the one `ACTIONS`
    // slot, so they take turns.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static APPLIED: std::sync::Mutex<Vec<MenuCommand>> = std::sync::Mutex::new(Vec::new());
    static FAKE_DELEGATE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static SET_DELEGATE_CALLS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);

    struct Recorder;

    /// What the stand-in menu was told by `pop_menu_at_item`.
    static POSITIONED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static POSITIONED_IN_VIEW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static POSITIONED_AT: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(u64::MAX);
    /// The view the stand-in status item hands out.
    static BUTTON: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// The appearance the stand-in button reports.
    static APPEARANCE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// The stand-in button's `isFlipped` and `bounds` height.
    static FLIPPED: AtomicBool = AtomicBool::new(true);
    static VIEW_HEIGHT: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(24.0f64.to_bits());

    /// `-[goKeysFakeView isFlipped]`.
    extern "C" fn fake_is_flipped(_self: *mut c_void, _cmd: *mut c_void) -> bool {
        FLIPPED.load(Ordering::SeqCst)
    }

    /// `-[goKeysFakeView bounds]`.
    extern "C" fn fake_bounds(_self: *mut c_void, _cmd: *mut c_void) -> ffi::CGRect {
        ffi::CGRect {
            origin: ffi::CGPoint { x: 0.0, y: 0.0 },
            size: ffi::CGSize {
                width: 24.0,
                height: f64::from_bits(VIEW_HEIGHT.load(Ordering::SeqCst)),
            },
        }
    }

    /// The stand-in status button: `isFlipped` and `bounds` from the statics.
    unsafe fn fake_view() -> ffi::ObjcObject {
        let view = unsafe {
            make_object(
                c"goKeysFakeView",
                ffi::lookup_selector(c"isFlipped".as_ptr()),
                fake_is_flipped as *const () as *const c_void,
                c"c@:",
            )
        };
        if view.is_null() {
            return view;
        }
        let class = unsafe { send0(view, ffi::lookup_selector(c"class".as_ptr())) };
        unsafe {
            ffi::class_addMethod(
                class,
                ffi::lookup_selector(c"bounds".as_ptr()),
                fake_bounds as *const () as *const c_void,
                c"{CGRect={CGPoint=dd}{CGSize=dd}}@:".as_ptr(),
            );
        }
        view
    }

    /// `-[goKeysFakeAppearanceButton effectiveAppearance]`.
    extern "C" fn fake_effective_appearance(_self: *mut c_void, _cmd: *mut c_void) -> *mut c_void {
        APPEARANCE.load(Ordering::SeqCst)
    }

    /// `-[goKeysFakeMenu popUpMenuPositioningItem:atLocation:inView:]`.
    extern "C" fn fake_positioning(
        _self: *mut c_void,
        _cmd: *mut c_void,
        _item: *mut c_void,
        location: ffi::CGPoint,
        view: *mut c_void,
    ) -> i8 {
        POSITIONED.fetch_add(1, Ordering::SeqCst);
        POSITIONED_IN_VIEW.store(view, Ordering::SeqCst);
        POSITIONED_AT.store(location.y.to_bits(), Ordering::SeqCst);
        1
    }

    /// `-[goKeysFakeStatusItem button]`.
    extern "C" fn fake_button(_self: *mut c_void, _cmd: *mut c_void) -> *mut c_void {
        BUTTON.load(Ordering::SeqCst)
    }

    /// A daemon whose panel request takes 150 ms and never answers.
    struct SlowPanel;

    /// A daemon that answers `no` at once, as the settings app does when it
    /// has no panel window.
    struct RefusedPanel;

    impl MenuActions for SlowPanel {
        fn apply(&self, _command: MenuCommand) {}
        fn quit(&self) {}
        fn title(&self) -> String {
            "vn".to_owned()
        }
        fn health_line(&self) -> String {
            String::new()
        }
        fn secure_input_line(&self) -> Option<String> {
            None
        }
        fn state(&self) -> MenuState {
            MenuState::default()
        }
        fn show_panel(&self, _anchor: [f64; 4]) -> bool {
            std::thread::sleep(std::time::Duration::from_millis(150));
            false
        }
    }

    impl MenuActions for RefusedPanel {
        fn apply(&self, _command: MenuCommand) {}
        fn quit(&self) {}
        fn title(&self) -> String {
            "vn".to_owned()
        }
        fn health_line(&self) -> String {
            String::new()
        }
        fn secure_input_line(&self) -> Option<String> {
            None
        }
        fn state(&self) -> MenuState {
            MenuState::default()
        }
        fn show_panel(&self, _anchor: [f64; 4]) -> bool {
            false
        }
    }

    impl MenuActions for Recorder {
        fn apply(&self, command: MenuCommand) {
            APPLIED.lock().unwrap().push(command);
        }
        fn quit(&self) {}
        fn title(&self) -> String {
            "vn".to_owned()
        }
        fn health_line(&self) -> String {
            String::new()
        }
        fn secure_input_line(&self) -> Option<String> {
            None
        }
        fn state(&self) -> MenuState {
            MenuState::default()
        }
    }

    fn serialise() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    extern "C" fn record_set_delegate(
        _self: *mut c_void,
        _cmd: *mut c_void,
        delegate: *mut c_void,
    ) {
        SET_DELEGATE_CALLS.fetch_add(1, Ordering::Relaxed);
        FAKE_DELEGATE.store(delegate, Ordering::Relaxed);
    }

    /// `-[NSObject respondsToSelector:]`, to ask the runtime the same question
    /// AppKit asks before it sends the reopen message.
    unsafe fn responds_to(object: ffi::ObjcObject, selector: ffi::ObjcSel) -> bool {
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcSel) -> bool =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        send(
            object,
            ffi::lookup_selector(c"respondsToSelector:".as_ptr()),
            selector,
        )
    }

    /// The reopen message exactly as AppKit sends it, through `objc_msgSend`.
    unsafe fn send_reopen(
        delegate: ffi::ObjcObject,
        sender: ffi::ObjcObject,
        has_visible_windows: bool,
    ) -> bool {
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject, bool) -> bool =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        send(
            delegate,
            ffi::lookup_selector(REOPEN_SELECTOR.as_ptr()),
            sender,
            has_visible_windows,
        )
    }

    #[test]
    fn the_fallback_positions_the_menu_with_the_instance_method() {
        let _serial = serialise();
        // The method the fallback sends exists on the menu, not on the class:
        // sending it to `NSMenu` raises instead of opening the menu.
        let instance_selector = unsafe {
            ffi::lookup_selector(c"popUpMenuPositioningItem:atLocation:inView:".as_ptr())
        };
        let menu = unsafe { new_menu() };
        assert!(!menu.is_null(), "a menu builds");
        assert!(
            unsafe { responds_to(menu, instance_selector) },
            "-[NSMenu popUpMenuPositioningItem:atLocation:inView:] exists"
        );
        let class = unsafe { ffi::lookup_class(c"NSMenu".as_ptr()) };
        assert!(
            !unsafe { responds_to(class, instance_selector) },
            "+[NSMenu ...] must not exist; that send is what raises"
        );
        unsafe { send0_void(menu, ffi::lookup_selector(c"release".as_ptr())) };
    }

    /// The fallback's whole send, driven against stand-in objects so nothing
    /// is drawn: the menu must receive it, from the button's own coordinates.
    #[test]
    fn the_fallback_sends_the_positioning_to_the_menu_once() {
        let _serial = serialise();
        POSITIONED.store(0, Ordering::SeqCst);
        POSITIONED_IN_VIEW.store(std::ptr::null_mut(), Ordering::SeqCst);
        POSITIONED_AT.store(u64::MAX, Ordering::SeqCst);

        let menu = unsafe {
            make_object(
                c"goKeysFakeMenu",
                ffi::lookup_selector(c"popUpMenuPositioningItem:atLocation:inView:".as_ptr()),
                fake_positioning as *const () as *const c_void,
                c"c@:@{CGPoint=dd}@",
            )
        };
        let button = unsafe { fake_view() };
        let item = unsafe {
            make_object(
                c"goKeysFakeStatusItem",
                ffi::lookup_selector(c"button".as_ptr()),
                fake_button as *const () as *const c_void,
                c"@@:",
            )
        };
        assert!(!menu.is_null() && !button.is_null() && !item.is_null());

        // Wire the stand-ins in, and put the globals back afterwards.
        let saved_menu = MENU.swap(menu, Ordering::SeqCst);
        let saved_item = STATUS_ITEM.swap(item, Ordering::SeqCst);
        BUTTON.store(button, Ordering::SeqCst);

        // A flipped button (the usual `NSButton`) opens from its bottom edge,
        // y = bounds.height, so the menu never covers the icon …
        FLIPPED.store(true, Ordering::SeqCst);
        VIEW_HEIGHT.store(24.0f64.to_bits(), Ordering::SeqCst);
        POSITIONED.store(0, Ordering::SeqCst);
        POSITIONED_AT.store(u64::MAX, Ordering::SeqCst);
        unsafe { pop_menu_at_item() };
        assert_eq!(POSITIONED.load(Ordering::SeqCst), 1, "the menu is asked");
        assert_eq!(
            POSITIONED_IN_VIEW.load(Ordering::SeqCst),
            button,
            "the status button anchors the menu"
        );
        assert_eq!(
            f64::from_bits(POSITIONED_AT.load(Ordering::SeqCst)),
            24.0,
            "a flipped button anchors at its bottom edge"
        );

        // … and an unflipped one at y = 0, which is already its bottom edge.
        FLIPPED.store(false, Ordering::SeqCst);
        POSITIONED.store(0, Ordering::SeqCst);
        POSITIONED_AT.store(u64::MAX, Ordering::SeqCst);
        unsafe { pop_menu_at_item() };
        assert_eq!(POSITIONED.load(Ordering::SeqCst), 1, "the menu is asked");
        assert_eq!(
            f64::from_bits(POSITIONED_AT.load(Ordering::SeqCst)),
            0.0,
            "an unflipped button anchors at y = 0"
        );

        BUTTON.store(std::ptr::null_mut(), Ordering::SeqCst);
        MENU.store(saved_menu, Ordering::SeqCst);
        STATUS_ITEM.store(saved_item, Ordering::SeqCst);
    }

    /// `-[NSObject instancesRespondToSelector:]`: what an instance of `class`
    /// would answer, without making one (no status item appears on the bar).
    unsafe fn instances_respond_to(class: ffi::ObjcObject, selector: ffi::ObjcSel) -> bool {
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcSel) -> bool =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        send(
            class,
            ffi::lookup_selector(c"instancesRespondToSelector:".as_ptr()),
            selector,
        )
    }

    /// Every message `menu.rs` sends, by the kind of receiver it sends to.
    ///
    /// A class method sent to an instance (or the reverse) is an unrecognized
    /// selector, which aborts the process; this table asks the runtime which
    /// kind actually implements each one. `+[NSMenu popUpMenuPositioning…]` was
    /// exactly that mistake.
    #[test]
    fn every_selector_the_menu_sends_has_a_receiver_that_answers_it() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Sent {
            Class,
            Instance,
        }
        use Sent::{Class as ToClass, Instance as ToInstance};

        // (class name, sent to the class or its instances, selector)
        const SENDS: &[(&str, Sent, &str)] = &[
            // The fallback and the right-click path.
            (
                "NSMenu",
                ToInstance,
                "popUpMenuPositioningItem:atLocation:inView:",
            ),
            ("NSMenu", ToClass, "popUpContextMenu:withEvent:forView:"),
            ("NSMenu", ToInstance, "addItem:"),
            ("NSMenu", ToInstance, "setDelegate:"),
            ("NSMenu", ToInstance, "setAutoenablesItems:"),
            ("NSMenu", ToClass, "alloc"),
            ("NSMenu", ToInstance, "init"),
            // Items.
            ("NSMenuItem", ToClass, "separatorItem"),
            (
                "NSMenuItem",
                ToInstance,
                "initWithTitle:action:keyEquivalent:",
            ),
            ("NSMenuItem", ToInstance, "setTag:"),
            ("NSMenuItem", ToInstance, "tag"),
            ("NSMenuItem", ToInstance, "setEnabled:"),
            ("NSMenuItem", ToInstance, "setState:"),
            ("NSMenuItem", ToInstance, "setAction:"),
            ("NSMenuItem", ToInstance, "setTarget:"),
            ("NSMenuItem", ToInstance, "setSubmenu:"),
            ("NSMenuItem", ToInstance, "setToolTip:"),
            // The status item and its button.
            ("NSStatusBar", ToClass, "systemStatusBar"),
            ("NSStatusBar", ToInstance, "statusItemWithLength:"),
            ("NSStatusItem", ToInstance, "button"),
            ("NSStatusItem", ToInstance, "setImage:"),
            ("NSStatusItem", ToInstance, "setTitle:"),
            ("NSStatusItem", ToInstance, "setAction:"),
            ("NSStatusItem", ToInstance, "setTarget:"),
            ("NSStatusItem", ToInstance, "sendActionOn:"),
            ("NSButton", ToInstance, "window"),
            ("NSButton", ToInstance, "frame"),
            ("NSButton", ToInstance, "image"),
            ("NSButton", ToInstance, "setImage:"),
            ("NSButton", ToInstance, "setTitle:"),
            ("NSButton", ToInstance, "setToolTip:"),
            ("NSButton", ToInstance, "setAccessibilityLabel:"),
            ("NSButton", ToInstance, "effectiveAppearance"),
            // Appearance, strings, pasteboard.
            ("NSAppearance", ToInstance, "name"),
            ("NSString", ToClass, "stringWithUTF8String:"),
            ("NSPasteboard", ToClass, "generalPasteboard"),
            ("NSPasteboard", ToInstance, "clearContents"),
            ("NSPasteboard", ToInstance, "setString:forType:"),
            // The app itself and the click event.
            ("NSApplication", ToClass, "sharedApplication"),
            ("NSApplication", ToInstance, "currentEvent"),
            ("NSApplication", ToInstance, "setActivationPolicy:"),
            ("NSApplication", ToInstance, "run"),
            ("NSApplication", ToInstance, "terminate:"),
            ("NSEvent", ToInstance, "type"),
            ("NSEvent", ToInstance, "modifierFlags"),
            // Any object may be asked these.
            ("NSObject", ToClass, "alloc"),
            ("NSObject", ToClass, "new"),
            ("NSObject", ToInstance, "init"),
            ("NSObject", ToInstance, "retain"),
            ("NSObject", ToInstance, "release"),
            ("NSObject", ToInstance, "description"),
            // The reopen delegate is an instance of ours.
            ("NSObject", ToInstance, "respondsToSelector:"),
        ];

        std::panic::catch_unwind(|| {
            for &(class_name, sent, selector_name) in SENDS {
                let Ok(class_c) = CString::new(class_name) else {
                    panic!("{class_name} has a NUL");
                };
                let Ok(selector_c) = CString::new(selector_name) else {
                    panic!("{selector_name} has a NUL");
                };
                let class = unsafe { ffi::lookup_class(class_c.as_ptr()) };
                assert!(!class.is_null(), "{class_name} must exist");
                let selector = unsafe { ffi::lookup_selector(selector_c.as_ptr()) };
                let answers = match sent {
                    Sent::Class => unsafe { responds_to(class, selector) },
                    Sent::Instance => unsafe { instances_respond_to(class, selector) },
                };
                assert!(
                    answers,
                    "{class_name} does not answer `{selector_name}` as a {sent:?} message"
                );
            }
        })
        .expect("the runtime table");

        // Our own action target answers the action the items point at.
        let target = unsafe { make_target() };
        assert!(!target.is_null(), "the action target builds");
        assert!(
            unsafe { responds_to(target, ffi::lookup_selector(c"gokeysAction:".as_ptr()),) },
            "the target answers gokeysAction:"
        );
        unsafe { send0_void(target, ffi::lookup_selector(c"release".as_ptr())) };
    }

    /// The real `NSAppearance` objects answer as the icon expects; this is the
    /// bug that made the dark colours unreachable.
    #[test]
    fn the_appearance_name_is_read_as_a_string() {
        let _serial = serialise();
        let expected = [
            ("NSAppearanceNameAqua", false),
            ("NSAppearanceNameDarkAqua", true),
            ("NSAppearanceNameVibrantLight", false),
            ("NSAppearanceNameVibrantDark", true),
        ];
        for (name, dark) in expected {
            let appearance = unsafe { appearance_named(name) };
            assert!(
                !appearance.is_null(),
                "{name} must exist on this macOS version"
            );
            let read = unsafe {
                crate::permission::ns_string_to_string(send0(
                    appearance,
                    ffi::lookup_selector(c"name".as_ptr()),
                ))
            };
            assert_eq!(read.as_deref(), Some(name), "the name is an NSString");
            assert_eq!(unsafe { appearance_is_dark(appearance) }, dark, "{name}");
        }
    }

    /// `+[NSAppearance appearanceNamed:]`.
    unsafe fn appearance_named(name: &str) -> ffi::ObjcObject {
        let Ok(c_name) = CString::new(name) else {
            return std::ptr::null_mut();
        };
        let string = unsafe {
            send1_cstr(
                ffi::lookup_class(c"NSString".as_ptr()),
                ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
                c_name.as_ptr(),
            )
        };
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) -> ffi::ObjcObject =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        unsafe {
            send(
                ffi::lookup_class(c"NSAppearance".as_ptr()),
                ffi::lookup_selector(c"appearanceNamed:".as_ptr()),
                string,
            )
        }
    }

    /// The whole query from the button down: a stand-in button whose effective
    /// appearance is a real dark one must report dark.
    #[test]
    fn the_status_button_reports_a_dark_menu_bar() {
        let _serial = serialise();
        let button = unsafe {
            make_object(
                c"goKeysFakeAppearanceButton",
                ffi::lookup_selector(c"effectiveAppearance".as_ptr()),
                fake_effective_appearance as *const () as *const c_void,
                c"@@:",
            )
        };
        assert!(!button.is_null(), "the stand-in button builds");
        for (name, dark) in [
            ("NSAppearanceNameAqua", false),
            ("NSAppearanceNameDarkAqua", true),
        ] {
            APPEARANCE.store(unsafe { appearance_named(name) }, Ordering::SeqCst);
            assert!(!APPEARANCE.load(Ordering::SeqCst).is_null());
            assert_eq!(unsafe { is_dark(button) }, dark, "{name}");
        }
        APPEARANCE.store(std::ptr::null_mut(), Ordering::SeqCst);
        assert!(!unsafe { is_dark(button) }, "no appearance is not dark");
    }

    /// Finder/Spotlight opening the app again must reach the settings window
    /// through the menu item's own action, once, and answer `NO`.
    #[test]
    fn the_reopen_delegate_runs_settings_once_and_answers_no() {
        let _serial = serialise();
        let _ = ACTIONS.set(Box::new(Recorder));
        APPLIED.lock().unwrap().clear();

        let delegate = unsafe { make_delegate() };
        assert!(!delegate.is_null(), "the delegate class must build");
        let selector = unsafe { ffi::lookup_selector(REOPEN_SELECTOR.as_ptr()) };
        assert!(
            unsafe { responds_to(delegate, selector) },
            "the runtime must find applicationShouldHandleReopen:hasVisibleWindows:"
        );

        let answered = unsafe { send_reopen(delegate, std::ptr::null_mut(), false) };
        assert!(!answered, "`NO` means the reopen was handled");
        assert_eq!(
            APPLIED.lock().unwrap().clone(),
            vec![MenuCommand::Settings],
            "one reopen runs one Settings action"
        );
    }

    /// The step `install` performs: hand the application a delegate that
    /// answers the reopen selector, and keep it because AppKit holds it weakly.
    /// Installing must not open anything.
    #[test]
    fn install_sets_a_delegate_that_answers_the_reopen_selector() {
        let _serial = serialise();
        let _ = ACTIONS.set(Box::new(Recorder));
        let before = APPLIED.lock().unwrap().len();
        SET_DELEGATE_CALLS.store(0, Ordering::Relaxed);
        FAKE_DELEGATE.store(std::ptr::null_mut(), Ordering::Relaxed);

        // A stand-in for NSApplication: `install` itself needs the real one,
        // which AppKit only allows the main thread to create.
        let app = unsafe {
            make_object(
                c"goKeysTestApplication",
                ffi::lookup_selector(c"setDelegate:".as_ptr()),
                record_set_delegate as *const () as *const c_void,
                c"v@:@",
            )
        };
        assert!(!app.is_null(), "a stand-in NSApplication");
        assert!(unsafe { install_delegate(app) }, "the delegate installs");

        assert_eq!(
            SET_DELEGATE_CALLS.load(Ordering::Relaxed),
            1,
            "setDelegate: is sent once"
        );
        let chosen = FAKE_DELEGATE.load(Ordering::Relaxed);
        assert_eq!(
            chosen,
            APP_DELEGATE.load(Ordering::Relaxed),
            "the application gets the object kept alive"
        );
        assert!(
            unsafe { responds_to(chosen, ffi::lookup_selector(REOPEN_SELECTOR.as_ptr())) },
            "it answers applicationShouldHandleReopen:hasVisibleWindows:"
        );
        assert_eq!(
            APPLIED.lock().unwrap().len(),
            before,
            "installing must not open a window: only a reopen does"
        );
    }
}
