//! The two native file panels: open a `.txt` macro export, save a converted
//! document.
//!
//! The window is an accessory app with no dock icon and no dialog plugin, and
//! these are the only two pickers it needs, so they are built directly on
//! `NSOpenPanel`/`NSSavePanel` (both already in the tree through `wry`/`tao`).
//! AppKit runs a modal panel on the main thread; the calling Tauri command is
//! not the main thread, so the panel is scheduled there and the command waits
//! for the answer.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use tauri::AppHandle;

/// How long a person may leave a panel open before the command gives up.
const PANEL_TIMEOUT: Duration = Duration::from_secs(600);

/// What the panel is for.
pub enum Panel {
    /// Pick a file to read.
    Open,
    /// Pick where to write; the string is the suggested file name.
    Save(String),
}

/// Run one panel on the main thread and wait for its answer.
pub fn run(app: &AppHandle, panel: Panel) -> Option<PathBuf> {
    let (sender, receiver) = mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        let _ = sender.send(show(panel));
    });
    receiver.recv_timeout(PANEL_TIMEOUT).ok().flatten()
}

#[cfg(target_os = "macos")]
fn show(panel: Panel) -> Option<PathBuf> {
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
    use objc2_foundation::{MainThreadMarker, NSString};

    let main = MainThreadMarker::new()?;
    match panel {
        Panel::Save(name) => {
            let panel = NSSavePanel::savePanel(main);
            panel.setNameFieldStringValue(&NSString::from_str(&name));
            panel.setTitle(Some(&NSString::from_str("Ghi kết quả chuyển mã")));
            if panel.runModal() != NSModalResponseOK {
                return None;
            }
            let url = panel.URL()?;
            url.path().map(|path| PathBuf::from(path.to_string()))
        }
        Panel::Open => {
            let panel = NSOpenPanel::openPanel(main);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setTitle(Some(&NSString::from_str("Nhập bảng gõ tắt (.txt)")));
            // No content-type filter: a `.txt` export can also arrive with no
            // extension or under a `.text` name, and the page validates what it
            // reads. The title names the expected file.
            if panel.runModal() != NSModalResponseOK {
                return None;
            }
            let url = panel.URL()?;
            url.path().map(|path| PathBuf::from(path.to_string()))
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn show(_panel: Panel) -> Option<PathBuf> {
    None
}
