//! The commands the window calls.
//!
//! Nothing here captures keys or asks for a permission: the window edits a
//! document, runs the engine in-process for its typing test, and shells out to
//! `open` (and `pbcopy`) when the person asks for System Settings.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gokeys_daemon::ipc::{LearnedWord, Request, Response};
use serde::Serialize;
use tauri::Manager as _;
use tauri::State;

use super::picker;
use super::state::Shared;
use crate::store::{self, AppRow, MacroRow};
use crate::typing::{self, Typed};
use crate::view::UiView;

/// The installed bundle. One bundle holds both the window and the daemon
/// (`scripts/install-macos.sh`), and TCC keys a grant to the bundle, so
/// there is one id to name and not two.
const APP_BUNDLE: &str = "com.centopw.gokeys";

/// Diagnostics from the window's own script, so a failing front end says so in
/// the terminal instead of only in a webview console nobody has open.
#[tauri::command]
pub fn log(message: String) {
    eprintln!("gokeys: ui: {message}");
}

/// The whole render: config, daemon, where the config lives.
#[tauri::command]
pub fn view(state: State<'_, Arc<Shared>>) -> UiView {
    state.view()
}

/// Save the person's change: `patch` holds only the fields they touched, and it
/// is applied to the newest config (see [`Shared::apply_patch`]) — never to the
/// window's copy, which a change made elsewhere can have outrun.
///
/// On its own thread: the save asks the daemon for that newest config, and the
/// window must keep drawing while it does.
#[tauri::command(async)]
pub fn set_config(
    state: State<'_, Arc<Shared>>,
    patch: serde_json::Value,
) -> Result<UiView, String> {
    state.apply_patch(patch)
}

/// The typing test: replay the composer's raw keys through a real engine.
#[tauri::command]
pub fn type_text(state: State<'_, Arc<Shared>>, text: String) -> Typed {
    typing::replay(&state.config(), &text)
}

/// One conversion through `gokeys_core::convert`, for the Chuyển mã page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Converted {
    /// The output text.
    pub text: String,
    /// Characters the conversion changed.
    pub changed: usize,
    /// Characters in the input.
    pub characters: usize,
    /// Words in the input.
    pub words: usize,
    /// Microseconds the conversion took.
    pub micros: u128,
}

/// Convert `text` between charsets, with the page's case and mark options.
#[tauri::command]
pub fn convert_text(
    text: String,
    from: String,
    to: String,
    case: String,
    remove_marks: bool,
    alert_when_done: bool,
) -> Converted {
    convert_with(&text, &from, &to, &case, remove_marks, alert_when_done)
}

/// The conversion itself, so a test can call it without Tauri.
fn convert_with(
    text: &str,
    from: &str,
    to: &str,
    case: &str,
    remove_marks: bool,
    alert_when_done: bool,
) -> Converted {
    let options = gokeys_core::ConvertOptions {
        from: encoding_of(from).unwrap_or_default(),
        to: encoding_of(to).unwrap_or_default(),
        case: case_of(case),
        remove_marks,
        alert_when_done,
    };
    let started = std::time::Instant::now();
    let output = gokeys_core::convert(text, &options);
    Converted {
        changed: text
            .chars()
            .zip(output.chars())
            .filter(|(before, after)| before != after)
            .count(),
        characters: text.chars().count(),
        words: text.split_whitespace().count(),
        micros: started.elapsed().as_micros(),
        text: output,
    }
}

fn encoding_of(key: &str) -> Option<gokeys_core::Encoding> {
    gokeys_core::Encoding::ALL
        .into_iter()
        .find(|encoding| serde_name(*encoding) == key)
}

fn case_of(key: &str) -> gokeys_core::CaseChange {
    use gokeys_core::CaseChange;
    match key {
        "upper" => CaseChange::Upper,
        "lower" => CaseChange::Lower,
        "first_letter" => CaseChange::FirstLetter,
        "each_word" => CaseChange::EachWord,
        _ => CaseChange::None,
    }
}

