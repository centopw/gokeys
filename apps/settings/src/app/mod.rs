//! The Tauri application: the window and the socket thread. And nothing else.
//!
//! **The app owns no status item.** There is exactly one menu-bar item per
//! session and it belongs to `gokeysd` (it is the thing that must stay up
//! while the window is closed, and its "Settings" action runs the window binary
//! beside it). A second item from this process would be a duplicate with no
//! distinct meaning, so this crate must not build one — not a
//! `TrayIconBuilder`, not a custom `NSStatusItem`, not an icon or title for
//! either. That is why `tray-icon` is not a feature of this crate's Tauri
//! dependency.
//!
//! Nothing here captures or posts keys, so nothing here needs a system
//! permission: the app must open and work on a machine where no grant has ever
//! been given.

mod commands;
mod guide;
mod link;
mod panel;
mod picker;
mod single;
mod state;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use tauri::{Listener, Manager};

use crate::config_store;
use state::Shared;

/// Whether the process was started to show its window, for the one build of it
/// a launch gets: `--background` (the listener behind a menu-bar click) never
/// is, so a hidden launch can never take the person to the guide. Consumed by
/// [`build_window`], so the permission step is decided once per launch.
static LAUNCHED_WITH_WINDOW: AtomicBool = AtomicBool::new(false);

/// The launch, while its window waits for the daemon's first answer: a cold
/// start builds the window before the daemon it starts is listening, so the page
/// was chosen without an answer and one answer may still decide it
/// ([`guide::Pending`]).
static PENDING: Mutex<guide::Pending> = Mutex::new(guide::Pending::settled());

/// The event the window listens on; the payload is a [`crate::view::UiView`].
pub const VIEW_EVENT: &str = "gokeys://view";

/// Open the window or the panel and stay in the menu bar.
pub fn run(launch: crate::Launch) {
    // `--background` asks for nothing: it exists to be the listener the next
    // click finds, with no window on screen.
    let request = match &launch {
        crate::Launch::Page(page) => Some(single::Request::Show { page: page.clone() }),
        crate::Launch::Background => None,
    };
    // The socket lives in the state directory; on a Mac that has never run the
    // product it does not exist yet, and a window that exits because of that is
    // a window that silently did not open.
    let state = gokeys_daemon::config_file::state_dir();
    if let Err(error) = std::fs::create_dir_all(&state) {
        eprintln!("gokeys: cannot make {}: {error}", state.display());
    }
    // One window process at a time (`single.rs`): a launch while it is open
    // asks it for the same thing and ends here, before any window is built.
    match single::claim(&state.join("window.sock"), request.as_ref()) {
        single::Claim::First { listener, lock } => run_window(listener, lock, launch),
        single::Claim::HandedOver => {}
    }
}

