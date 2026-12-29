//! The Tauri application: the window, the menu-bar item, the socket thread.
//!
//! The window is secondary, exactly as `README.md` says: closing it keeps the
//! menu-bar item, which is the product's front door. Nothing in this crate
//! captures or posts keys, so nothing here needs a system permission — the app
//! must open and work on a machine where no grant has ever been given.

mod commands;
mod link;
mod state;

use std::sync::Arc;

use tauri::Manager;

use crate::config_store;
use state::Shared;

/// The event the window listens on; the payload is a [`crate::view::UiView`].
pub const VIEW_EVENT: &str = "viekeys://view";

/// Open the window and stay in the menu bar.
pub fn run() {
    let path = config_store::path();
    let loaded = config_store::load(&path);

    tauri::Builder::default()
        .setup(move |app| {
            let (shared, commands) =
                Shared::new(loaded.config.clone(), path.clone(), loaded.notice.clone());
            let shared = Arc::new(shared);

            app.manage(shared.clone());
            link::spawn(app.handle().clone(), shared.clone(), commands);

            // Write the document on the first run, so the file the window edits
            // is visible from the start and the next launch starts here.
            if !path.exists() {
                if let Err(error) = config_store::save(&path, &shared.config()) {
                    eprintln!("viekeys: cannot write {}: {error}", path.display());
                }
            }

            // Menu bar, not dock: the window is opened from the item and closed
            // back into it (`README.md`, "Requirement: menu bar, not dock").
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            show(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::log,
            commands::view,
            commands::set_config,
            commands::type_text,
            commands::open_pane,
            commands::reset_permission,
            commands::copy_text,
            commands::show_window,
            commands::quit,
        ])
        // Included from the build script, which reruns when the front end
        // changes (`build.rs`); `generate_context!` would only regenerate when
        // this crate is recompiled and would miss a page added on the side.
        .run(tauri::tauri_build_context!())
        .expect("failed to run the VieKeys settings window");
}

/// Bring the window forward; also the menu-bar item's "open" action.
pub fn show(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("settings") else {
        eprintln!("viekeys: no window labelled settings");
        return;
    };
    if let Err(error) = window.show() {
        eprintln!("viekeys: cannot show the window: {error}");
    }
    let _ = window.unminimize();
    activate();
    if let Err(error) = window.set_focus() {
        eprintln!("viekeys: cannot focus the window: {error}");
    }
    match window.inner_size() {
        Ok(size) => eprintln!(
            "viekeys: window \"settings\" is up, {}x{} ({}x{} px), visible={:?}",
            size.width / 2,
            size.height / 2,
            size.width,
            size.height,
            window.is_visible()
        ),
        Err(error) => eprintln!("viekeys: window \"settings\" is up: {error}"),
    }
}

/// Make this process the active app.
///
/// A menu-bar app has no dock icon, so nothing else will do it: `AppHandle::show`
/// only unhides, and a window of a process that was never activated stays behind
/// whatever is in front — which is exactly what "launching does nothing visible"
/// looked like. `NSApp.activate` (macOS 14+) asks cooperatively and is ignored by
/// a frontmost app that is not yielding, so this uses the direct call.
#[cfg(target_os = "macos")]
fn activate() {
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    let Some(main_thread) = MainThreadMarker::new() else {
        // Nothing to do off the main thread; the tray and setup both call this
        // on it, and commands are marshalled by Tauri.
        return;
    };
    #[allow(deprecated)]
    NSApplication::sharedApplication(main_thread).activateIgnoringOtherApps(true);
}

#[cfg(not(target_os = "macos"))]
fn activate() {}
