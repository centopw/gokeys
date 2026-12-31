//! The Mac permission guide: the banner that walks a person through the one
//! System Settings grant goKeys is missing.
//!
//! The banner is `ui/guide.html`, a third webview of this app built at runtime
//! under the [`LABEL`] label. It is always on top and cannot become the key
//! window (`focusable(false)`), so the keyboard stays in the application the
//! person is typing into. It never clicks, toggles or edits anything in System
//! Settings: it opens the pane, offers the installed `goKeys.app` as a real
//! file drag, and turns into "Quay lại goKeys" when the daemon reports the
//! grant. Everything the banner decides from the daemon's answer is the pure
//! [`step`]/[`pane`] pair below, so the state machine is proven without a
//! grant; the drag itself is AppKit and needs a real hand (see [`drag`]).
//!
//! `ui-wire` owns `mod.rs`: the commands here are registered there.
//!
//! The banner belongs *with* the System Settings window it is talking about,
//! not at the bottom of the display. Where that window is comes from
//! `CGWindowListCopyWindowInfo`, which hands another application's window owner
//! pid, layer and bounds to a process with no grant at all — what Screen
//! Recording protects is the window *title*, and [`watch`] never reads it. The
//! banner then follows the window five times a second while it is visible, and
//! the follower stops the moment it is hidden.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::state::Shared;
use crate::place::{Place, Rect};

/// The banner's window label. Not in `tauri.conf.json`: it is only built when
/// the person asks for the guide, and a webview loaded behind every launch
/// would cost a stall nobody asked for.
pub const LABEL: &str = "guide";

/// The page a launch opens when nothing is wrong, and the two the guide uses.
pub const SETTINGS_PAGE: &str = "index.html";
pub const GUIDE_PAGE: &str = "setup.html";
/// The guide's permission step, opened over Settings (`again=1`): its last page
/// goes back there rather than ending a first run.
pub const ACCESS_PAGE: &str = "setup.html?screen=access&again=1";

/// The event the window listens for when the banner goes away (`guide_close`
/// or "Quay lại goKeys"). The payload is null: the window re-reads the daemon's
/// status, which is the only source of the permission.
pub const CLOSED_EVENT: &str = "gokeys://guide_closed";

/// What the banner shows, from the daemon's permission state alone.
///
/// `Drag` is both "not listed" and "listed with the switch off": the daemon
/// cannot tell those apart, so the banner asks for the drag first and switches
/// to the switch step as soon as the person touches the icon (`guide.js`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Drag,
    Monitor,
    Back,
}

impl Step {
    /// The identifier the page switches on.
    pub fn code(self) -> &'static str {
        match self {
            Step::Drag => "drag",
            Step::Monitor => "monitor",
            Step::Back => "back",
        }
    }
}

/// The step a permission state calls for.
///
/// `Partial` is the daemon saying Accessibility is granted while an OLD goKeys
/// entry in Giám sát đầu vào keeps the letters away — the one state that asks
/// for a removal (`–` on that row), never for a grant: its switch is already
/// on. Everything that is not that (missing, a stale entry, a revocation, or no
/// daemon at all) starts at the Accessibility list, which is the only list
/// goKeys needs first.
pub fn step(permission: &str) -> Step {
    match permission {
        "granted" => Step::Back,
        "partial" => Step::Monitor,
        _ => Step::Drag,
    }
}

/// The System Settings pane that grants what is missing, or `""` when nothing
/// is: the anchor `commands::open_pane` already knows.
pub fn pane(permission: &str) -> &'static str {
    match step(permission) {
        Step::Back => "",
        Step::Monitor => "input-monitoring",
        Step::Drag => "accessibility",
    }
}

/// Whether a permission code names a grant the person has to give.
///
/// A whitelist, not "not granted": `unknown` is a window with no daemon to
/// ask, and offline, granted and anything a future daemon might report must
/// never send the person to a permission list that would not help.
pub fn needs_grant(permission: &str) -> bool {
    matches!(
        permission,
        "missing" | "partial" | "stale-entry" | "revoked-while-running"
    )
}

/// The page a launched window opens on.
///
/// A first run owes the guide and gets it from its first page. A launch after
/// that — the typical one after an update, whose entry no longer matches the
/// code signature — lands on the permission step when the daemon has actually
/// answered that a grant is missing, so the one thing that stops typing is the
/// first thing on screen. A working grant, and a daemon that did not answer
/// (`None`, shown as `unknown`), land in Settings as before.
pub fn start(setup_owed: bool, permission: Option<&str>) -> &'static str {
    if setup_owed {
        return GUIDE_PAGE;
    }
    match permission {
        Some(code) if needs_grant(code) => ACCESS_PAGE,
        _ => SETTINGS_PAGE,
    }
}

/// How long a waiting launch gives the daemon to answer.
///
/// Not unbounded: a daemon that comes up minutes later must not move a person
/// who has been working in Settings all that time. Fifteen seconds covers the
/// daemon starting up, and launchd restarting it after an update.
pub const WAIT: Duration = Duration::from_secs(15);

/// Whether the window is still where a waiting launch put it: on Settings, or on
/// a page that has not loaded yet.
///
/// `path` is the URL's path, not the page name: Tauri serves the app's root as
/// `tauri://localhost/`, so Settings is `/` and only a named page is
/// `/index.html` (verifier #505 measured this in real launches). `about:blank`
/// is `blank`, and a window built a moment ago has the empty path; the
/// navigation the answer triggers replaces either.
pub fn on_settings(path: &str) -> bool {
    // The app has exactly three Settings spellings: the root Tauri serves, the
    // named page, and no page at all. Anything else is a page the person chose.
    matches!(path, "/" | "" | "blank") || path == "/index.html" || path == SETTINGS_PAGE
}

/// A launch whose window was built before its daemon answered.
///
/// A window launch asks the daemon once while it builds (see [`start`]); a cold
/// start gets no answer then, because the daemon this launch just started is
/// not listening yet. So the launch keeps waiting — for [`WAIT`] — and the first
/// answer in that time, the one that arrives through the window event, may still
/// decide the page, once.
pub struct Pending {
    awaiting: bool,
    /// When the wait began. Only read while `awaiting`.
    since: Option<Instant>,
}

impl Pending {
    /// Waiting: the build asked and nothing answered, and no guide was owed.
    pub fn waiting() -> Self {
        Self::waiting_at(Instant::now())
    }