fn run_window(
    listener: single::Listen,
    lock: gokeys_daemon::server::DaemonLock,
    launch: crate::Launch,
) {
    // Held for the life of the process: while this binding is alive no second
    // launch can become the window, and the kernel releases the lock when the
    // process ends however it ends (`single.rs`).
    let held = lock;
    let page = match &launch {
        crate::Launch::Page(page) => page.clone(),
        crate::Launch::Background => String::new(),
    };
    // A window launch starts the engine if nothing is; a background launch was
    // itself started by the engine, so starting another copy is noise.
    let starts_engine = matches!(launch, crate::Launch::Page(_));
    // The window this launch opens is the only one a missing grant may take
    // over (see `LAUNCHED_WITH_WINDOW`); a launch that opens none — the
    // listener started at login or by a menu-bar click — leaves the flag alone.
    LAUNCHED_WITH_WINDOW.store(starts_engine, Ordering::Release);
    let path = config_store::path();
    let loaded = config_store::load(&path);

    let app = tauri::Builder::default()
        .setup(move |app| {
            let (shared, commands) = Shared::new(
                loaded.config.clone(),
                path.clone(),
                link::socket_path(),
                loaded.notice.clone(),
                page.clone(),
            );
            let shared = Arc::new(shared);

            app.manage(shared.clone());
            link::spawn(
                app.handle().clone(),
                shared.clone(),
                commands,
                listener,
                starts_engine,
            );

            // Write the document on the first run, so the file the window edits
            // is visible from the start and the next launch starts here. The
            // guide this first run owes is recorded first, or that write would
            // itself make the next launch look like an existing person's.
            if !path.exists() {
                shared.mark_setup_pending();
                if let Err(error) = config_store::save(&path, &shared.config()) {
                    eprintln!("gokeys: cannot write {}: {error}", path.display());
                }
            }

            // No dock icon: the product is the daemon's menu-bar item, and this
            // process only exists to show the window it opens.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            // Before the window is built: a cold start's daemon answers moments
            // after the window opens, through this very event, and that answer
            // is the one the launch may still act on (`settle_launch`).
            let handle = app.handle().clone();
            app.listen(VIEW_EVENT, move |event| settle_launch(&handle, &event));
            if starts_engine {
                show(app.handle());
            }
            Ok(())
        })
        // Closing a window hides it; the process stays ready so the next
        // click on the menu-bar icon is instant, and it quits when the engine
        // does (`link.rs`). The way back to the window is the icon's "Mọi cài
        // đặt", and to the panel a left click on the icon.
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if window.label() == panel::LABEL {
                    panel::hide(window.app_handle(), false);
                    return;
                }
                if let Err(error) = window.hide() {
                    eprintln!("gokeys: cannot hide the window: {error}");
                }
                // With no engine and no panel behind it, a hidden window is a
                // process with no way back: that one closes.
                let shared = window.app_handle().state::<Arc<Shared>>().inner().clone();
                if !shared.stays_after_close() {
                    window.app_handle().exit(0);
                }
            }
            // A click anywhere else dismisses the panel, the way every
            // menu-bar panel on this system does. The app the person went to
            // already has the keyboard; nothing is activated back.
            tauri::WindowEvent::Focused(false) if window.label() == panel::LABEL => {
                panel::blurred(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::log,
            commands::view,
            commands::set_config,
            commands::type_text,
            commands::convert_text,
            commands::macros,
            commands::set_macros,
            commands::set_macro,
            commands::remove_macro,
            commands::learned,
            commands::forget_learned,
            commands::clear_learned,
            commands::apps,
            commands::set_app,
            commands::remove_app,
            commands::installed_apps,
            commands::read_text_file,
            commands::import_macros,
            commands::export_macros,
            commands::clipboard_convert,
            commands::clipboard_read,
            commands::clipboard_write,
            commands::save_text,
            commands::open_repo,
            commands::reset_config,
            commands::retry_daemon,
            commands::hold_hotkeys,
            commands::set_visible,
            commands::open_pane,
            commands::reset_permission,
            commands::resize_panel,
            commands::hide_panel,
            commands::open_settings,
            commands::finish_setup,
            commands::open_setup,
            commands::leave_setup,
            commands::open_link,
            commands::quit_gokeys,
            commands::quit_predecessor,
            guide::guide_open,
            guide::guide_close,
            guide::guide_back,
            guide::guide_drag,
            guide::guide_state,
        ])
        // Included from the build script, which reruns when the front end
        // changes (`build.rs`); `generate_context!` would only regenerate when
        // this crate is recompiled and would miss a page added on the side.
        .build(tauri::tauri_build_context!())
        .expect("failed to build the goKeys settings window");
    let code = app.run_return(|app, event| {
        // A LaunchServices reopen (`open -a`) still lands here when nothing
        // else has claimed the window; an accessory app has nothing else that
        // brings it forward.
        if let tauri::RunEvent::Reopen { .. } = event {
            show(app);
        }
    });
    // The lock file stays: the kernel lock on it is released here, when this
    // process ends and the handle drops. Deleting the file would let a launch
    // create a new one while another still thinks it holds the old.
    drop(held);
    std::process::exit(code);
}

/// Bring the window forward: at launch, on a reopen, and when a second launch
/// hands the request over (`single.rs`).
pub fn show(app: &tauri::AppHandle) {
    // The window is built here, not at startup: a launch for the panel must not
    // pay for a second webview it will never show, and a page launch builds it
    // before the first paint either way.
    let window = match app.get_webview_window("settings") {
        Some(window) => window,
        None => match build_window(app) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("gokeys: cannot open the window: {error}");
                return;
            }
        },
    };
    // Before it is shown: a window that appears on a display the person is not
    // looking at reads as "opening does nothing" (see `place_window`).
    place_window(app, &window);
    if let Err(error) = window.show() {
        eprintln!("gokeys: cannot show the window: {error}");
    }
    let _ = window.unminimize();
    activate();
    if let Err(error) = window.set_focus() {
        eprintln!("gokeys: cannot focus the window: {error}");
    }
    match window.inner_size() {
        Ok(size) => eprintln!(
            "gokeys: window \"settings\" is up, {}x{} ({}x{} px), visible={:?}",
            size.width / 2,
            size.height / 2,
            size.width,
            size.height,
            window.is_visible()
        ),
        Err(error) => eprintln!("gokeys: window \"settings\" is up: {error}"),
    }
}