/// Ask the running engine; `None` when nothing answers the socket.
fn ask(socket: &std::path::Path, request: &Request) -> Option<Response> {
    super::link::request(socket, request).ok()
}

/// A failure as the person reads it.
///
/// The engine's own refusals are English sentences meant for a log; the two a
/// person can reach through a button get a sentence of their own, and anything
/// unknown keeps its text rather than becoming "something went wrong".
fn refusal(answer: Response) -> String {
    let Response::Error(error) = answer else {
        return format!("the engine answered {answer:?}");
    };
    let gokeys_daemon::ipc::IpcError::Rejected(text) = &error else {
        return format!("{error:?}");
    };
    let text = text.trim();
    if text.contains("no VieKeys engine is running") {
        "VieKeys không còn chạy.".to_string()
    } else if text.contains("no OpenKey") {
        "OpenKey không chạy nữa.".to_string()
    } else if text.contains("never records goKeys itself") {
        "Không đặt riêng cho goKeys được: cửa sổ này không phải ứng dụng đang gõ.".to_string()
    } else {
        text.to_string()
    }
}

fn serde_name<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value).expect("a setting value serializes") {
        serde_json::Value::String(text) => text,
        other => panic!("a setting value is a string, not {other}"),
    }
}

/// Convert the clipboard in place, for "Chuyển mã clipboard".
#[tauri::command]
pub fn clipboard_convert() -> Result<Converted, String> {
    let text = clipboard_read()?;
    if text.is_empty() {
        return Err("clipboard is empty".to_string());
    }
    let config = crate::config_store::load(&crate::config_store::path()).config;
    let out = convert_with(
        &text,
        &serde_name(config.convert.from),
        &serde_name(config.convert.to),
        &serde_name(config.convert.case),
        config.convert.remove_marks,
        config.convert.alert_when_done,
    );
    clipboard_write(out.text.clone())?;
    Ok(out)
}

/// The macro table, for the Gõ tắt page.
#[tauri::command]
pub fn macros() -> Vec<MacroRow> {
    read_macros(&super::link::socket_path(), &store::dir())
}

/// Replace the macro table with the rows the page sent (an import).
#[tauri::command]
pub fn set_macros(rows: Vec<MacroRow>) -> Result<Vec<MacroRow>, String> {
    let table = gokeys_core::MacroTable::from_entries(rows.iter().filter_map(store::row_macro));
    match super::link::request(&super::link::socket_path(), &Request::SetMacros(table)) {
        Ok(Response::Macros(table)) => Ok(store::macro_rows(&table)),
        Ok(other) => Err(refusal(other)),
        Err(_) => {
            store::set_macros(&rows).map_err(|error| error.to_string())?;
            Ok(store::macros())
        }
    }
}

/// Add or replace one shortcut: the engine applies it at once, and the answer
/// is the table to draw. The files are written only when no engine answers.
#[tauri::command]
pub fn set_macro(row: MacroRow) -> Result<Vec<MacroRow>, String> {
    write_macro(&super::link::socket_path(), &store::dir(), &row)
}

/// Forget one shortcut.
#[tauri::command]
pub fn remove_macro(key: String) -> Result<Vec<MacroRow>, String> {
    drop_macro(&super::link::socket_path(), &store::dir(), &key)
}

/// The words smart typing remembers, or `None` when no engine answers: the daemon is
/// the only one that reads or writes that file.
#[tauri::command]
pub fn learned() -> Option<Vec<LearnedWord>> {
    match ask(&super::link::socket_path(), &Request::GetLearned) {
        Some(Response::Learned(words)) => Some(words),
        _ => None,
    }
}

/// Forget one of them. Answers the rest.
#[tauri::command]
pub fn forget_learned(text: String) -> Result<Vec<LearnedWord>, String> {
    change_learned(&Request::ForgetLearned(text))
}

/// Forget them all, the file included.
#[tauri::command]
pub fn clear_learned() -> Result<Vec<LearnedWord>, String> {
    change_learned(&Request::ClearLearned)
}

