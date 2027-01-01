//! The daemon's problem sentences, in one place.
//!
//! [`crate::Status::problems`] is read by a person, unchanged: the settings
//! window prints the sentence and nothing else. So every entry is one finished
//! Vietnamese sentence saying what happened and what goKeys does now — no raw
//! error, no file path, no English prefix for the UI to guess at.
//!
//! The raw cause is not lost, it is filed where it belongs: [`log`] writes it to
//! the daemon's own log stream once, at the moment it happens. A sentence that
//! carried the `io::Error` would be unreadable to the person it is for, and a
//! matcher on its text is how the settings window came to guess at prefixes.

/// Which document was damaged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Document {
    /// `config.json`.
    Settings,
    /// `macros.json`.
    Macros,
    /// `apps.json`.
    Apps,
    /// `learned.json`.
    Learned,
}

/// The sentence for a damaged document, `kept` when the bad file was moved to a
/// dated sibling beside it.
pub fn damaged(document: Document, kept: bool) -> &'static str {
    match (document, kept) {
        (Document::Settings, true) => {
            "Tệp cài đặt bị hỏng nên goKeys đã để nó sang một bên và dùng cài đặt mặc định."
        }
        (Document::Settings, false) => {
            "Tệp cài đặt bị hỏng, goKeys dùng cài đặt mặc định và không ghi đè lên tệp đó."
        }
        (Document::Macros, true) => {
            "Tệp gõ tắt bị hỏng nên goKeys đã để nó sang một bên và mở với bảng gõ tắt trống."
        }
        (Document::Macros, false) => {
            "Tệp gõ tắt bị hỏng, goKeys mở với bảng gõ tắt trống và không ghi đè lên tệp đó."
        }
        (Document::Apps, true) => {
            "Tệp thiết lập theo ứng dụng bị hỏng nên goKeys đã để nó sang một bên và mở với bảng trống."
        }
        (Document::Apps, false) => {
            "Tệp thiết lập theo ứng dụng bị hỏng, goKeys mở với bảng trống và không ghi đè lên tệp đó."
        }
        (Document::Learned, true) => {
            "Tệp từ đã học bị hỏng nên goKeys đã để nó sang một bên và học lại từ đầu."
        }
        (Document::Learned, false) => {
            "Tệp từ đã học bị hỏng, goKeys học lại từ đầu và không ghi đè lên tệp đó."
        }
    }
}

/// The sentence for the replaced app's own document that goKeys could not use.
///
/// `damaged` when it was the file's content (it does not parse); otherwise it
/// could not be read at all. Both say the old copy is left where it is, because
/// the old folder is only ever read.
pub fn old_document(document: Document, damaged: bool) -> &'static str {
    match (document, damaged) {
        (Document::Settings, true) => {
            "Cài đặt cũ của VieKeys bị hỏng nên goKeys dùng cài đặt mặc định; bản cũ vẫn để nguyên."
        }
        (Document::Settings, false) => {
            "Không đọc được cài đặt cũ của VieKeys nên goKeys dùng cài đặt mặc định; bản cũ vẫn để nguyên."
        }
        (Document::Macros, true) => {
            "Gõ tắt cũ của VieKeys bị hỏng nên goKeys mở với bảng trống; bản cũ vẫn để nguyên."
        }
        (Document::Macros, false) => {
            "Không đọc được gõ tắt cũ của VieKeys nên goKeys mở với bảng trống; bản cũ vẫn để nguyên."
        }
        (Document::Apps, true) => {
            "Thiết lập theo ứng dụng cũ của VieKeys bị hỏng nên goKeys mở với bảng trống; bản cũ vẫn để nguyên."
        }
        (Document::Apps, false) => {
            "Không đọc được thiết lập theo ứng dụng cũ của VieKeys nên goKeys mở với bảng trống; bản cũ vẫn để nguyên."
        }
        (Document::Learned, _) => {
            "Không dùng được tệp từ đã học cũ của VieKeys nên goKeys học lại từ đầu; bản cũ vẫn để nguyên."
        }
    }
}

/// The import of the old app's settings could not write the config.
pub const LEGACY_SETTINGS_UNSAVED: &str =
    "Chưa chuyển được cài đặt kiểu cũ; bộ gõ đang dùng tệp hiện tại.";

/// The import could not write the macro table.
pub const LEGACY_MACROS_UNSAVED: &str =
    "Chưa chuyển được gõ tắt kiểu cũ; bảng hiện tại vẫn nguyên.";
/// The import could not write the per-app table.
pub const LEGACY_APPS_UNSAVED: &str = "Chưa chuyển được chế độ theo từng ứng dụng kiểu cũ.";
/// Everything imported, but the "already imported" marker could not be written,
/// so the next start imports again.
pub const LEGACY_IMPORT_UNRECORDED: &str =
    "Không ghi lại được lần nhập gần nhất; lần sau sẽ thử lại.";

/// The quick convert found no text to convert (it clears on the next success).
pub const CLIPBOARD_EMPTY: &str = "Trong clipboard không có chữ để chuyển mã.";

/// AppKit refused a status item: capture runs, but nothing shows it.
pub const NO_MENU_BAR: &str =
    "Không hiện được biểu tượng trên thanh menu; goKeys vẫn bắt phím nhưng \
     không có gì trên màn hình cho biết nó đang chạy.";