    /// Waiting since `since`: the deadline is then a pure comparison.
    pub fn waiting_at(since: Instant) -> Self {
        Self {
            awaiting: true,
            since: Some(since),
        }
    }

    /// Settled: a first run, a launch that is not the window's, or an answer
    /// that came while the window was built.
    pub const fn settled() -> Self {
        Self {
            awaiting: false,
            since: None,
        }
    }

    /// Whether an answer is still owed.
    pub fn is_waiting(&self) -> bool {
        self.is_waiting_at(Instant::now())
    }

    /// Whether an answer is still owed at `now`: none has come, and the wait is
    /// younger than [`WAIT`].
    pub fn is_waiting_at(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|since| self.awaiting && now.saturating_duration_since(since) < WAIT)
    }

    /// Take the answer the daemon just gave: true when the window must go to the
    /// permission step. Any answer settles the launch, so a later `missing`
    /// never moves a window the person has since been working in, and an answer
    /// that comes after [`WAIT`] settles it without moving anyone.
    ///
    /// `in_place` is whether the window is still where the launch put it: see
    /// [`on_settings`].
    pub fn answer(&mut self, in_place: bool, permission: &str) -> bool {
        self.answer_at(Instant::now(), in_place, permission)
    }

    /// The same answer, at a stated moment: the deadline is a pure comparison,
    /// so it can be tested either side of it.
    pub fn answer_at(&mut self, now: Instant, in_place: bool, permission: &str) -> bool {
        let waiting = self.is_waiting_at(now);
        // Whatever it said, the answer settles the launch: one move at most, and
        // no wait left behind.
        self.awaiting = false;
        waiting && in_place && needs_grant(permission)
    }
}

/// What the page polls: the daemon's permission code and the grant it implies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// `gokeys_platform::Permission::code`, or `unknown` with no daemon.
    pub permission: &'static str,
    /// `drag`, `monitor` or `back`.
    pub step: &'static str,
    /// `accessibility`, `input-monitoring`, or empty when granted.
    pub pane: &'static str,
    /// The installed bundle a drop makes a grant for, when there is one.
    pub bundle: String,
    /// Whether `bundle` exists: no bundle means no drag to offer.
    pub installed: bool,
    /// Whether a System Settings window is on screen beside the banner: false
    /// when it was never opened, when it is minimised, and when it was closed
    /// while the grant is still missing. A page can offer to open it again.
    pub settings_open: bool,
}

/// The report for a permission code.
pub fn report(permission: &'static str, bundle: Option<&Path>, settings_open: bool) -> Report {
    Report {
        permission,
        step: step(permission).code(),
        pane: pane(permission),
        bundle: bundle
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        installed: bundle.is_some(),
        settings_open,
    }
}

/// The `.app` a path is inside, if any.
///
/// A bundle's executable is `…/goKeys.app/Contents/MacOS/gokeys-settings`; a
/// `target/debug` build is inside no bundle and offers no drag, because TCC
/// would key a grant to that build and forget it at the next one.
pub fn bundle_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|part| {
            part.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .map(Path::to_path_buf)
}

/// The installed `goKeys.app`: the bundle this process runs from, or the one in
/// `/Applications` when it was launched from a `target/` build.
pub fn installed_bundle() -> Option<PathBuf> {
    if let Some(bundle) = std::env::current_exe().ok().as_deref().and_then(bundle_of) {
        return Some(bundle);
    }
    let installed = PathBuf::from("/Applications/goKeys.app");
    installed.is_dir().then_some(installed)
}

/// How often the banner re-reads where the Settings window is: five times a
/// second, fast enough to sit on a window being dragged into place, and the
/// follower stops the instant the banner is hidden, so nothing polls with no
/// banner on screen.
const FOLLOW: Duration = Duration::from_millis(200);

/// The application whose window the banner sits under. Matched by bundle
/// identifier: the name a person reads is localized.
const SETTINGS_BUNDLE: &str = "com.apple.systempreferences";

/// How long a System Settings window may be missing before the report stops
/// saying it is open. One check is 200 ms, and a window that is still opening or
/// changing pane is a missed read or two; the page shows a "you closed it" card
/// from the report, and flashing that at the person is worse than a second of
/// silence.
pub const STALE: Duration = Duration::from_secs(1);

/// What the banner believes about the System Settings window, over the
/// follower's checks.
///
/// Nothing has been seen when a banner opens; the moment a check finds the
/// window it is open, and it stays open through a miss shorter than [`STALE`].
/// A window that comes back resets the absence, so a pane change never reads as
/// a close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    seen: bool,
    absent: Duration,
}

impl Settings {
    /// A banner that has not looked yet: nothing has been seen.
    pub const fn new() -> Self {
        Self {
            seen: false,
            absent: Duration::ZERO,
        }
    }

    /// One check: whether the window was there, and how long since the last one.
    pub fn tick(&mut self, found: bool, since: Duration) {
        if found {
            self.seen = true;
            self.absent = Duration::ZERO;
        } else if self.seen {
            self.absent = self.absent.saturating_add(since);
        }
    }

