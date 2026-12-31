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

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::state::Shared;

/// The banner's window label. Not in `tauri.conf.json`: it is only built when
/// the person asks for the guide, and a webview loaded behind every launch
/// would cost a stall nobody asked for.
pub const LABEL: &str = "guide";

/// The banner's size in points: one row, the 62 pt icon and this border.
pub const WIDTH: f64 = 520.0;
pub const HEIGHT: f64 = 96.0;

/// How far the banner keeps from the bottom edge of the display's work area.
pub const MARGIN: f64 = 24.0;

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
/// `Partial` is the daemon saying Accessibility is granted and Input Monitoring
/// is not — the one state that asks for the second grant. Everything that is
/// not a grant (missing, a stale entry, a revocation, or no daemon at all)
/// starts at the Accessibility list, which is the only list goKeys needs first.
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
}

/// The report for a permission code.
pub fn report(permission: &'static str, bundle: Option<&Path>) -> Report {
    Report {
        permission,
        step: step(permission).code(),
        pane: pane(permission),
        bundle: bundle
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        installed: bundle.is_some(),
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

/// Where the banner sits: centred along the bottom of the display's work area,
/// [`MARGIN`] above its edge, in physical pixels.
///
/// A fixed spot, not a window-relative one: the window the person is about to
/// work in belongs to System Settings, and reading it would need exactly the
/// grant this banner is about.
pub fn spot(work: crate::place::Rect, scale: f64) -> (i32, i32) {
    let width = (WIDTH * scale).round() as i32;
    let height = (HEIGHT * scale).round() as i32;
    let margin = (MARGIN * scale).round() as i32;
    let x = work.x + ((work.width as i32 - width) / 2).max(0);
    let y = work.y + (work.height as i32 - height - margin).max(0);
    (x, y)
}

/// The banner's window, built once and kept hidden between uses.
fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("guide.html".into()))
        .title("goKeys")
        .inner_size(WIDTH, HEIGHT)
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

/// Put the banner on the display under the pointer, where the person is
/// looking when they press the guide.
fn place(app: &AppHandle, window: &WebviewWindow) {
    let Ok(cursor) = app.cursor_position() else {
        return;
    };
    let Ok(Some(monitor)) = app.monitor_from_point(cursor.x, cursor.y) else {
        return;
    };
    let area = monitor.work_area();
    let work = crate::place::Rect {
        x: area.position.x,
        y: area.position.y,
        width: area.size.width,
        height: area.size.height,
    };
    let (x, y) = spot(work, monitor.scale_factor());
    if let Err(error) = window.set_position(tauri::PhysicalPosition::new(x, y)) {
        eprintln!("gokeys: cannot place the guide banner: {error}");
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
    // was built, and the banner must appear where they are looking.
    place(&app, &window);
    window
        .show()
        .map_err(|error| format!("cannot show the guide banner: {error}"))?;
    Ok(report(permission, bundle.as_deref()))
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
fn hide(app: &AppHandle) {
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
    report(permission, bundle.as_deref())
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
        assert_eq!(report("granted", None).step, "back");
    }

    #[test]
    fn partial_asks_for_input_monitoring_and_nothing_else_does() {
        // The daemon says "partial" only when Accessibility is granted and
        // Input Monitoring is not (`gokeys_macos::PermissionReport`), which is
        // the one state that asks for the second pane.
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

    #[test]
    fn the_banner_sits_centred_above_the_bottom_edge() {
        // A 2× display's work area is its points doubled: 1512×944 pt is
        // 3024×1888 px.
        let work = crate::place::Rect {
            x: 0,
            y: 0,
            width: 3024,
            height: 1888,
        };
        // The window is 520×96 points, so 1040×192 pixels, and 24 points of
        // margin is 48 pixels.
        assert_eq!(spot(work, 2.0), (992, 1648));
        // A display narrower than the banner never puts it off the left edge.
        let narrow = crate::place::Rect {
            x: 100,
            y: -50,
            width: 300,
            height: 40,
        };
        assert_eq!(spot(narrow, 1.0), (100, -50));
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

    #[test]
    fn a_report_carries_the_bundle_only_when_there_is_one() {
        let bundle = Path::new("/Applications/goKeys.app");
        let installed = report("missing", Some(bundle));
        assert!(installed.installed);
        assert_eq!(installed.bundle, "/Applications/goKeys.app");
        let missing = report("missing", None);
        assert!(!missing.installed);
        assert_eq!(missing.bundle, "");
    }
}