/// The window's own configuration, built on demand.
///
/// `tauri.conf.json` starts no windows: the panel's window is the only one the
/// process needs before it is asked for, and a settings webview loaded behind a
/// panel click would stall the click for seconds.
fn build_window(app: &tauri::AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    let shared = app.state::<Arc<Shared>>();
    // The permission is asked for exactly when this is the launch's own window:
    // a later open (a menu click, a reopen) must show what it asked for, and the
    // flag is gone after the first build.
    let launch_window = LAUNCHED_WITH_WINDOW.swap(false, Ordering::AcqRel);
    // Armed before anything is read. `link.rs` publishes a view only when it
    // changed, so an answer that lands between the reads below and an arming
    // after them would reach a settled launch and never come again. Armed first,
    // it finds this launch waiting — or, while the window is still being built,
    // nothing at all, and the one re-check after `build` below catches that.
    *pending() = if launch_window {
        guide::Pending::waiting()
    } else {
        guide::Pending::settled()
    };
    let permission = if launch_window {
        // A cold start's daemon may answer between the socket request and this
        // build — and right after an update launchd is restarting it, so the
        // first answers may be connection errors for a few seconds. The answer
        // `link.rs` stored decides the page here rather than being waited for.
        launch_permission().or_else(|| {
            let daemon = shared.view().daemon;
            daemon.connected.then_some(daemon.permission)
        })
    } else {
        None
    };
    let owed = shared.setup_needed();
    let start = guide::start(owed, permission);
    // The read decided, no guide is owed, or this is not the launch's own
    // window: settled now, and nothing later moves it. Only a launch that got no
    // answer from either path keeps waiting, on Settings.
    let waiting = launch_window && permission.is_none() && !owed;
    if !waiting {
        *pending() = guide::Pending::settled();
    }
    let builder = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App(start.into()))
        .title("")
        .inner_size(crate::place::WIDTH, crate::place::HEIGHT)
        .min_inner_size(crate::place::MIN_WIDTH, crate::place::MIN_HEIGHT)
        .resizable(true)
        .visible(false);
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    let window = builder.build()?;
    panel::configure_settings_window(&window);
    // The answer can land while the webview is being built: an event that
    // arrives before this window exists is not an answer anyone can act on
    // (`settle` returns), and `link.rs` emits only on a change, so it would
    // never come again. With the window in hand, the stored answer is tried
    // once here, subject to the same wait and the same at-most-once flag.
    if pending().is_waiting() {
        let daemon = shared.view().daemon;
        settle(app, daemon.connected, daemon.permission);
    }
    Ok(window)
}

/// The one lock on [`PENDING`], poisoned or not: a panic elsewhere must not stop
/// a launch from settling.
fn pending() -> MutexGuard<'static, guide::Pending> {
    match PENDING.lock() {
        Ok(pending) => pending,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// The daemon's half of the view event `link.rs` publishes: everything the
/// launch's first-answer check reads.
#[derive(serde::Deserialize)]
struct Answer {
    daemon: AnswerDaemon,
}

/// The [`crate::view::DaemonView`] fields the check reads.
#[derive(serde::Deserialize)]
struct AnswerDaemon {
    connected: bool,
    permission: String,
}

/// Read an answer out of a view event's payload.
fn answer_of(payload: &str) -> Option<Answer> {
    match serde_json::from_str(payload) {
        Ok(answer) => Some(answer),
        Err(error) => {
            eprintln!("gokeys: cannot read the view event: {error}");
            None
        }
    }
}

/// Act on the first answer the daemon gives a launch that was waiting for one.
///
/// The answer arrives as the window event `link.rs` publishes after a poll, so
/// its payload is read rather than asked for again. A window told that the
/// daemon is not there yet has not been answered and keeps waiting; the first
/// answer that is an answer settles the launch — and, when the grant it names is
/// missing and the window is still where the launch put it, opens the permission
/// step over it, once.
fn settle_launch(app: &tauri::AppHandle, event: &tauri::Event) {
    if !pending().is_waiting() {
        return;
    }
    let Some(answer) = answer_of(event.payload()) else {
        return;
    };
    settle(app, answer.daemon.connected, &answer.daemon.permission);
}

/// Act on one answer from the daemon, when the launch was waiting for it.
///
/// Nothing answered yet — the daemon is not there, as it is for the few seconds
/// launchd spends restarting it after an update — is not an answer and keeps the
/// wait. The answer that does come settles the launch, and, when the grant it
/// names is missing while the window is still where the launch put it, opens the
/// permission step over it, once.
fn settle(app: &tauri::AppHandle, connected: bool, permission: &str) {
    if !connected {
        return;
    }
    let Some(window) = app.get_webview_window("settings") else {
        return;
    };
    let Ok(url) = window.url() else {
        return;
    };
    // The one decision, with the lock taken and released here: the navigation
    // below must not run under it.
    let go = pending().answer(guide::on_settings(url.path()), permission);
    if !go {
        return;
    }
    // The page Settings offers, with `again=1`, so its last page comes back to
    // the window behind it rather than ending a first run that already ended.
    match url.join(guide::ACCESS_PAGE) {
        Ok(page) => {
            if let Err(error) = window.navigate(page) {
                eprintln!("gokeys: cannot open the permission step: {error}");
            }
        }
        Err(error) => eprintln!("gokeys: cannot address the permission step: {error}"),
    }
}

/// What the daemon answers about the permission right now, if anything does.
///
/// One status request, once per launch: the daemon is already running in the
/// case this is for (a grant that went stale with an update, while the engine
/// itself keeps running). A cold start, where this launch is what starts the
/// daemon, answers nothing here; the window opens Settings and the launch waits
/// for the daemon's first real answer (`settle_launch`).
fn launch_permission() -> Option<&'static str> {
    use gokeys_daemon::ipc::{Request, Response};

    match link::request(&link::socket_path(), &Request::Status) {
        Ok(Response::Status(status)) => Some(status.permission.code()),
        Ok(other) => {
            eprintln!("gokeys: the daemon answered a status request with {other:?}");
            None
        }
        // Nobody listening: `unknown`, never a guess about a grant.
        Err(_) => None,
    }
}