    /// Whether the report should say the window is on screen: once it has been
    /// seen, until it has been missing for [`STALE`] without a break.
    pub fn open(&self) -> bool {
        self.seen && self.absent < STALE
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

/// The banner is on screen: the follower is wanted.
static VISIBLE: AtomicBool = AtomicBool::new(false);
/// One follower at a time.
static FOLLOWING: AtomicBool = AtomicBool::new(false);
/// One check at a time: the main thread may be busy for seconds, and a queue of
/// checks behind it would all run at once, repeating what one would have said.
static CHECKING: AtomicBool = AtomicBool::new(false);
/// Whether a System Settings window is beside the banner, smoothed over a miss.
static SETTINGS: Mutex<Settings> = Mutex::new(Settings::new());
/// Where the banner was last put, so a check that finds the same place moves
/// nothing.
static SPOT: Mutex<Option<Place>> = Mutex::new(None);

/// The banner's window, built once and kept hidden between uses.
fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("guide.html".into()))
        .title("goKeys")
        .inner_size(crate::place::BANNER_WIDTH, crate::place::BANNER_HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .closable(false)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .skip_taskbar(true)
        // No keyboard focus, ever: the person is typing somewhere else while
        // they read this. The window cannot become key or main, so a click
        // reaches the page and the keyboard stays where it was.
        .focused(false)
        .focusable(false)
        .accept_first_mouse(true)
        .visible(false)
        .build()
        .map_err(|error| format!("cannot build the guide banner: {error}"))?;
    Ok(window)
}

/// The place beside the Settings window, when it has one on screen.
///
/// Points, not pixels: the window list is in Cocoa screen points, a display's
/// work area is in physical pixels, and the two are converted once here by the
/// display's own scale. Nothing is copied: the window list is read, the one
/// matching window is picked, and it is released.
fn settings_place(app: &AppHandle) -> Option<Place> {
    #[cfg(target_os = "macos")]
    {
        let window = watch::window(SETTINGS_BUNDLE)?;
        let work = work_area(app, Some(window))?;
        Some(crate::place::banner(work, Some(window)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

/// The place the banner opens at: beside the Settings window when it is there,
/// else the bottom of the display the person is looking at. Read once, at an
/// open — a follower that kept re-reading the pointer would drag the banner
/// around the desk while there is no window to sit under.
fn open_place(app: &AppHandle) -> Option<(Place, bool)> {
    if let Some(place) = settings_place(app) {
        return Some((place, true));
    }
    work_area(app, None).map(|work| (crate::place::banner(work, None), false))
}

/// The work area, in points, of the display holding `window`; with no window,
/// of the display under the pointer, which is where the person is looking.
fn work_area(app: &AppHandle, window: Option<Rect>) -> Option<Rect> {
    let monitors = app.available_monitors().ok()?;
    let points = |monitor: &tauri::Monitor| {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        Rect {
            x: (area.position.x as f64 / scale).round() as i32,
            y: (area.position.y as f64 / scale).round() as i32,
            width: (area.size.width as f64 / scale).round() as u32,
            height: (area.size.height as f64 / scale).round() as u32,
        }
    };
    if let Some(window) = window {
        let (x, y) = window.centre();
        if let Some(area) = monitors.iter().map(points).find(|area| area.holds(x, y)) {
            return Some(area);
        }
    }
    let cursor = app.cursor_position().ok()?;
    let monitor = app.monitor_from_point(cursor.x, cursor.y).ok()??;
    Some(points(&monitor))
}

/// Forget where the banner was put: the next open always applies its place.
fn forget_spot() {
    *spot() = None;
}

/// Put the banner where the Settings window is now; true when it moved.
///
/// With no such window the banner stays where it is: a window that is closed,
/// minimised or not open yet leaves the last place on screen, not a banner
/// hopping after the pointer — and the report keeps saying it is open for
/// [`STALE`], so a pane change does not read as a close.
fn settle(app: &AppHandle, window: &WebviewWindow) -> bool {
    let found = settings_place(app);
    // One check, whatever it found: the belief above smooths a miss.
    settings().tick(found.is_some(), FOLLOW);
    let Some(place) = found else {
        return false;
    };
    move_to(window, place)
}

/// The lock on `SPOT`, ignoring poisoning: a panic elsewhere is no reason to
/// stop placing the banner.
fn spot() -> MutexGuard<'static, Option<Place>> {
    match SPOT.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// The lock on [`SETTINGS`], ignoring poisoning: one panic is no reason to
/// report a close that never happened.
fn settings() -> MutexGuard<'static, Settings> {
    match SETTINGS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Move the banner to `place`, unless it is already there.
fn move_to(window: &WebviewWindow, place: Place) -> bool {
    if *spot() == Some(place) {
        return false;
    }
    // A point position, never a pixel one: Tauri divides a physical position by
    // the scale of the display the window is *leaving*, which is the wrong
    // number for a banner moving to another display, while a point position is
    // the same on every display.
    match window.set_position(tauri::LogicalPosition::new(place.x as f64, place.y as f64)) {
        Ok(()) => {
            // Only a place the window actually took is remembered: a refusal
            // is retried at the next check instead of being taken as done.
            *spot() = Some(place);
            true
        }
        Err(error) => {
            eprintln!("gokeys: cannot place the guide banner: {error}");
            false
        }
    }
}

/// Whether a follower check goes on: the banner is still wanted, and its window
/// is still on screen.
///
/// The window is half of it because three paths hide the banner — [`hide`],
/// `commands::guide_close_silently` when the page leaves the guide, and the
/// window's own close — and only the first clears [`VISIBLE`]. Trusting the flag
/// alone left a hidden banner reading itself five times a second until quit
/// (verifier #500).
fn following(wanted: bool, visible: Option<bool>) -> bool {
    wanted && visible == Some(true)
}

/// Follow the Settings window while the banner is up: one thread, one check
/// every [`FOLLOW`], and a position set only when the place actually changed.
fn follow(app: &AppHandle, window: &WebviewWindow) {
    VISIBLE.store(true, Ordering::Release);
    if FOLLOWING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    let banner = window.clone();
    let thread = app.clone();
    let spawned = std::thread::Builder::new()
        .name("guide-follow".into())
        .spawn(move || {
            while VISIBLE.load(Ordering::Acquire) {
                std::thread::sleep(FOLLOW);
                if !VISIBLE.load(Ordering::Acquire) {
                    break;
                }
                // AppKit and Tauri both want the main thread, so the check is
                // handed to it. Nothing waits for it here: the next tick skips
                // while one is still in flight, or fifteen of them would run at
                // once after a three-second main-thread stall (verifier #498).
                if CHECKING.swap(true, Ordering::AcqRel) {
                    continue;
                }
                let app = thread.clone();
                let window = banner.clone();
                let queued = thread.run_on_main_thread(move || {
                    // A hidden window stops the check even when nothing cleared
                    // the flag (`following`), and so does a window that is gone.
                    if following(VISIBLE.load(Ordering::Acquire), window.is_visible().ok()) {
                        settle(&app, &window);
                    } else {
                        VISIBLE.store(false, Ordering::Release);
                    }
                    CHECKING.store(false, Ordering::Release);
                });
                if queued.is_err() {
                    // The app is going away: no check will run to clear it.
                    CHECKING.store(false, Ordering::Release);
                }
            }
            FOLLOWING.store(false, Ordering::Release);
            // Reopened between the last check and this store: nothing is
            // following the banner any more, so start again.
            if VISIBLE.load(Ordering::Acquire) {
                follow(&app, &banner);
            }
        });
    if spawned.is_err() {
        FOLLOWING.store(false, Ordering::Release);
        eprintln!("gokeys: cannot follow the System Settings window");
    }
}

/// Show the banner and open the pane the daemon says is missing.
///
/// The pane is opened here, not by the page, so one press of the guide puts the
/// person in front of the list the banner talks about.
#[tauri::command]
pub fn guide_open(app: AppHandle, state: State<'_, Arc<Shared>>) -> Result<Report, String> {
    let permission = state.view().daemon.permission;
    let bundle = installed_bundle();
    if !pane(permission).is_empty() {
        if let Err(error) = super::commands::open_pane(pane(permission).to_string()) {
            // The banner still helps: the person can open the pane by hand.
            eprintln!("gokeys: cannot open System Settings: {error}");
        }
    }
    let window = window(&app)?;
    // Every open: the person may have moved to another display since the window
    // was built, the Settings window may be anywhere, and the banner must appear
    // beside it rather than where it was left.
    forget_spot();
    // A new banner has seen nothing yet: a window that was open last time is not
    // evidence of one now, so the first check decides, and this one is taken
    // here rather than 200 ms later.
    *settings() = Settings::new();
    let opened = open_place(&app);
    settings().tick(opened.is_some_and(|(_, found)| found), Duration::ZERO);
    if let Some((place, _)) = opened {
        move_to(&window, place);
    }
    #[cfg(target_os = "macos")]
    if let Err(error) = mac::stay_in_background(&window) {
        eprintln!("gokeys: the guide banner will bring goKeys forward: {error}");
    }
    window
        .show()
        .map_err(|error| format!("cannot show the guide banner: {error}"))?;
    // Then keep up with it: the pane opens a moment before System Settings has
    // its window on screen, and the person may drag or resize it.
    follow(&app, &window);
    let open = settings().open();
    Ok(report(permission, bundle.as_deref(), open))
}

/// Hide the banner. Nothing else changes: the grant, the daemon and the window
/// behind it are exactly where they were.
#[tauri::command]
pub fn guide_close(app: AppHandle) {
    hide(&app);
}

/// "Quay lại goKeys": the window comes back and the banner goes away.
#[tauri::command]
pub fn guide_back(app: AppHandle) {
    super::show(&app);
    hide(&app);
}

/// Hide the banner and, only if it was actually up, tell the window it is gone
/// so whatever drew the guide button redraws from the daemon's next answer. The
/// setup page calls `guide_close` when it finishes, and that is not a banner
/// closing: nobody is woken for a banner that was not on screen.
///
/// The one place that hides it. `commands::leave_setup` calls this too: hiding
/// the window behind the follower's back left it reading the window list five
/// times a second until the app quit (verifier #498).
pub(crate) fn hide(app: &AppHandle) {
    // Hidden is what stops the follower: it checks this before every read, so
    // nothing looks at the window list with no banner on screen.
    VISIBLE.store(false, Ordering::Release);
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    let was_up = window.is_visible().unwrap_or(true);
    if let Err(error) = window.hide() {
        eprintln!("gokeys: cannot hide the guide banner: {error}");
    }
    if !was_up {
        return;
    }
    if let Err(error) = app.emit(CLOSED_EVENT, ()) {
        eprintln!("gokeys: cannot announce the closed guide: {error}");
    }
}

/// What the page polls while the banner is up.
#[tauri::command]
pub fn guide_state(state: State<'_, Arc<Shared>>) -> Report {
    let permission = state.view().daemon.permission;
    let bundle = installed_bundle();
    let open = settings().open();
    report(permission, bundle.as_deref(), open)
}

/// What the page says when the drag could not start. AppKit's own errors name
/// selectors and objects, so the person gets this one sentence and the log
/// keeps the detail.
pub const DRAG_FAILED: &str =
    "Không kéo được goKeys: hãy thêm goKeys bằng tay trong Cài đặt hệ thống.";

/// Start a real file drag of the installed bundle, so the person can drop
/// `goKeys.app` straight into the Accessibility list.
///
/// `x`/`y`/`width`/`height` are the icon's rectangle in the page's own
/// coordinates, converted to AppKit's bottom-left origin by the page. The
/// answer is the drag itself: a session AppKit refused, or a window that has
/// none, is an error the page shows instead of a drag that never began.
#[tauri::command]
pub fn guide_drag(app: AppHandle, x: f64, y: f64, width: f64, height: f64) -> Result<(), String> {
    let bundle = installed_bundle().ok_or_else(|| {
        eprintln!("gokeys: no installed goKeys.app to drag");
        DRAG_FAILED.to_string()
    })?;
    let window = app.get_webview_window(LABEL).ok_or_else(|| {
        eprintln!("gokeys: the guide banner is not open");
        DRAG_FAILED.to_string()
    })?;
    #[cfg(target_os = "macos")]
    {
        // A command runs on the main thread (only `async` ones do not), which
        // is where AppKit starts a session. Off it, saying so beats a lie.
        if objc2_foundation::MainThreadMarker::new().is_none() {
            eprintln!("gokeys: the guide drag must start on the main thread");
            return Err(DRAG_FAILED.to_string());
        }
        mac::drag(&window, &bundle, x, y, width, height).map_err(|detail| {
            eprintln!("gokeys: cannot start the goKeys drag: {detail}");
            DRAG_FAILED.to_string()
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (&window, &bundle, x, y, width, height);
        Err("Kéo goKeys vào danh sách chỉ có trên macOS.".to_string())
    }
}

/// Which window belongs to System Settings, without asking for a permission.
///
/// `CGWindowListCopyWindowInfo` hands any process, granted or not, every
/// on-screen window's owner pid, layer and bounds. What the Screen Recording
/// grant protects is the window *title*, a different key (`kCGWindowName`) that
/// is never read here. Proved from a launchd-submitted process whose
/// `CGPreflightScreenCaptureAccess()` was 0: all layer-0 bounds came back and
/// every title key was absent (`shots/mac-io/windows.c`).
#[cfg(target_os = "macos")]
mod watch {
    use std::ffi::{c_char, c_void, CString};

    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;

    use crate::place::Rect;

    /// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`:
    /// a minimized window, a hidden one and one on another Space are not on
    /// screen, which is exactly "there is no window beside the banner".
    const ON_SCREEN: u32 = 1 | 16;
    /// `kCFStringEncodingUTF8`.
    const UTF8: u32 = 0x0800_0100;
    /// `CFNumberType`: a `CFIndex`, which is a 64-bit `isize` here and not an
    /// `i32` (CFNumber.h line 31). Declared `i32` once: it read correctly and
    /// was still undefined behaviour (verifier #498).
    type CFNumberType = isize;
    /// `kCFNumberSInt64Type`.
    const SINT64: CFNumberType = 4;
    /// `kCFNumberDoubleType`.
    const DOUBLE: CFNumberType = 13;

    type CF = *const c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        static kCGWindowOwnerPID: CF;
        static kCGWindowLayer: CF;
        static kCGWindowBounds: CF;

        fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> CF;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(array: CF) -> isize;
        fn CFArrayGetValueAtIndex(array: CF, index: isize) -> CF;
        fn CFDictionaryGetValue(dict: CF, key: CF) -> CF;
        fn CFNumberGetValue(number: CF, kind: CFNumberType, value: *mut c_void) -> bool;
        fn CFStringCreateWithCString(allocator: CF, text: *const c_char, encoding: u32) -> CF;
        fn CFRelease(value: CF);
    }

    /// The window of the application `bundle` the banner sits under, in screen
    /// points: its largest layer-0 window (see [`crate::place::panel`] — a sheet
    /// is layer 0 too and is listed before its parent).
    pub fn window(bundle: &str) -> Option<Rect> {
        unsafe {
            let list = CGWindowListCopyWindowInfo(ON_SCREEN, 0);
            if list.is_null() {
                return None;
            }
            let found = windows(list, bundle);
            CFRelease(list);
            found
        }
    }

    /// Every on-screen window of that application with its layer, handed to
    /// [`crate::place::panel`] without an intermediate list.
    unsafe fn windows(list: CF, bundle: &str) -> Option<Rect> {
        let count = unsafe { CFArrayGetCount(list) };
        crate::place::panel((0..count).filter_map(|index| {
            let info = unsafe { CFArrayGetValueAtIndex(list, index) };
            if info.is_null() {
                return None;
            }
            let layer = unsafe { number(info, kCGWindowLayer) }?;
            let pid = i32::try_from(unsafe { number(info, kCGWindowOwnerPID) }?).ok()?;
            // Another application's windows are neither measured nor kept.
            if !is_bundle(pid, bundle) {
                return None;
            }
            Some((layer, unsafe { bounds(info) }?))
        }))
    }

    /// One integer of a window dictionary.
    unsafe fn number(info: CF, key: CF) -> Option<i64> {
        let value = unsafe { CFDictionaryGetValue(info, key) };
        if value.is_null() {
            return None;
        }
        let mut out: i64 = 0;
        let read = unsafe { CFNumberGetValue(value, SINT64, (&raw mut out).cast()) };
        read.then_some(out)
    }

    /// The window's rectangle, in screen points.
    unsafe fn bounds(info: CF) -> Option<Rect> {
        let dict = unsafe { CFDictionaryGetValue(info, kCGWindowBounds) };
        if dict.is_null() {
            return None;
        }
        let (x, y) = (unsafe { part(dict, "X") }?, unsafe { part(dict, "Y") }?);
        let (width, height) = (unsafe { part(dict, "Width") }?, unsafe {
            part(dict, "Height")
        }?);
        (width > 0.0 && height > 0.0).then(|| Rect {
            x: x.round() as i32,
            y: y.round() as i32,
            width: width.round() as u32,
            height: height.round() as u32,
        })
    }

    /// One value of the bounds dictionary, by its key.
    unsafe fn part(dict: CF, key: &str) -> Option<f64> {
        let name = CString::new(key).ok()?;
        let cf = unsafe { CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), UTF8) };
        if cf.is_null() {
            return None;
        }
        let value = unsafe { CFDictionaryGetValue(dict, cf) };
        unsafe { CFRelease(cf) };
        if value.is_null() {
            return None;
        }
        let mut out: f64 = 0.0;
        let read = unsafe { CFNumberGetValue(value, DOUBLE, (&raw mut out).cast()) };
        read.then_some(out)
    }

    /// Whether `pid` runs `bundle`. The name a person sees is localized, the
    /// identifier is not, so every match is by identifier.
    fn is_bundle(pid: i32, bundle: &str) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|app| app.bundleIdentifier())
            .is_some_and(|id| id.isEqualToString(&NSString::from_str(bundle)))
    }
}

/// The native half: AppKit's drag-out, and only that.
///
/// There is no Tauri call for dragging a file out of a webview, and the page
/// cannot start one itself: a web page's drag carries text, never the bundle a
/// TCC list needs. This is the AppKit session every Mac application uses, from
/// the window's content view, with the bundle's own icon as the drag image.
#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr};
    use std::path::Path;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use tauri::WebviewWindow;

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }

