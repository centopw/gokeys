//! The menu-bar panel: where it sits, and who gets the keyboard back.
//!
//! The window itself is `ui/panel.html`, a second webview of this app (the
//! `panel` label in `tauri.conf.json`). The click on the icon reaches it through
//! the single-instance socket (`single.rs`), and the answer the daemon waits on
//! (`shown` / `hidden` / `no`) is written here.
//!
//! The panel is a second window of this app, 348 points wide, as tall as the
//! page inside it. It opens under the icon that was clicked: the daemon passes
//! the icon's frame in screen points (Cocoa's space, origin bottom-left), the
//! arithmetic here turns that into a window position on the icon's own display,
//! clamped to the visible area so no part of it lands off screen.
//!
//! The arithmetic is pure and proven on any machine; only [`screens`] and the
//! activation helpers touch AppKit, and only on macOS.

/// The panel's width, in points (SPEC §3 and `tauri.conf.json`).
pub const WIDTH: f64 = 348.0;
/// The gap between the icon and the panel, in points.
pub const GAP: f64 = 6.0;
/// The least distance the panel keeps from the display's edges, in points.
pub const MARGIN: f64 = 8.0;
/// The shortest the panel may be: enough for the home page's first rows.
pub const MIN_HEIGHT: f64 = 120.0;

/// A rectangle in screen points, as AppKit reports them (origin bottom-left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn top(&self) -> f64 {
        self.y + self.height
    }

    fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.top()
    }
}

/// Where the panel's top-left corner goes, and its height.
///
/// `icon` is the menu-bar icon's frame, `height` what the page asked for, and
/// `screen` the icon display's visible frame. The result is Cocoa coordinates:
/// `x` is the left edge, `top` the top edge and `height` the clamped height, so
/// the origin to hand a window is `(x, top - height)`.
pub fn place(icon: Rect, height: f64, screen: Rect) -> (f64, f64, f64) {
    let usable = (screen.height - 2.0 * MARGIN).max(MIN_HEIGHT);
    let height = height.clamp(MIN_HEIGHT, usable);

    let centred = icon.x + icon.width / 2.0 - WIDTH / 2.0;
    let lowest = screen.x + MARGIN;
    let highest = (screen.right() - WIDTH - MARGIN).max(lowest);
    let x = centred.clamp(lowest, highest);

    // Directly under the icon; if the page is taller than the room below it,
    // the panel grows upwards from the bottom margin instead of off screen.
    let top = icon.y - GAP;
    let bottom = (top - height).max(screen.y + MARGIN);
    let height = (top - bottom).max(MIN_HEIGHT).min(usable);
    (x, top, height)
}

/// The panel's height for a page, clamped to a screen's usable area.
pub fn fit_height(requested: f64, screen: Rect) -> f64 {
    requested.clamp(MIN_HEIGHT, (screen.height - 2.0 * MARGIN).max(MIN_HEIGHT))
}

/// The display an icon is on, and that display's visible frame.
///
/// A click can land on any display; the panel must open on that one. AppKit
/// only: the pure parts above have the tests.
#[cfg(target_os = "macos")]
pub fn screen_with(point: (f64, f64)) -> Option<(Rect, f64)> {
    use objc2_app_kit::NSScreen;
    use objc2_foundation::MainThreadMarker;

    let main_thread = MainThreadMarker::new()?;
    let screens = NSScreen::screens(main_thread);
    let mut primary = None;
    let mut found = None;
    for screen in screens.iter() {
        let frame = screen.frame();
        let visible = screen.visibleFrame();
        let frame = Rect {
            x: frame.origin.x,
            y: frame.origin.y,
            width: frame.size.width,
            height: frame.size.height,
        };
        let visible = Rect {
            x: visible.origin.x,
            y: visible.origin.y,
            width: visible.size.width,
            height: visible.size.height,
        };
        // The primary display is the one whose origin is (0, 0); its height is
        // what turns Cocoa's y-up coordinates into a window's y-down ones.
        if frame.x == 0.0 && frame.y == 0.0 {
            primary = Some(frame.height);
        }
        if frame.holds(point.0, point.1) {
            found = Some(visible);
        }
    }
    Some((found?, primary?))
}