/// The plist is written, but launchd was not told about the job, so a crash
/// stays dead until the next start.
pub const LAUNCHD_NOT_TOLD: &str =
    "Chưa báo được cho hệ thống nên goKeys sẽ không tự mở lại nếu thoát bất thường.";
/// Start at login is on, but this binary is not an installed app.
pub const NOT_INSTALLED: &str = "Chỉ bản goKeys trong thư mục Ứng dụng mới tự mở lại được.";
/// The login item plist could not be written or removed.
pub const LOGIN_ITEM_FAILED: &str = "Không đổi được thiết lập khởi động cùng máy.";

/// The sentence for "another engine holds the keyboard", naming it.
///
/// Two engines on one keyboard type every letter twice, so goKeys keeps its tap
/// off and says which app to quit. `name` is a person-facing app name: "VieKeys"
/// for the engine this app replaced, "OpenKey" for the legacy app beside it.
pub fn engine_pause(name: &str) -> String {
    format!("{name} vẫn đang chạy nên goKeys tạm dừng gõ. Thoát {name} để gõ tiếp.")
}

/// Information, not a problem: the old app's settings were imported.
pub const LEGACY_IMPORTED: &str = "Đã nhập cài đặt từ OpenKey.";
/// Information: the job is registered, so a crash is restarted.
pub const CRASH_RECOVERY_ON: &str = "Đã bật khởi động cùng máy và tự mở lại nếu thoát bất thường.";

/// Every sentence this module can put in front of a person, for the wording
/// test: a new problem must be added here, and so must its sentence.
#[cfg(test)]
pub(crate) fn all() -> Vec<&'static str> {
    let mut all = Vec::with_capacity(17);
    for document in [Document::Settings, Document::Macros, Document::Apps] {
        all.push(damaged(document, true));
        all.push(damaged(document, false));
    }
    all.extend([
        LEGACY_SETTINGS_UNSAVED,
        LEGACY_MACROS_UNSAVED,
        LEGACY_APPS_UNSAVED,
        LEGACY_IMPORT_UNRECORDED,
        CLIPBOARD_EMPTY,
        NO_MENU_BAR,
        LAUNCHD_NOT_TOLD,
        NOT_INSTALLED,
        LOGIN_ITEM_FAILED,
        LEGACY_IMPORTED,
        CRASH_RECOVERY_ON,
    ]);
    all
}

/// Write one raw cause to the daemon's log.
///
/// Called at the point of failure, once, so the detail exists for whoever reads
/// the log and never reaches the sentence a person reads.
pub fn log(cause: impl std::fmt::Display) {
    eprintln!("gokeysd: {cause}");
}

/// Whether `text` is one finished Vietnamese sentence for a person: no path, no
/// raw error, no placeholder left behind.
///
/// The tests that own the wording use this on every sentence this module can
/// produce, and on the ones a real failure produces, so a new problem cannot
/// ship as `cannot write /Users/…: No such file or directory`.
#[cfg(test)]
pub(crate) fn wording_is_for_the_person(text: &str) -> Result<(), String> {
    const VIETNAMESE: &str = "ăâđêôơưàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ";
    if text.is_empty() {
        return Err("empty".to_owned());
    }
    for forbidden in [
        "/", "\\", ".json", "{", "}", "  ", "error", "Error", "os error",
    ] {
        if text.contains(forbidden) {
            return Err(format!("contains {forbidden:?}: {text}"));
        }
    }
    if !text.ends_with('.') && !text.ends_with(';') {
        return Err(format!("is not one finished sentence: {text}"));
    }
    if !text.chars().any(|c| VIETNAMESE.contains(c)) {
        return Err(format!("is not Vietnamese: {text}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_sentence_names_the_engine_that_must_quit() {
        for name in ["VieKeys", "OpenKey"] {
            let sentence = engine_pause(name);
            assert!(
                sentence.contains(name),
                "the sentence says which app: {sentence}"
            );
            assert!(sentence.contains("Thoát"), "and what to do: {sentence}");
            wording_is_for_the_person(&sentence).expect("one finished Vietnamese sentence");
        }
    }

    #[test]
    fn every_sentence_is_one_vietnamese_sentence_without_a_path_or_a_raw_error() {
        let all = all();
        assert!(all.len() >= 17, "a sentence went missing: {}", all.len());
        for text in all {
            if let Err(why) = wording_is_for_the_person(text) {
                panic!("{why}");
            }
        }
        // The checker has to be able to fail, or it proves nothing.
        for bad in [
            "cannot write /Users/x/config.json: No such file or directory",
            "Tệp cài đặt bị hỏng ({error})",
            "",
            "Tệp cài đặt bị hỏng",
        ] {
            assert!(
                wording_is_for_the_person(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn a_damaged_document_says_what_happened_to_it() {
        for document in [Document::Settings, Document::Macros, Document::Apps] {
            for kept in [true, false] {
                let text = damaged(document, kept);
                wording_is_for_the_person(text).expect(text);
                if kept {
                    assert!(text.contains("sang một bên"), "{text}");
                } else {
                    assert!(text.contains("không ghi đè"), "{text}");
                }
            }
        }
    }
}
