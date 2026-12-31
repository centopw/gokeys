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

use std::sync::Arc;

use tauri::Manager;

use crate::config_store;
use state::Shared;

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
            if let crate::Launch::Page(_) = launch {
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

    // A first run opens the guide; everyone else lands in Settings, where a
    // missing grant has its own notice and the guide one click away
    // (`Shared::setup_needed`).
    let start = if app.state::<Arc<Shared>>().setup_needed() {
        "setup.html"
    } else {
        "index.html"
    };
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
    Ok(window)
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