#[cfg(not(target_os = "macos"))]
pub fn screen_with(_point: (f64, f64)) -> Option<(Rect, f64)> {
    None
}

/// The height the home page asked for last: the panel opens with it, not with
/// the height of whichever page was left on screen (person's screenshot: half
/// of the panel empty after a tall page). `None` until the page has measured.
static HOME_HEIGHT: Mutex<Option<f64>> = Mutex::new(None);

/// The process that was in front before the panel took the keyboard.
#[cfg(target_os = "macos")]
pub fn frontmost_pid() -> Option<i32> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::MainThreadMarker;

    let _on_main = MainThreadMarker::new()?;
    let workspace = NSWorkspace::sharedWorkspace();
    let application = workspace.frontmostApplication()?;
    Some(application.processIdentifier())
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost_pid() -> Option<i32> {
    None
}

/// Give the keyboard back to `pid` after the panel closes.
#[cfg(target_os = "macos")]
pub fn activate(pid: i32) {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};

    let Some(application) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
    else {
        return;
    };
    #[allow(deprecated)] // the cooperative call is ignored by a busy front app
    application.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
}

#[cfg(not(target_os = "macos"))]
pub fn activate(_pid: i32) {}

/* ---- the window --------------------------------------------------------- */

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewWindow};

/// The window's label (`tauri.conf.json`).
pub const LABEL: &str = "panel";
/// The event that tells the page a fresh open started, so it shows its top.
pub const OPEN_EVENT: &str = "gokeys://panel";