fn change_learned(request: &Request) -> Result<Vec<LearnedWord>, String> {
    match super::link::request(&super::link::socket_path(), request) {
        Ok(Response::Learned(words)) => Ok(words),
        Ok(other) => Err(refusal(other)),
        Err(error) => Err(error.to_string()),
    }
}

/// The per-app table, for the Ứng dụng page.
#[tauri::command]
pub fn apps() -> Vec<AppRow> {
    read_apps(&super::link::socket_path(), &store::dir())
}

/// Store one app's row: the engine switches the next time that app comes
/// forward, so the person sees the change without restarting anything.
#[tauri::command]
pub fn set_app(row: AppRow) -> Result<Vec<AppRow>, String> {
    write_app(&super::link::socket_path(), &store::dir(), &row)
}

/// Forget one app.
#[tauri::command]
pub fn remove_app(id: String) -> Result<Vec<AppRow>, String> {
    drop_app(&super::link::socket_path(), &store::dir(), &id)
}

fn read_macros(socket: &std::path::Path, dir: &std::path::Path) -> Vec<MacroRow> {
    match ask(socket, &Request::GetMacros) {
        Some(Response::Macros(table)) => store::macro_rows(&table),
        _ => store::macros_in(dir),
    }
}

fn write_macro(
    socket: &std::path::Path,
    dir: &std::path::Path,
    row: &MacroRow,
) -> Result<Vec<MacroRow>, String> {
    let Some(entry) = store::row_macro(row) else {
        return Ok(store::macros_in(dir));
    };
    match super::link::request(socket, &Request::SetMacro(entry)) {
        Ok(Response::Macros(table)) => Ok(store::macro_rows(&table)),
        Ok(other) => Err(refusal(other)),
        Err(_) => {
            store::set_macro_in(dir, row).map_err(|error| error.to_string())?;
            Ok(store::macros_in(dir))
        }
    }
}

fn drop_macro(
    socket: &std::path::Path,
    dir: &std::path::Path,
    key: &str,
) -> Result<Vec<MacroRow>, String> {
    let key = key.trim().to_lowercase();
    match super::link::request(socket, &Request::RemoveMacro(key.clone())) {
        Ok(Response::Macros(table)) => Ok(store::macro_rows(&table)),
        Ok(other) => Err(refusal(other)),
        Err(_) => {
            store::remove_macro_in(dir, key.as_str()).map_err(|error| error.to_string())?;
            Ok(store::macros_in(dir))
        }
    }
}

fn read_apps(socket: &std::path::Path, dir: &std::path::Path) -> Vec<AppRow> {
    match ask(socket, &Request::GetApps) {
        Some(Response::Apps(table)) => store::app_rows(&table),
        _ => store::apps_in(dir),
    }
}

fn write_app(
    socket: &std::path::Path,
    dir: &std::path::Path,
    row: &AppRow,
) -> Result<Vec<AppRow>, String> {
    let app = gokeys_core::AppId::new(row.id.trim().to_string());
    let entry = gokeys_daemon::apps::AppEntry {
        language: store::language_of(&row.language),
        encoding: store::encoding_of(&row.encoding),
        excluded: row.excluded,
    };
    match super::link::request(socket, &Request::SetApp { app, entry }) {
        Ok(Response::Apps(table)) => Ok(store::app_rows(&table)),
        Ok(other) => Err(refusal(other)),
        Err(_) => {
            store::set_app_in(dir, row).map_err(|error| error.to_string())?;
            Ok(store::apps_in(dir))
        }
    }
}

fn drop_app(
    socket: &std::path::Path,
    dir: &std::path::Path,
    id: &str,
) -> Result<Vec<AppRow>, String> {
    let app = gokeys_core::AppId::new(id.trim().to_string());
    match super::link::request(socket, &Request::RemoveApp(app)) {
        Ok(Response::Apps(table)) => Ok(store::app_rows(&table)),
        Ok(other) => Err(refusal(other)),
        Err(_) => {
            store::remove_app_in(dir, id).map_err(|error| error.to_string())?;
            Ok(store::apps_in(dir))
        }
    }
}