    // The one declaration of `objc_msgSend`; every send below casts the same
    // symbol to the exact signature of its selector, the way `gokeys-macos`'s
    // `ffi` and `gokeys-daemon`'s `clipboard` do. A C-variadic declaration is
    // what crashed this on Apple silicon: the runtime reads a fixed call, and a
    // variadic one lays the arguments out differently.
    extern "C" {
        /// The symbol's one declaration: `send0` is `objc_msgSend` itself.
        #[link_name = "objc_msgSend"]
        fn send0(object: Id, selector: Sel) -> Id;
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
        fn objc_registerClassPair(class: Id);
        fn class_addMethod(class: Id, name: Sel, imp: *const c_void, types: *const c_char) -> bool;
    }

    /// One message send, typed as its selector really is: `a, b => u64` repeats
    /// for every argument, and the type after `;` is the result. Nothing here is
    /// variadic, so a struct argument and a `float` keep their own layout.
    ///
    /// Call it from an unsafe context: it sends a message to an object and
    /// trusts the signature written at the call.
    macro_rules! send {
        ($object:expr, $selector:expr $(, $argument:expr => $kind:ty)* ; $result:ty) => {{
            let send: unsafe extern "C" fn(Id, Sel $(, $kind)*) -> $result =
                std::mem::transmute(send0 as *const ());
            send($object, sel($selector) $(, $argument)*)
        }};
    }