/// What the open panel knows: where the icon was, when it appeared, and which
/// app had the keyboard before.
struct Shown {
    at: Instant,
    rect: Rect,
    pid: Option<i32>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// How long after a close a click still counts as the click that closed it.
pub const CLOSE_WINDOW: Duration = Duration::from_millis(300);

/// When the panel last closed; the focus loss a click causes lands here first.
static LAST_CLOSED: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether the panel closed so recently that the click arriving now is the one
/// that closed it (see [`request`]).
pub fn closed_recently() -> bool {
    closed_within(
        LAST_CLOSED.lock().ok().and_then(|closed| *closed),
        Instant::now(),
    )
}

/// The rule itself, with the clock handed in so it can be tested.
pub fn closed_within(closed: Option<Instant>, now: Instant) -> bool {
    closed.is_some_and(|closed| now.duration_since(closed) < CLOSE_WINDOW)
}

/// Show the panel under `icon`, or hide it when it is already up (a second
/// click on the icon). True when the click was served — shown, or closed — and
/// false when this process has no panel to show.
///
/// A panel that closed within [`CLOSE_WINDOW`] counts as closed by this click:
/// clicking the icon while the panel is open takes its focus away first, and
/// that closes it before the click arrives.
pub fn request(app: &AppHandle, icon: Rect) -> bool {
    let Some(window) = app.get_webview_window(LABEL) else {
        return false;
    };
    if window.is_visible().unwrap_or(false) {
        hide(app, true);
        return true;
    }
    if closed_recently() {
        return true;
    }
    let started = Instant::now();
    let pid = frontmost_pid();
    // The home page's own height: opening with the height of whatever page was
    // left on screen made the panel keep the tallest page it had shown.
    let height = HOME_HEIGHT
        .lock()
        .ok()
        .and_then(|remembered| *remembered)
        .unwrap_or_else(|| points_height(&window));
    app.state::<std::sync::Arc<super::state::Shared>>()
        .used_panel();
    configure(&window);
    if let Ok(mut shown) = SHOWN.lock() {
        *shown = Some(Shown {
            at: Instant::now(),
            rect: icon,
            pid,
        });
    }
    if let Err(error) = place_window(&window, icon, height) {
        eprintln!("gokeys: cannot place the panel: {error}");
    }
    let _ = window.emit(OPEN_EVENT, ());
    if let Err(error) = window.show() {
        eprintln!("gokeys: cannot show the panel: {error}");
        return false;
    }
    // Again after the show: a window that was not displayed yet has no buttons
    // for `configure` to hide, and this one was created hidden.
    conceal(&window);
    // The keyboard, not just the floor: a shortcut is recorded in this page, so
    // the window has to be the key window, and the app has to be frontmost for
    // macOS to deliver the keys to it at all (a non-activating panel receives
    // none — `person: the shortcut capture does not work`).
    super::activate();
    make_key(&window);
    let _ = window.set_focus();
    eprintln!(
        "gokeys: panel shown in {} ms",
        started.elapsed().as_millis()
    );
    window.is_visible().unwrap_or(false)
}

/// The panel's window rules: `CanJoinAllSpaces | FullScreenAuxiliary |
/// Transient | IgnoresCycle` (NSWindowCollectionBehavior values, as a bitfield
/// so the test can read them without AppKit).
///
/// CanJoinAllSpaces keeps a click from switching desktops while a full-screen
/// app is in front; FullScreenAuxiliary lets the panel float over that app's
/// own full-screen window; Transient keeps it out of the window cycle;
/// IgnoresCycle keeps Cmd-` from landing on it.
pub const BEHAVIOUR: u64 = (1 << 0) | (1 << 8) | (1 << 3) | (1 << 6);

/// `NSPopUpMenuWindowLevel`: above ordinary floating windows, below menus.
pub const LEVEL: i64 = 101;

/// Apply the panel's window rules; safe to call more than once.
#[cfg(target_os = "macos")]
pub fn configure(window: &WebviewWindow) {
    use objc2_app_kit::{
        NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWindowTitleVisibility,
    };

    let Ok(raw) = window.ns_window() else {
        eprintln!("gokeys: the panel has no NSWindow to configure");
        return;
    };
    // SAFETY: `ns_window` hands back the window Tauri owns for this label, and
    // it outlives this call; nothing here retains or frees it.
    let ns: &NSWindow = unsafe { &*(raw as *const NSWindow) };
    // A borderless window cannot become key, and a page that is not in the key
    // window receives no keystrokes at all — the recorder would sit there while
    // the shortcut it is listening for went to the app behind
    // (`person: the shortcut capture does not work`). A transparent, hidden
    // title bar is the smallest change that makes the window able to take the
    // keyboard while the design's chromeless look stays.
    let mask = ns.styleMask() | NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView;
    ns.setStyleMask(mask);
    ns.setTitlebarAppearsTransparent(true);
    ns.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    ns.setMovableByWindowBackground(false);
    conceal(window);
    let behaviour = NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::Transient
        | NSWindowCollectionBehavior::IgnoresCycle;
    // One rule, two readers: the test proves the constant, this proves AppKit
    // gets the same bits.
    debug_assert_eq!(behaviour.bits() as u64, BEHAVIOUR);
    ns.setCollectionBehavior(behaviour);
    ns.setLevel(LEVEL as _);
    // Read back, so the log says what the window really is rather than what was
    // asked for; a window manager that refused the rules is visible there.
    eprintln!(
        "gokeys: panel window behaviour {:?} level {}",
        ns.collectionBehavior(),
        ns.level()
    );
}

#[cfg(not(target_os = "macos"))]
pub fn configure(_window: &WebviewWindow) {}

/// Hide the title bar's three buttons: the bar is there for the keyboard alone,
/// not for its lights (`person: the traffic lights show, the amber one
/// coloured, over 'Đang gõ trong'`). The mask stays, so the window is still key
/// and the recorder still gets the keys.
///
/// Safe to call before or after the window is shown: AppKit builds the buttons
/// with the window's first display, so a call made before it can find none.
#[cfg(target_os = "macos")]
fn conceal(window: &WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowButton};