/// The app bundles installed on this Mac, for "Thêm ứng dụng…".
#[tauri::command]
pub fn installed_apps() -> Vec<AppRow> {
    store::installed_apps()
}

/// Export the macro table as the legacy `.txt` file.
#[tauri::command]
pub fn export_macros(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let rows = store::macros();
    let text = store::macros_to_text(&rows);
    let Some(path) = picker::run(&app, picker::Panel::Save("gokeys-go-tat.txt".to_string())) else {
        return Ok(None);
    };
    std::fs::write(&path, text)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(Some(path.display().to_string()))
}

/// Import a `.txt` macro export: the rows it holds, ready to merge or replace.
#[tauri::command]
pub fn import_macros(app: tauri::AppHandle) -> Result<Option<Vec<MacroRow>>, String> {
    let Some(text) = read_text_file(app)? else {
        return Ok(None);
    };
    let rows = store::macros_from_text(&text);
    if rows.is_empty() {
        return Err("the file holds no macro".to_string());
    }
    Ok(Some(rows))
}

/// Read a `.txt` macro export the person picked; `None` when they cancelled.
#[tauri::command]
pub fn read_text_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let Some(path) = picker::run(&app, picker::Panel::Open) else {
        return Ok(None);
    };
    std::fs::read_to_string(&path)
        .map(Some)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