    fn sel(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    fn class(name: &CStr) -> Id {
        unsafe { objc_getClass(name.as_ptr()) }
    }

    /// An `NSString` for `text`. The URL copies it, so nothing outlives the call.
    unsafe fn string(text: &str) -> Result<Id, String> {
        let utf8 = std::ffi::CString::new(text).map_err(|_| "the path has a NUL".to_string())?;
        let text = send!(
            send!(class(c"NSString"), c"alloc"; Id),
            c"initWithUTF8String:",
            utf8.as_ptr() => *const c_char;
            Id
        );
        if text.is_null() {
            return Err("cannot make an NSString".into());
        }
        Ok(text)
    }

    /// The bundle's own file URL: the one thing a TCC list accepts as a drop.
    unsafe fn url_for(bundle: &Path) -> Result<Id, String> {
        let url = send!(
            send!(class(c"NSURL"), c"alloc"; Id),
            c"initFileURLWithPath:",
            string(&bundle.to_string_lossy())? => Id;
            Id
        );
        if url.is_null() {
            return Err("cannot make the bundle's file URL".into());
        }
        Ok(url)
    }

    /// The string an NSString or NSURL holds, for the test below.
    #[cfg(test)]
    unsafe fn text_of(object: Id) -> String {
        let bytes = send!(object, c"UTF8String"; *const c_char);
        if bytes.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(bytes) }
            .to_string_lossy()
            .into_owned()
    }