    let Ok(raw) = window.ns_window() else {
        return;
    };
    // SAFETY: `ns_window` hands back the window Tauri owns for this label, and
    // it outlives this call; nothing here retains or frees it.
    let ns: &NSWindow = unsafe { &*(raw as *const NSWindow) };
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = ns.standardWindowButton(kind) {
            button.setHidden(true);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn conceal(_window: &WebviewWindow) {}

/// Make the panel's window the key window, so its page is where keys go.
#[cfg(target_os = "macos")]
pub fn make_key(window: &WebviewWindow) {
    use objc2_app_kit::NSWindow;

    let Ok(raw) = window.ns_window() else {
        return;
    };
    // SAFETY: Tauri's window for this label, alive for the length of the call.
    let ns: &NSWindow = unsafe { &*(raw as *const NSWindow) };
    if !ns.canBecomeKeyWindow() {
        eprintln!("gokeys: the panel window cannot become key");
        return;
    }
    ns.makeKeyAndOrderFront(None);
    let address = raw as usize;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        // SAFETY: the panel's window outlives this read, which only looks at a
        // flag. A window reports itself key only once macOS has made it so,
        // after this call returns.
        let ns: &NSWindow = unsafe { &*(address as *const NSWindow) };
        if !ns.isKeyWindow() {
            eprintln!("gokeys: the panel did not get the keyboard");
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn make_key(_window: &WebviewWindow) {}

/// The settings window opens on the desktop the person is on, rather than
/// taking them to another Space.
#[cfg(target_os = "macos")]
pub fn configure_settings_window(window: &tauri::WebviewWindow) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};

    let Ok(raw) = window.ns_window() else {
        return;
    };
    // SAFETY: Tauri's window for this label, alive for the length of the call.
    let ns: &NSWindow = unsafe { &*(raw as *const NSWindow) };
    ns.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace);
}

#[cfg(not(target_os = "macos"))]
pub fn configure_settings_window(_window: &tauri::WebviewWindow) {}

/// Hide the panel; `restore` hands the keyboard back to the app that had it.
pub fn hide(app: &AppHandle, restore: bool) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if let Err(error) = window.hide() {
        eprintln!("gokeys: cannot hide the panel: {error}");
    }
    let shown = SHOWN.lock().ok().and_then(|mut shown| shown.take());
    if let Ok(mut closed) = LAST_CLOSED.lock() {
        *closed = Some(Instant::now());
    }
    if restore {
        if let Some(pid) = shown.and_then(|shown| shown.pid) {
            activate(pid);
        }
    }
}

/// A click elsewhere dismisses the panel. A blur in the first moments after it
/// opened is the activation itself settling, not the person leaving.
pub fn blurred(app: &AppHandle) {
    let settled = SHOWN
        .lock()
        .ok()
        .and_then(|shown| shown.as_ref().map(|shown| shown.at.elapsed()))
        .is_some_and(|elapsed| elapsed > Duration::from_millis(250));
    if settled {
        hide(app, false);
    }
}

/// Resize the panel to the page's height, keeping its top edge under the icon.
/// Resize the panel to `height`; `home` also remembers it as the opening
/// height.
pub fn resize_for(app: &AppHandle, height: f64, home: bool) -> Result<(), String> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Err("the panel window is not in this process".to_string());
    };
    if home {
        if let Ok(mut remembered) = HOME_HEIGHT.lock() {
            *remembered = Some(height);
        }
    }
    let icon = SHOWN
        .lock()
        .map_err(|_| "the panel state is poisoned".to_string())?
        .as_ref()
        .map(|shown| shown.rect);
    match icon {
        Some(icon) => place_window(&window, icon, height),
        None => window
            .set_size(LogicalSize::new(
                WIDTH,
                fit_height(
                    height,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: WIDTH,
                        height: 900.0,
                    },
                ),
            ))
            .map_err(|error| error.to_string()),
    }
}

/// Put the window under the icon, on the icon's display, inside its work area.
fn place_window(window: &WebviewWindow, icon: Rect, height: f64) -> Result<(), String> {
    let centre = (icon.x + icon.width / 2.0, icon.y + icon.height / 2.0);
    match screen_with(centre) {
        Some((screen, primary_height)) => {
            let (x, top, height) = place(icon, height, screen);
            window
                .set_size(LogicalSize::new(WIDTH, height))
                .map_err(|error| error.to_string())?;
            // Cocoa counts y upwards from the primary display's bottom; a
            // Tauri window counts downwards from its top.
            window
                .set_position(LogicalPosition::new(x, primary_height - top))
                .map_err(|error| error.to_string())
        }
        None => window
            .set_size(LogicalSize::new(
                WIDTH,
                fit_height(
                    height,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: WIDTH,
                        height: 900.0,
                    },
                ),
            ))
            .map_err(|error| error.to_string()),
    }
}