/// Put the window on the display under the mouse pointer.
///
/// The menu-bar item that opens this window is under that pointer, so that is
/// the display the person is looking at. The window is centred in its work area
/// and shrunk to fit a display smaller than the design size (never below the
/// minimum); a window already on that display keeps the place the person gave
/// it. Each display's own scale factor sizes the window, so a 2× display gets a
/// 2× window rather than a quarter of one. The arithmetic is in [`crate::place`].
fn place_window(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    use tauri::{PhysicalPosition, PhysicalSize};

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
    let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) else {
        return;
    };
    let current = crate::place::Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let Some(place) = crate::place::placement(current, work, monitor.scale_factor()) else {
        return; // already on the display with the pointer
    };
    // `set_size` sizes the content and the place is the window's frame, so the
    // frame the window reports now is what the content has to give up.
    let inner = window.inner_size().unwrap_or(size);
    let frame = (
        size.width.saturating_sub(inner.width),
        size.height.saturating_sub(inner.height),
    );
    let content = PhysicalSize::new(
        place.width.saturating_sub(frame.0).max(1),
        place.height.saturating_sub(frame.1).max(1),
    );
    if let Err(error) = window.set_size(content) {
        eprintln!("gokeys: cannot resize the window to fit: {error}");
    }
    if let Err(error) = window.set_position(PhysicalPosition::new(place.x, place.y)) {
        eprintln!("gokeys: cannot move the window to the pointer's display: {error}");
    }
}

/// Make this process the active app.
///
/// An accessory app has no dock icon, so nothing else will do it: `AppHandle::show`
/// only unhides, and a window of a process that was never activated stays behind
/// whatever is in front — which is exactly what "launching does nothing visible"
/// looked like. `NSApp.activate` (macOS 14+) asks cooperatively and is ignored by
/// a frontmost app that is not yielding, so this uses the direct call.
#[cfg(target_os = "macos")]
pub(crate) fn activate() {
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    let Some(main_thread) = MainThreadMarker::new() else {
        // Nothing to do off the main thread; setup and the reopen handler both
        // run on it, and commands are marshalled by Tauri.
        return;
    };
    #[allow(deprecated)]
    NSApplication::sharedApplication(main_thread).activateIgnoringOtherApps(true);
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn activate() {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cold start's one chance reads two fields out of the view event. A
    /// rename on either side would leave the window on Settings and never show
    /// the missing grant, so the names are pinned to a real render rather than a
    /// hand-written payload.
    #[test]
    fn the_view_event_carries_the_daemon_answer_it_is_read_for() {
        let view = crate::view::UiView::new(
            gokeys_core::Config::default(),
            crate::view::DaemonView::offline(),
            String::new(),
            None,
            String::new(),
            1,
        );
        let json = serde_json::to_string(&view).expect("a render serializes");
        let answer = answer_of(&json).expect("the daemon's answer is readable");
        // A daemon that has not answered: the launch goes on waiting.
        assert!(!answer.daemon.connected);
        // The key `guide::Pending` reads, spelled as `view.rs` spells it.
        assert_eq!(answer.daemon.permission, "unknown");
    }
}