    /// The drag's source object. It lives for the process: a session can still
    /// ask it for the operation mask after the drag began.
    static SOURCE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// The source operation mask: a copy, which is what adding an app to a TCC
    /// list is. Implemented on a small class made at runtime, because the view
    /// that hosts a webview does not answer this selector.
    unsafe extern "C" fn operation_mask(_this: Id, _cmd: Sel, _session: Id, _context: i64) -> u64 {
        1 // NSDragOperationCopy
    }

    unsafe fn source() -> Id {
        let existing = SOURCE.load(Ordering::Acquire);
        if !existing.is_null() {
            return existing;
        }
        unsafe {
            let made =
                objc_allocateClassPair(class(c"NSObject"), c"GoKeysGuideDragSource".as_ptr(), 0);
            if made.is_null() {
                return std::ptr::null_mut();
            }
            // "Q@:@q": a `NSUInteger` result, then self, the command, the
            // session and `NSDraggingContext`, which is an `NSInteger`.
            let added = class_addMethod(
                made,
                sel(c"draggingSession:sourceOperationMaskForDraggingContext:"),
                operation_mask as *const c_void,
                c"Q@:@q".as_ptr(),
            );
            if !added {
                return std::ptr::null_mut();
            }
            objc_registerClassPair(made);
            let instance = send!(send!(made, c"alloc"; Id), c"init"; Id);
            SOURCE.store(instance, Ordering::Release);
            instance
        }
    }

    /// The pasteboard item the person drags: the bundle's own file URL as its
    /// writer, its Finder icon as the picture, and the icon's rectangle as its
    /// frame. Split out of [`drag`] so the test below builds the very same
    /// item: a wrong message-send layout crashes here, it does not return.
    unsafe fn item(bundle: &Path, frame: Rect) -> Result<Id, String> {
        let url = unsafe { url_for(bundle)? };
        let item = send!(
            send!(class(c"NSDraggingItem"), c"alloc"; Id),
            c"initWithPasteboardWriter:",
            url => Id;
            Id
        );
        if item.is_null() {
            return Err("cannot make the drag item".into());
        }
        let icon = send!(
            send!(class(c"NSWorkspace"), c"sharedWorkspace"; Id),
            c"iconForFile:",
            string(&bundle.to_string_lossy())? => Id;
            Id
        );
        send!(item, c"setDraggingFrame:contents:", frame => Rect, icon => Id; ());
        Ok(item)
    }

    /// The left-mouse-down the session starts from, at the middle of `frame`.
    /// `window` is a window number; zero is fine for a window that does not
    /// exist, which is what the test uses.
    unsafe fn mouse_down(window: i64, frame: Rect) -> Result<Id, String> {
        let event = send!(
            class(c"NSEvent"),
            c"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
            1u64 => u64,                                            // NSEventTypeLeftMouseDown
            Point {
                x: frame.origin.x + frame.size.width / 2.0,
                y: frame.origin.y + frame.size.height / 2.0,
            } => Point,
            0u64 => u64,                                            // no modifiers
            0.0f64 => f64,                                          // timestamp
            window => i64,                                          // window number
            std::ptr::null_mut::<c_void>() => Id,                   // no graphics context
            0i64 => i64,                                            // event number
            1i64 => i64,                                            // click count
            1.0f32 => f32;                                          // pressure
            Id
        );
        if event.is_null() {
            return Err("cannot make the drag's mouse event".into());
        }
        Ok(event)
    }

    /// Whether a window can be told not to activate its app (a private setter,
    /// so asked for rather than assumed).
    pub fn can_stay_in_background() -> bool {
        unsafe {
            send!(
                class(c"NSWindow"),
                c"instancesRespondToSelector:",
                sel(c"_setPreventsActivation:") => Sel;
                bool
            )
        }
    }

    /// Pressing the banner must not make goKeys the active app: the banner cannot
    /// become key, so AppKit would raise the main window instead, on top of the
    /// very list the person is dragging into. This is what a non-activating
    /// `NSPanel` is to the window server; the banner is a plain Tauri window.
    pub fn stay_in_background(window: &WebviewWindow) -> Result<(), String> {
        let native = window
            .ns_window()
            .map_err(|error| format!("no window: {error}"))?;
        if !can_stay_in_background() {
            return Err("this macOS has no _setPreventsActivation:".into());
        }
        unsafe { send!(native, c"_setPreventsActivation:", true => bool; ()) };
        Ok(())
    }