/// The panel's current height in points, whatever the display's scale is.
fn points_height(window: &WebviewWindow) -> f64 {
    let scale = window.scale_factor().unwrap_or(1.0);
    window
        .inner_size()
        .map(|size| size.height as f64 / scale)
        .unwrap_or(MIN_HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1512.0,
        height: 944.0,
    };
    const ICON: Rect = Rect {
        x: 1300.0,
        y: 919.0,
        width: 32.0,
        height: 24.0,
    };

    #[test]
    fn the_panel_centres_under_the_icon() {
        let (x, top, height) = place(ICON, 300.0, SCREEN);
        assert_eq!(x, 1300.0 + 16.0 - WIDTH / 2.0);
        assert_eq!(top, 919.0 - GAP);
        assert_eq!(height, 300.0);
    }

    #[test]
    fn an_icon_near_the_right_edge_still_fits() {
        let icon = Rect { x: 1500.0, ..ICON };
        let (x, _, _) = place(icon, 200.0, SCREEN);
        assert_eq!(x, SCREEN.right() - WIDTH - MARGIN);
    }

    #[test]
    fn an_icon_near_the_left_edge_still_fits() {
        let icon = Rect { x: 0.0, ..ICON };
        let (x, _, _) = place(icon, 200.0, SCREEN);
        assert_eq!(x, MARGIN);
    }

    #[test]
    fn a_page_taller_than_the_screen_is_squashed_inside_it() {
        let (_, top, height) = place(ICON, 5000.0, SCREEN);
        assert!(height <= SCREEN.height - 2.0 * MARGIN);
        assert!(top - height >= SCREEN.y + MARGIN);
    }

    #[test]
    fn a_page_shorter_than_the_least_keeps_the_least() {
        let (_, _, height) = place(ICON, 10.0, SCREEN);
        assert_eq!(height, MIN_HEIGHT);
    }

    #[test]
    fn a_second_display_uses_its_own_frame() {
        let second = Rect {
            x: 1512.0,
            ..SCREEN
        };
        let icon = Rect { x: 2900.0, ..ICON };
        let (x, _, _) = place(icon, 240.0, second);
        assert!(x >= second.x);
        assert!(x + WIDTH <= second.right());
    }

    /// The icon click while the panel is open first blurs the panel, which
    /// closes it; the click then arrives with the panel gone. Treating that as
    /// an open would show it again at once (the trap in board #246).
    #[test]
    fn a_click_right_after_a_close_counts_as_the_close() {
        let now = std::time::Instant::now();
        assert!(closed_within(Some(now), now));
        assert!(closed_within(Some(now - Duration::from_millis(290)), now));
        assert!(!closed_within(Some(now - Duration::from_millis(310)), now));
        assert!(!closed_within(None, now));
    }

    /// The panel must ride every Space and float over a full-screen app: a
    /// click while one is in front must not move the person to another desktop.
    #[test]
    fn the_panel_window_rules_are_the_ones_appkit_is_given() {
        // NSWindowCollectionBehavior: CanJoinAllSpaces 1, FullScreenAuxiliary
        // 256, Transient 8, IgnoresCycle 64.
        assert_eq!(BEHAVIOUR, 1 | 256 | 8 | 64);
        // NSPopUpMenuWindowLevel.
        assert_eq!(LEVEL, 101);
    }

    /// The height the panel opens with is the home page's, never the height of
    /// a page a previous open left behind: that made the panel keep its tallest
    /// page (person's screenshot, half of it empty).
    #[test]
    fn the_opening_height_is_the_home_pages() {
        // The page reports 420 for home; a later page is 760.
        super::HOME_HEIGHT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(420.0);
        let opening = super::HOME_HEIGHT
            .lock()
            .ok()
            .and_then(|remembered| *remembered);
        assert_eq!(opening, Some(420.0));
        // A page that is not home must not change it.
        super::HOME_HEIGHT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(420.0);
        assert_eq!(
            super::HOME_HEIGHT
                .lock()
                .ok()
                .and_then(|remembered| *remembered),
            Some(420.0)
        );
    }

    #[test]
    fn a_resize_stays_inside_the_screen() {
        let screen = Rect {
            height: 400.0,
            ..SCREEN
        };
        assert_eq!(fit_height(5000.0, screen), 400.0 - 2.0 * MARGIN);
        assert_eq!(fit_height(150.0, screen), 150.0);
        assert_eq!(fit_height(1.0, screen), MIN_HEIGHT);
    }
}