/// The clipboard's plain text, for "Dán từ clipboard".
#[tauri::command]
pub fn clipboard_read() -> Result<String, String> {
    let output = Command::new("pbpaste")
        .output()
        .map_err(|error| format!("cannot run pbpaste: {error}"))?;
    if !output.status.success() {
        return Err(format!("pbpaste exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Replace the clipboard's plain text, for "Chép kết quả".
#[tauri::command]
pub fn clipboard_write(text: String) -> Result<(), String> {
    copy(&text)
}

/// Write `text` to a file the person picks. `None` when they cancelled.
#[tauri::command]
pub fn save_text(
    app: tauri::AppHandle,
    text: String,
    name: String,
) -> Result<Option<String>, String> {
    let Some(path) = pick_save_path(&app, &name) else {
        return Ok(None);
    };
    std::fs::write(&path, text).map_err(|error| format!("cannot write {path}: {error}"))?;
    Ok(Some(path))
}

/// The save dialog, without the Tauri dialog plugin: an accessory app can show
/// a native `NSSavePanel` directly, and this is the only file picker the window
/// needs.
fn pick_save_path(app: &tauri::AppHandle, name: &str) -> Option<String> {
    picker::run(app, picker::Panel::Save(name.to_string())).map(|path| path.display().to_string())
}

/// Open the project page, for Giới thiệu.
#[tauri::command]
pub fn open_repo() -> Result<(), String> {
    let status = Command::new("open")
        .arg("https://github.com/centopw/gokeys")
        .status()
        .map_err(|error| format!("cannot run open: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("open exited with {status}"))
    }
}

/// Put every setting back to a fresh install's, keeping macros and apps.
#[tauri::command]
pub fn reset_config(state: State<'_, Arc<Shared>>) -> Result<UiView, String> {
    state.apply(gokeys_core::Config::legacy_defaults(
        gokeys_daemon::config_file::platform(),
    ))
}

/// Hold both shortcuts off while a chord is recorded, and let them go after.
///
/// The engine's tap would otherwise swallow the very chord being recorded. The
/// daemon also ends the hold by itself after 15 s, so a page that dies
/// mid-recording cannot leave the toggle dead; the page still sends `false` on
/// every end (saved, cancelled, blur, hidden).
#[tauri::command]
pub fn hold_hotkeys(state: State<'_, Arc<Shared>>, hold: bool) {
    state.hold_hotkeys(hold);
}

/// A page came on screen (or went off it): a visible page is polled quickly.
#[tauri::command]
pub fn set_visible(state: State<'_, Arc<Shared>>, surface: String, visible: bool) {
    state.set_visible(&surface, visible);
}

/// Start the daemon again after the window stopped trying. The socket thread
/// owns the attempts, so this only asks it.
#[tauri::command]
pub fn retry_daemon(state: State<'_, Arc<Shared>>) {
    state.retry_daemon()
}

/// Open the exact System Settings pane, since the card can name either grant.
#[tauri::command]
pub fn open_pane(pane: String) -> Result<String, String> {
    let anchor = match pane.as_str() {
        "input-monitoring" => "Privacy_ListenEvent",
        _ => "Privacy_Accessibility",
    };
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
    let status = Command::new("open")
        .arg(&url)
        .status()
        .map_err(|error| format!("cannot run open: {error}"))?;
    if status.success() {
        Ok(url)
    } else {
        Err(format!("open exited with {status}"))
    }
}

/// What "Bắt đầu lại" would reset, and the commands to do it.
///
/// The window never runs `tccutil` itself: a reset is the person's decision, so
/// it hands over the commands and copies them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reset {
    /// The commands, one per line, already copied to the clipboard.
    pub commands: Vec<String>,
    /// Why each one is there, in one sentence.
    pub explanation: String,
}

/// Report and copy the reset commands.
#[tauri::command]
pub fn reset_permission() -> Reset {
    let commands: Vec<String> = ["Accessibility", "ListenEvent"]
        .into_iter()
        .map(|service| format!("tccutil reset {service} {APP_BUNDLE}"))
        .collect();
    let explanation = format!(
        "Xoá mục quyền Trợ năng và Giám sát đầu vào của {APP_BUNDLE}. \
         TCC gắn mục quyền với chữ ký của bản build, nên mục cũ bị bỏ qua cho tới khi bị xoá."
    );
    if let Err(error) = copy(&commands.join("\n")) {
        eprintln!("gokeys: cannot copy the reset commands: {error}");
    }
    Reset {
        commands,
        explanation,
    }
}

fn copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run pbcopy: {error}"))?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|error| format!("cannot write to pbcopy: {error}"))?;
    }
    let status = child
        .wait()
        .map_err(|error| format!("pbcopy did not finish: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("pbcopy exited with {status}"))
    }
}

/// The panel's height, as the page measured it: it grows and shrinks with the
/// page, never scrolls inside a menu-bar panel.
#[tauri::command]
pub fn resize_panel(app: tauri::AppHandle, height: f64, home: Option<bool>) -> Result<(), String> {
    super::panel::resize_for(&app, height, home.unwrap_or(false))
}

/// Esc on the panel's first page: close it and hand the keyboard back.
#[tauri::command]
pub fn hide_panel(app: tauri::AppHandle) {
    super::panel::hide(&app, true);
}

/// "Mọi cài đặt": the panel closes and the window takes over.
#[tauri::command]
pub fn open_settings(app: tauri::AppHandle) {
    super::panel::hide(&app, false);
    super::show(&app);
}

/// The guide is over: "Để sau", "Mọi cài đặt" and Ready all land here, and the
/// record beside the config keeps it from opening again by itself.
#[tauri::command]
pub fn finish_setup(state: State<'_, Arc<Shared>>) {
    state.finish_setup();
}

/// The guide's last page and its "Để sau": record the guide as over, drop the
/// permission banner, and put Settings in the same webview.
#[tauri::command]
pub fn leave_setup(app: tauri::AppHandle, state: State<'_, Arc<Shared>>) -> Result<(), String> {
    state.finish_setup();
    // The one hide, so the follower stops here too: this path used to hide the
    // window behind the follower's back, which then read the window list until
    // the app quit (verifier #498).
    super::guide::hide(&app);
    // Loading Settings again is a fresh document, so the page itself keeps the
    // scroll position and the drafts it had (`ui/app.js`, sessionStorage) and
    // puts them back on its first paint.
    navigate(&app, "index.html")
}

/// "Mở hướng dẫn" and "Xem lại hướng dẫn": bring the window forward on the
/// setup page, at `screen` when it names one.
///
/// The window is one webview, so this navigates it rather than opening a
/// second copy; a screen this build does not draw starts at the first page.
#[tauri::command]
pub fn open_setup(app: tauri::AppHandle, screen: String) -> Result<(), String> {
    let screen = match screen.as_str() {
        "method" | "prefs" | "access" | "ready" | "support" => screen.as_str(),
        _ => "method",
    };
    super::panel::hide(&app, false);
    super::show(&app);
    // Settings keeps its scroll position and half-typed fields across this
    // navigation itself: `pagehide` writes them to `sessionStorage` and boot
    // puts them back (`ui/app.js`).
    // `again=1`: this is "Xem lại hướng dẫn" over Settings, so its last page
    // says "Về cài đặt" and goes back there; a first run has its own ending.
    navigate(&app, &format!("setup.html?screen={screen}&again=1"))
}

/// Show one of this front end's own pages in the settings webview.
///
/// The window is built on its first show, so a guide opened from the panel
/// always has a window to navigate.
fn navigate(app: &tauri::AppHandle, page: &str) -> Result<(), String> {
    let window = app
        .get_webview_window("settings")
        .ok_or("the settings window did not open")?;
    let url = window
        .url()
        .map_err(|error| error.to_string())?
        .join(page)
        .map_err(|error| error.to_string())?;
    window.navigate(url).map_err(|error| error.to_string())
}

/// Open one of this product's own pages in the browser: the source, its issue
/// tracker, or its sponsors page. The host is checked here rather than in the
/// page, so a bug in the page cannot hand `open` an arbitrary scheme.
#[tauri::command]
pub fn open_link(url: String) -> Result<(), String> {
    let allowed = url.starts_with("https://github.com/centopw/gokeys");
    if !allowed {
        return Err(format!("not a goKeys page: {url}"));
    }
    let status = Command::new("open")
        .arg(&url)
        .status()
        .map_err(|error| format!("cannot run open: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("open exited with {status}"))
    }
}

/// "Thoát VieKeys" / "Thoát OpenKey": the running old engine keeps goKeys
/// paused; ask it to quit. The daemon picks which one from the pause in force
/// and asks OpenKey to quit as its own Quit command would; a refusal (that app
/// is gone already) is shown as a sentence.
#[tauri::command]
pub fn quit_predecessor() -> Result<(), String> {
    match super::link::request(&super::link::socket_path(), &Request::QuitPredecessor) {
        Ok(Response::Ok) => Ok(()),
        Ok(other) => Err(refusal(other)),
        Err(error) => Err(error),
    }
}

/// "Thoát goKeys": quit the engine, and this process with it.
#[tauri::command]
pub fn quit_gokeys(app: tauri::AppHandle) {
    // The daemon owns the quit; with no daemon, this window is all that is
    // left of the product, and closing it is the whole job.
    let _ = super::link::request(&super::link::socket_path(), &Request::Shutdown);
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_names_both_grants_of_the_installed_bundle() {
        let reset = reset_permission();
        assert_eq!(
            reset.commands,
            [
                "tccutil reset Accessibility com.centopw.gokeys",
                "tccutil reset ListenEvent com.centopw.gokeys",
            ]
        );
        // The installer writes this id into the bundle (`scripts/install-macos.sh`),
        // so a reset that named anything else would delete nothing.
        assert!(reset.explanation.contains(APP_BUNDLE));
    }

    use gokeys_daemon::ipc::Response;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gokeys-rows-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary state directory");
        dir
    }

    fn row(key: &str, value: &str) -> MacroRow {
        MacroRow {
            key: key.to_string(),
            value: value.to_string(),
            enabled: true,
        }
    }

    /// An edit is one row's intent. It reaches the running engine as one row,
    /// and the table to draw is the engine's answer — which can hold a row the
    /// window never saw (`verifier #302` item 1).
    #[cfg(unix)]
    #[test]
    fn one_row_goes_to_the_engine_as_one_row() {
        let dir = temp("macro");
        let socket = dir.join("daemon.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the window connects");
            let asked: Request = gokeys_daemon::ipc::read_message(&mut stream).expect("a request");
            let Request::SetMacro(entry) = asked else {
                panic!("the window must send one row, not {asked:?}");
            };
            assert_eq!(entry.key, "hn");
            assert_eq!(entry.value, "Hà Nội");
            // The engine's own table, with a row the window's copy never had.
            let table = gokeys_core::MacroTable::from_entries([
                gokeys_core::Macro {
                    key: "moi".to_string(),
                    value: "Mới".to_string(),
                    enabled: true,
                },
                entry,
            ]);
            gokeys_daemon::ipc::write_message(&mut stream, &Response::Macros(table))
                .expect("answer");
        });

        let rows = write_macro(&socket, &dir, &row("hn", "Hà Nội")).expect("the engine answered");
        server.join().expect("the fake daemon finished");
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            keys,
            ["moi", "hn"],
            "the table is the engine's, not a local guess"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no engine answering, the row goes to the file and every other row
    /// stays: a window with no daemon still edits.
    #[cfg(unix)]
    #[test]
    fn without_an_engine_the_row_goes_to_the_file_alone() {
        let dir = temp("macro-file");
        store::set_macro_in(&dir, &row("cty", "công ty")).expect("a first row");
        let socket = dir.join("nothing-here.sock");
        let rows = write_macro(&socket, &dir, &row("hn", "Hà Nội")).expect("the file answered");
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert!(
            keys.contains(&"cty"),
            "the other row must survive: {keys:?}"
        );
        assert!(keys.contains(&"hn"), "the new row must be stored: {keys:?}");
        drop_macro(&socket, &dir, "cty").expect("the file forgets a row");
        let keys: Vec<String> = store::macros_in(&dir)
            .iter()
            .map(|row| row.key.clone())
            .collect();
        assert_eq!(keys, ["hn"], "only the named row is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The per-app row goes to the engine as one app, with what the page set.
    #[cfg(unix)]
    #[test]
    fn one_app_goes_to_the_engine_as_one_app() {
        let dir = temp("app");
        let socket = dir.join("daemon.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the window connects");
            let asked: Request = gokeys_daemon::ipc::read_message(&mut stream).expect("a request");
            let Request::SetApp { app, entry } = asked else {
                panic!("the window must send one app, not {asked:?}");
            };
            assert_eq!(app.as_str(), "com.apple.TextEdit");
            assert!(entry.excluded, "the page pressed \"Không gõ trong\"");
            let mut table = gokeys_daemon::apps::AppTable::new();
            table.set(&app, entry);
            gokeys_daemon::ipc::write_message(&mut stream, &Response::Apps(table)).expect("answer");
        });

        let rows = write_app(
            &socket,
            &dir,
            &AppRow {
                id: "com.apple.TextEdit".to_string(),
                name: "TextEdit".to_string(),
                language: String::new(),
                encoding: String::new(),
                excluded: true,
            },
        )
        .expect("the engine answered");
        server.join().expect("the fake daemon finished");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].excluded, "the answer shows the engine's state");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A refusal the person can reach through a button reads as a sentence, not
    /// as a Rust debug print (`verifier #302` item 8).
    #[test]
    fn a_refusal_is_a_sentence() {
        let refused = |text: &str| {
            refusal(Response::Error(gokeys_daemon::ipc::IpcError::Rejected(
                text.to_string(),
            )))
        };
        assert_eq!(refused("no OpenKey is running"), "OpenKey không chạy nữa.");
        assert_eq!(
            refused("no VieKeys engine is running"),
            "VieKeys không còn chạy."
        );
        assert_eq!(
            refused("something else entirely"),
            "something else entirely",
            "an unknown refusal keeps its own words"
        );
    }
}