    /// Begin dragging `bundle` out of `window`, with its rectangle already in
    /// AppKit's bottom-left coordinates.
    pub fn drag(
        window: &WebviewWindow,
        bundle: &Path,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), String> {
        let native = window
            .ns_window()
            .map_err(|error| format!("no window: {error}"))?;
        let frame = Rect {
            origin: Point { x, y },
            size: Size { width, height },
        };
        unsafe {
            let view = send!(native, c"contentView"; Id);
            if view.is_null() {
                return Err("the window has no content view".into());
            }
            let item = item(bundle, frame)?;
            let items = send!(class(c"NSArray"), c"arrayWithObject:", item => Id; Id);
            if items.is_null() {
                return Err("cannot make the drag's item list".into());
            }
            let event = mouse_down(send!(native, c"windowNumber"; i64), frame)?;
            let source = source();
            if source.is_null() {
                return Err("cannot make the drag's source".into());
            }
            let session = send!(
                view,
                c"beginDraggingSessionWithItems:event:source:",
                items => Id,
                event => Id,
                source => Id;
                Id
            );
            if session.is_null() {
                return Err("AppKit did not start the drag".into());
            }
        }
        Ok(())
    }

    /// What the drag made, read back, without starting a session: the test's
    /// way to prove the sends lay their arguments out the way AppKit reads them
    /// (the variadic version crashed here) and that every value arrived.
    #[cfg(test)]
    pub struct Built {
        /// The URL's own path.
        pub url_path: String,
        /// The item's dragging frame: x, y, width, height.
        pub frame: (f64, f64, f64, f64),
        /// The event: type, x, y, window number, clicks, pressure, flags.
        pub event: (u64, f64, f64, i64, i64, f32, u64),
        /// What the source answers the session.
        pub mask: u64,
    }

    #[cfg(test)]
    pub fn drag_objects(bundle: &Path, frame: (f64, f64, f64, f64)) -> Result<Built, String> {
        let rect = Rect {
            origin: Point {
                x: frame.0,
                y: frame.1,
            },
            size: Size {
                width: frame.2,
                height: frame.3,
            },
        };
        unsafe {
            let url = url_for(bundle)?;
            let item = item(bundle, rect)?;
            let event = mouse_down(7, rect)?;
            let source = source();
            let dragging = send!(item, c"draggingFrame"; Rect);
            let location = send!(event, c"locationInWindow"; Point);
            Ok(Built {
                url_path: text_of(send!(url, c"path"; Id)),
                frame: (
                    dragging.origin.x,
                    dragging.origin.y,
                    dragging.size.width,
                    dragging.size.height,
                ),
                event: (
                    send!(event, c"type"; u64),
                    location.x,
                    location.y,
                    send!(event, c"windowNumber"; i64),
                    send!(event, c"clickCount"; i64),
                    send!(event, c"pressure"; f32),
                    send!(event, c"modifierFlags"; u64),
                ),
                mask: send!(
                    source,
                    c"draggingSession:sourceOperationMaskForDraggingContext:",
                    std::ptr::null_mut::<c_void>() => Id,
                    0i64 => i64;
                    u64
                ),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn granted_permission_offers_the_way_back() {
        assert_eq!(step("granted"), Step::Back);
        assert_eq!(pane("granted"), "");
        assert_eq!(report("granted", None, false).step, "back");
    }

    #[test]
    fn partial_asks_for_the_old_entry_and_nothing_else_does() {
        // The daemon says "partial" when Accessibility is granted and an OLD
        // goKeys entry in Giám sát đầu vào still keeps the letters away
        // (`gokeys_macos::PermissionReport`): the one state whose move is to
        // remove that entry, so it is the one state that opens that pane.
        assert_eq!(step("partial"), Step::Monitor);
        assert_eq!(pane("partial"), "input-monitoring");
        for code in [
            "missing",
            "stale-entry",
            "revoked-while-running",
            "unknown",
            "offline",
        ] {
            assert_eq!(step(code), Step::Drag, "{code} starts at Accessibility");
            assert_eq!(pane(code), "accessibility", "{code} opens Accessibility");
        }
    }

    #[test]
    fn a_bundle_is_found_from_the_executable_and_nowhere_else() {
        assert_eq!(
            bundle_of(Path::new(
                "/Applications/goKeys.app/Contents/MacOS/gokeys-settings"
            )),
            Some(PathBuf::from("/Applications/goKeys.app"))
        );
        // A `target/` build is nobody's grant: TCC keys it to the build and
        // forgets it at the next one.
        assert_eq!(
            bundle_of(Path::new(
                "/Users/x/git/gokeys/target/debug/gokeys-settings"
            )),
            None
        );
    }

    /// What a launch opens, one case per way the daemon can answer. The banner's
    /// geometry is `place`'s own tests; this is the decision that puts a person
    /// in front of the missing grant.
    #[test]
    fn a_launch_opens_the_permission_step_only_for_a_missing_grant() {
        // The first run owes the guide: it starts at the guide's own first page
        // whatever the daemon says.
        assert_eq!(start(true, Some("granted")), GUIDE_PAGE);
        assert_eq!(start(true, Some("missing")), GUIDE_PAGE);

        // After that, a state that names a grant the person must give lands on
        // the permission step, over Settings.
        for code in ["missing", "partial", "stale-entry", "revoked-while-running"] {
            assert_eq!(start(false, Some(code)), ACCESS_PAGE, "{code}");
            assert!(needs_grant(code), "{code}");
        }

        // A working grant, a daemon that did not answer, and anything this
        // build does not know are Settings, exactly as before.
        for code in ["granted", "unknown", "offline", ""] {
            assert_eq!(start(false, Some(code)), SETTINGS_PAGE, "{code}");
            assert!(!needs_grant(code), "{code}");
        }
        assert_eq!(start(false, None), SETTINGS_PAGE);
    }

    /// Without it a press on the banner raises the main window over System
    /// Settings, in the middle of the drag.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_banner_can_be_kept_from_activating_the_app() {
        assert!(mac::can_stay_in_background());
    }

    /// macOS only. The drag's message sends are declared by hand, so the one
    /// honest test is the real thing: build the pasteboard item and the mouse
    /// event AppKit will be handed and read every value back. A wrong layout
    /// (the C-variadic version this replaced) crashed here instead of
    /// returning, and a wrong argument order would show as a wrong number.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_drag_objects_hold_what_appkit_was_given() {
        let built = mac::drag_objects(
            Path::new("/Applications/goKeys.app"),
            (14.0, 17.0, 62.0, 40.0),
        )
        .expect("the drag objects");
        assert_eq!(built.url_path, "/Applications/goKeys.app");
        assert_eq!(built.frame, (14.0, 17.0, 62.0, 40.0));
        // NSEventTypeLeftMouseDown at the frame's middle, one click, pressure 1.
        assert_eq!(built.event, (1, 45.0, 37.0, 7, 1, 1.0, 0));
        assert_eq!(built.mask, 1);
    }

    /// The page shows a card when the report says the window is gone, and a
    /// window that is opening or changing pane is a missed read or two: the
    /// report only says closed after a whole second of continuous absence.
    #[test]
    fn a_settings_window_is_closed_only_after_a_second_of_absence() {
        // Nothing seen: not open, however long it is missing.
        let mut settings = Settings::new();
        settings.tick(false, FOLLOW);
        settings.tick(false, Duration::from_secs(5));
        assert!(!settings.open());

        // Seen: open at once, and one missed read is not a close.
        settings.tick(true, FOLLOW);
        assert!(settings.open());
        settings.tick(false, FOLLOW);
        assert!(settings.open());

        // Still not after three more misses (800 ms of absence)...
        for _ in 0..3 {
            settings.tick(false, FOLLOW);
        }
        assert!(settings.open());

        // ...and a whole second of continuous absence is.
        settings.tick(false, FOLLOW);
        assert!(!settings.open());

        // A window that comes back is open again, and a miss straight after it
        // starts the count over rather than closing at once.
        settings.tick(true, FOLLOW);
        assert!(settings.open());
        settings.tick(false, FOLLOW);
        assert!(settings.open());

        // A new banner has seen nothing: the last banner's window is not
        // evidence of one now.
        let fresh = Settings::new();
        assert!(!fresh.open());
        assert_ne!(fresh, settings);
    }

    /// What counts as the launch's own page, from the URL the webview reports.
    /// Tauri serves `WebviewUrl::App("index.html")` as `tauri://localhost/`, so
    /// the path is `/`: without that, the divert never fired in a real launch
    /// (verifier #505, 16 scenarios, 0 diverted).
    #[test]
    fn the_launch_page_is_settings_however_its_url_is_spelled() {
        // Still where the launch put it.
        assert!(on_settings("/"), "tauri://localhost/");
        assert!(on_settings("/index.html"), "a named page");
        assert!(on_settings("blank"), "about:blank");
        assert!(on_settings(""), "a window with no URL yet");
        // Somewhere the person went.
        assert!(!on_settings("/setup.html"));
        assert!(!on_settings("/panel.html"));
        assert!(!on_settings("/settings/index.html"));
    }

    /// The wait has a deadline: a daemon that first answers after it settles the
    /// launch without moving a person who has been working in Settings.
    #[test]
    fn a_wait_that_ran_out_settles_without_moving_anyone() {
        let start = Instant::now();
        let just = WAIT - Duration::from_millis(1);
        assert!(Pending::waiting_at(start).is_waiting_at(start + just));
        assert!(Pending::waiting_at(start).answer_at(start + just, true, "missing"));
        // At the deadline, and after it.
        assert!(!Pending::waiting_at(start).is_waiting_at(start + WAIT));
        assert!(!Pending::waiting_at(start).answer_at(start + WAIT, true, "missing"));
        assert!(!Pending::waiting_at(start).answer_at(
            start + WAIT + Duration::from_millis(1),
            true,
            "missing"
        ));
        // A settled launch is not waiting at any moment.
        assert!(!Pending::settled().is_waiting_at(start));
        assert!(!Pending::settled().answer_at(start, true, "missing"));
    }

    /// A cold start: the window was built before the daemon answered, so its one
    /// answer still decides, and settles the launch whatever it says.
    #[test]
    fn a_cold_start_takes_the_first_answer_once() {
        // Nothing answered at build time, so the window opened Settings; the
        // daemon comes up and says "missing": one move, to the permission step.
        let mut launch = Pending::waiting();
        assert!(launch.is_waiting());
        assert!(launch.answer(true, "missing"));
        // That answer settled the launch, whatever it said: a second "missing"
        // while the person types in Settings moves nothing.
        assert!(!launch.is_waiting());
        assert!(!launch.answer(true, "missing"));
        assert!(!launch.answer(true, "stale-entry"));

        // A daemon that answers "granted" first moves nothing, and settles the
        // same: a grant that goes missing later in the session is the window's
        // own notice to show, not a page taken over.
        let mut launch = Pending::waiting();
        assert!(!launch.answer(true, "granted"));
        assert!(!launch.answer(true, "missing"));

        // A settled launch never moves: a first run, a launch that is not the
        // window's, or an answer that came while the window was built.
        assert!(!Pending::settled().is_waiting());
        assert!(!Pending::settled().answer(true, "missing"));

        // Only while the window is still where the launch put it: someone who
        // opened the guide or the panel first stays there.
        assert!(!Pending::waiting().answer(false, "missing"));

        // The same four answers the launch's own page opens for.
        for code in ["missing", "partial", "stale-entry", "revoked-while-running"] {
            assert!(Pending::waiting().answer(true, code), "{code}");
        }
        for code in ["granted", "unknown", "offline", ""] {
            assert!(!Pending::waiting().answer(true, code), "{code}");
        }
    }

    #[test]
    fn a_report_carries_the_bundle_only_when_there_is_one() {
        let bundle = Path::new("/Applications/goKeys.app");
        let installed = report("missing", Some(bundle), true);
        assert!(installed.installed);
        assert_eq!(installed.bundle, "/Applications/goKeys.app");
        assert!(installed.settings_open);
        let missing = report("missing", None, false);
        assert!(!missing.installed);
        assert_eq!(missing.bundle, "");
        // A closed System Settings window is part of the report, so the page can
        // offer to open it again.
        assert!(!missing.settings_open);
        assert!(report("granted", None, true).settings_open);
    }

    /// The follower stops on the window, not on the flag: `leave_setup` hides
    /// the banner through `guide_close_silently`, which never clears `VISIBLE`,
    /// and a banner that kept checking after that read the window list five
    /// times a second until quit (verifier #500).
    #[test]
    fn a_hidden_or_closed_banner_stops_the_follower() {
        assert!(following(true, Some(true)));
        // Hidden by a path that did not clear the flag.
        assert!(!following(true, Some(false)));
        // Gone: the window is destroyed, or the question cannot be answered.
        assert!(!following(true, None));
        // Told to stop, whatever the window says.
        assert!(!following(false, Some(true)));
        assert!(!following(false, None));
    }
}
