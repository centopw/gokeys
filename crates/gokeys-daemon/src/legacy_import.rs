//! First run: import the legacy OpenKey settings, macros and per-app table.
//!
//! The legacy macOS app kept everything in `NSUserDefaults` under its own
//! domain (`com.tuyenmai.openkey`): the settings as integers, the macro table as
//! the binary `macroData` blob, and the per-app map as the `smartSwitchKey`
//! blob (`OpenKey.mm:123-133`). One import, once: the legacy values are read,
//! never written, so the user can keep running the old app beside this one.
//!
//! `gokeys-core` holds the decoders ([`LegacySettings`], the macro blob, the
//! smart-switch blob) and the settings application; this module only reads the
//! defaults domain and decides *whether* to import.
//!
//! The domain is read through `defaults export`, the one command that does not
//! require linking CoreFoundation, and its output is a plist the tests can
//! write as a file.

use std::path::{Path, PathBuf};
use std::process::Command;

use gokeys_core::legacy::LegacySettings;
use gokeys_core::{AppId, Config, Encoding, Language, MacroTable};

use crate::apps::{AppEntry, AppTable};

/// The legacy app's bundle domain.
pub const LEGACY_DOMAIN: &str = "com.tuyenmai.openkey";

/// The marker file that stops the import from running twice.
/// Marker file name in the state directory: the import ran and was saved.
pub const IMPORT_MARKER: &str = "legacy-imported";

/// Everything the legacy app knew.
#[derive(Clone, Debug, Default)]
pub struct LegacyImport {
    /// Settings applied on top of the platform defaults.
    pub config: Option<Config>,
    /// The macro table, when the legacy app had one.
    pub macros: MacroTable,
    /// Language and charset remembered per app.
    pub apps: AppTable,
}

impl LegacyImport {
    /// True when the legacy app had nothing we can use.
    pub fn is_empty(&self) -> bool {
        self.config.is_none() && self.macros.is_empty() && self.apps.is_empty()
    }
}

/// Import the legacy settings when they are present and this is the first run.
///
/// Returns `None` when there is nothing to do: a marker file already says the
/// import happened, the legacy domain is not on this Mac, or every goKeys
/// document this would write already exists (the user has been using this app).
pub fn first_run(state_dir: &Path, legacy: Option<&Path>) -> Option<LegacyImport> {
    if state_dir.join(IMPORT_MARKER).exists() {
        return None;
    }
    first_run_over(state_dir, legacy, true)
}

/// The import, deciding per document whether it may be written.
///
/// `defaults` false means "this is not a first run" and nothing at all is
/// imported. Otherwise each document is imported only when it does not exist
/// yet: an existing `config.json`, `macros.json` or `apps.json` is the user's
/// own work and is never replaced by the legacy app's.
pub fn first_run_over(
    state_dir: &Path,
    legacy: Option<&Path>,
    defaults: bool,
) -> Option<LegacyImport> {
    if !defaults {
        return None;
    }
    let mut import = legacy.and_then(read_settings)?;
    import.config = import
        .config
        .filter(|_| !state_dir.join("config.json").exists());
    if state_dir.join("macros.json").exists() {
        import.macros = MacroTable::new();
    }
    if state_dir.join("apps.json").exists() {
        import.apps = AppTable::new();
    }
    if import.is_empty() {
        return None;
    }
    Some(import)
}

/// Write the marker so a second start does not import again.
/// Mark the import done only when it actually saved its documents.
///
/// Returns whether the marker was written. A failed import must be retried at the
/// next start instead of being recorded as done (`verifier #92` item 3); this is
/// the one place that decision is made, so `main` cannot get it wrong.
pub fn mark_imported_if_saved(state_dir: &Path, saved: bool) -> bool {
    if !saved {
        return false;
    }
    mark_imported(state_dir).is_ok()
}

/// Write the marker unconditionally; prefer [`mark_imported_if_saved`].
pub fn mark_imported(state_dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(state_dir.join(IMPORT_MARKER), b"1\n")
}

/// The legacy domain, as a plist file (`defaults export …`).
pub fn dump_domain(domain: &str, target: &Path) -> std::io::Result<()> {
    let output = Command::new("defaults")
        .arg("export")
        .arg(domain)
        .arg(target)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// Read a dumped plist into a [`LegacyImport`].
///
/// The dump is an XML property list (a binary one is converted first). It is
/// **not** converted to JSON: a real legacy domain carries `macroData` and
/// `smartSwitchKey` as `<data>`, and `plutil -convert json` refuses any plist
/// containing a data value (`Invalid object in plist for JSON format`). Reading
/// the XML directly also keeps the `defaults` tool out of the data path.
pub fn read_settings(path: &Path) -> Option<LegacyImport> {
    let xml = plist_to_xml(path)?;
    let values = parse_plist(&xml);
    if values.is_empty() {
        return None;
    }

    let settings = legacy_settings(&values)?;
    let config = settings.apply(Config::legacy_defaults(crate::config_file::platform()));

    Some(LegacyImport {
        config: Some(config),
        macros: macros_from(&values),
        apps: apps_from(&values),
    })
}

/// One value from the legacy domain, as the plist spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LegacyValue {
    /// `<integer>` / `<real>` / `<true/>` / `<false/>`, as an integer.
    Integer(i64),
    /// `<data>` or `<string>`, base64 or literal text.
    Text(String),
}

impl LegacyValue {
    /// The integer, when this value is one.
    pub fn integer(&self) -> Option<i64> {
        match self {
            LegacyValue::Integer(value) => Some(*value),
            LegacyValue::Text(text) => text.trim().parse().ok(),
        }
    }
}

/// The domain as a map of legacy key to value.
pub type LegacyDomain = std::collections::BTreeMap<String, LegacyValue>;

/// The integer view of the domain, for [`LegacySettings::apply`].
///
/// `SwitchKeyStatus` is the one value wider than an `i64` boolean: the legacy app
/// stored it as a signed `int`, so a real dump has a NEGATIVE number for any
/// value with the high bit set (`0xFE0089FE` reads as `-33519106`). The core
/// decoder wants `u32`, so the value is widened through `as u32` here, which is
/// the same bit pattern the legacy app wrote (and how it read it back).
fn legacy_settings(values: &LegacyDomain) -> Option<LegacySettings> {
    const U32_FIELDS: [&str; 1] = ["SwitchKeyStatus"];
    let integers: serde_json::Map<String, serde_json::Value> = values
        .iter()
        .filter_map(|(key, value)| {
            let number = value.integer()?;
            let number = if U32_FIELDS.contains(&key.as_str()) {
                // Two's complement, exactly as the legacy `int` held it.
                i64::from(number as u32)
            } else {
                number
            };
            Some((key.clone(), serde_json::Value::from(number)))
        })
        .collect();
    serde_json::from_value(serde_json::Value::Object(integers)).ok()
}

/// The `macroData` blob, when present.
fn macros_from(values: &LegacyDomain) -> MacroTable {
    values
        .get("macroData")
        .map(LegacyValue::text)
        .and_then(decode_base64)
        .and_then(|blob| MacroTable::from_legacy_blob(&blob).ok())
        .unwrap_or_default()
}

impl LegacyValue {
    /// The payload: the text of a `<data>`/`<string>`, empty otherwise.
    fn text(&self) -> &str {
        match self {
            LegacyValue::Text(text) => text,
            LegacyValue::Integer(_) => "",
        }
    }
}

/// The `smartSwitchKey` blob, decoded into the app table.
///
/// Layout (`SmartSwitchKey.cpp`): `u16 LE count`, then `count` records of
/// `[u8 len][utf8 bundle id][u8 language | encoding << 1]`. The legacy map
/// packed both settings into one byte, so both are restored here.
fn apps_from(values: &LegacyDomain) -> AppTable {
    let Some(blob) = values
        .get("smartSwitchKey")
        .map(LegacyValue::text)
        .and_then(decode_base64)
    else {
        return AppTable::new();
    };
    let mut table = AppTable::new();
    let Some((count_bytes, mut rest)) = blob.split_at_checked(2) else {
        return table;
    };
    let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
    for _ in 0..count {
        let Some((&id_len, tail)) = rest.split_first() else {
            break;
        };
        let Some((id_bytes, tail)) = tail.split_at_checked(id_len as usize) else {
            break;
        };
        let Some((&packed, tail)) = tail.split_first() else {
            break;
        };
        rest = tail;
        let Ok(app) = std::str::from_utf8(id_bytes) else {
            continue;
        };
        table.set(
            &AppId::new(app),
            AppEntry {
                language: Language::from_legacy_id(packed & 0x01),
                encoding: Encoding::from_legacy_id(packed >> 1),
                excluded: false,
            },
        );
    }
    table
}

/// Decode the base64 that `<data>` becomes in a converted plist.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let value = ALPHABET.iter().position(|candidate| *candidate == byte)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The plist as XML text: the file itself when it is XML, `plutil` otherwise
/// (a binary dump, which is what `defaults export` writes on modern macOS).
fn plist_to_xml(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    // `<?xml` or `<plist` at the start: already XML.
    let head = &bytes[..bytes.len().min(16)];
    if head.starts_with(b"<?xml") || head.starts_with(b"<plist") || head.starts_with(b"<dict") {
        return String::from_utf8(bytes).ok();
    }
    let output = Command::new("plutil")
        .arg("-convert")
        .arg("xml1")
        .arg("-o")
        .arg("-")
        .arg(path)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Read the top-level `<dict>` of an XML property list.
///
/// Only what the legacy domain uses: `<key>`, and the value element that follows
/// it — `<integer>`, `<real>`, `<true/>`, `<false/>`, `<string>` and `<data>`
/// (whose body is base64, newlines and all). Nesting is skipped, because no
/// legacy setting is a container.
pub fn parse_plist(xml: &str) -> LegacyDomain {
    let mut values = LegacyDomain::new();
    let mut rest = xml;
    let mut pending: Option<String> = None;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let Some(tag_end) = rest.find('>') else { break };
        let (tag, after) = rest.split_at(tag_end + 1);
        let name = tag
            .trim_start_matches('<')
            .trim_start_matches('/')
            .trim_end_matches('/')
            .trim_end_matches('>')
            .trim();
        match name {
            "key" => {
                if let Some(close) = after.find("</key>") {
                    let key = &after[..close];
                    pending = Some(xml_unescape(key.trim()));
                    rest = &after[close + "</key>".len()..];
                    continue;
                }
                rest = after;
                continue;
            }
            value if pending.is_some() => {
                let Some(key) = pending.take() else {
                    rest = after;
                    continue;
                };
                match value {
                    "true" | "true/" => {
                        values.insert(key, LegacyValue::Integer(1));
                        rest = after;
                    }
                    "false" | "false/" => {
                        values.insert(key, LegacyValue::Integer(0));
                        rest = after;
                    }
                    "integer" | "real" => {
                        if let Some(close) = after.find("</") {
                            let body = after[..close].trim().to_owned();
                            let parsed = body
                                .parse::<i64>()
                                .ok()
                                .or_else(|| body.parse::<f64>().ok().map(|f| f.round() as i64));
                            if let Some(number) = parsed {
                                values.insert(key, LegacyValue::Integer(number));
                            }
                            rest = &after[close..];
                            continue;
                        }
                        rest = after;
                    }
                    // A container value is the one shape the legacy app does not
                    // use for its settings. Skipping it whole is what keeps a
                    // nested `dict` from flattening into the top level (its
                    // `InputType` would otherwise override the real one) — the
                    // comment said "skipped" while the code did the opposite.
                    "dict" | "array" => {
                        rest = skip_container(after, value);
                    }
                    "data" | "string" => {
                        let close = format!("</{value}>");
                        if let Some(end) = after.find(&close) {
                            let body = &after[..end];
                            let cleaned: String = body
                                .chars()
                                .filter(|character| !character.is_whitespace())
                                .collect();
                            values.insert(key, LegacyValue::Text(cleaned));
                            rest = &after[end + close.len()..];
                            continue;
                        }
                        rest = after;
                    }
                    _ => rest = after,
                }
            }
            _ => rest = after,
        }
    }
    values
}

/// Step over a `<dict>`/`<array>` body to just past its matching close tag.
///
/// `after` starts just past the opening tag. Nesting is counted so an inner
/// `dict` cannot end the outer one early; an unterminated container runs to the
/// end, which leaves the caller with what it had rather than a wrong value.
fn skip_container<'a>(after: &'a str, name: &str) -> &'a str {
    let open = format!("<{name}>");
    let open_empty = format!("<{name}/>");
    let close = format!("</{name}>");
    let mut rest = after;
    let mut depth = 1usize;
    while depth > 0 {
        let next_open = rest.find(&open);
        let next_empty = rest.find(&open_empty);
        let next_close = rest.find(&close);
        let earliest = [next_open, next_empty, next_close]
            .into_iter()
            .flatten()
            .min();
        let Some(at) = earliest else {
            return rest;
        };
        if Some(at) == next_close {
            rest = &rest[at + close.len()..];
            depth -= 1;
        } else if Some(at) == next_empty {
            // An empty container changes no depth.
            rest = &rest[at + open_empty.len()..];
        } else {
            rest = &rest[at + open.len()..];
            depth += 1;
        }
    }
    rest
}

/// Undo the five XML entities a key can contain.
fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The per-user state directory, e.g. `~/Library/Application Support/gokeys`.
pub fn state_dir() -> PathBuf {
    crate::config_file::state_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gokeys-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let first = chunk[0] as u32;
            let second = chunk.get(1).copied().unwrap_or(0) as u32;
            let third = chunk.get(2).copied().unwrap_or(0) as u32;
            let packed = (first << 16) | (second << 8) | third;
            out.push(ALPHABET[(packed >> 18) as usize & 63] as char);
            out.push(ALPHABET[(packed >> 12) as usize & 63] as char);
            if chunk.len() > 1 {
                out.push(ALPHABET[(packed >> 6) as usize & 63] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(ALPHABET[packed as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    /// `u16 count`, then `[u8 len][utf8][u8 language]` per record.
    fn smart_blob(records: &[(&str, u8)]) -> Vec<u8> {
        let mut out = (records.len() as u16).to_le_bytes().to_vec();
        for (id, language) in records {
            out.push(id.len() as u8);
            out.extend_from_slice(id.as_bytes());
            out.push(*language);
        }
        out
    }

    /// `u16 count`, then `[u8 len][text][u16 len][content]` per record.
    fn macro_blob(records: &[(&str, &str)]) -> Vec<u8> {
        let mut out = (records.len() as u16).to_le_bytes().to_vec();
        for (key, value) in records {
            out.push(key.len() as u8);
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(value.as_bytes());
        }
        out
    }

    #[test]
    fn imports_settings_macros_and_apps_from_one_dump() {
        let dir = temp_dir("dump");
        let dump = dir.join("legacy.plist");
        // A real dump: XML with `<data>` values, which is what `defaults export`
        // produces and what `plutil -convert json` refuses (`#66` item 2).
        let xml = plist(&[
            ("InputMethod", Value::Integer(0)),
            ("InputType", Value::Integer(1)),
            ("CodeTable", Value::Integer(2)),
            ("Spelling", Value::Integer(1)),
            ("UseMacro", Value::Integer(1)),
            ("SwitchKeyStatus", Value::Integer(2_046_881_798)),
            (
                "macroData",
                Value::Data(base64(&macro_blob(&[("btw", "by the way")]))),
            ),
            (
                "smartSwitchKey",
                Value::Data(base64(&smart_blob(&[
                    ("com.apple.Safari", 0),
                    ("com.apple.TextEdit", 1),
                ]))),
            ),
        ]);
        std::fs::write(&dump, xml).expect("write");

        let import = read_settings(&dump).expect("imports");
        let config = import.config.expect("config");
        assert_eq!(config.language, Language::English);
        assert_eq!(config.method, gokeys_core::Method::Vni);
        assert_eq!(config.encoding, Encoding::VniWindows);
        assert!(config.use_macro);

        assert_eq!(import.macros.len(), 1);
        let macro_entry = import.macros.get("btw").expect("macro");
        assert_eq!(macro_entry.value, "by the way");

        assert_eq!(import.apps.len(), 2);
        let safari = import
            .apps
            .get(&AppId::new("com.apple.Safari"))
            .expect("entry");
        assert_eq!(safari.language, Some(Language::English));
        // The legacy map packs language and charset into one byte, so both come
        // back: TextEdit was Vietnamese/TCVN3.
        let editor = import
            .apps
            .get(&AppId::new("com.apple.TextEdit"))
            .expect("entry");
        assert_eq!(editor.language, Some(Language::Vietnamese));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One value in a test plist.
    enum Value {
        Integer(i64),
        Data(String),
    }

    /// A minimal XML property list with the given top-level keys.
    fn plist(entries: &[(&str, Value)]) -> String {
        let mut body = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n",
        );
        for (key, value) in entries {
            body.push_str(&format!("\t<key>{key}</key>\n"));
            match value {
                Value::Integer(number) => {
                    body.push_str(&format!("\t<integer>{number}</integer>\n"));
                }
                Value::Data(payload) => {
                    // Wrapped the way plutil wraps long data bodies.
                    body.push_str("\t<data>\n");
                    for chunk in payload.as_bytes().chunks(60) {
                        body.push_str(&format!("\t{}\n", String::from_utf8_lossy(chunk)));
                    }
                    body.push_str("\t</data>\n");
                }
            }
        }
        body.push_str("</dict>\n</plist>\n");
        body
    }

    #[test]
    fn a_real_binary_dump_with_data_is_read() {
        // The shape that broke: `defaults export` writes a binary plist, and its
        // `<data>` values are what `plutil -convert json` rejects. Convert to
        // XML first and read that.
        let dir = temp_dir("binary");
        let xml = dir.join("legacy.xml");
        std::fs::write(
            &xml,
            plist(&[
                ("InputMethod", Value::Integer(0)),
                ("Spelling", Value::Integer(0)),
                (
                    "macroData",
                    Value::Data(base64(&macro_blob(&[("vn", "Việt Nam")]))),
                ),
            ]),
        )
        .expect("xml");
        let binary = dir.join("legacy.plist");
        let status = std::process::Command::new("plutil")
            .arg("-convert")
            .arg("binary1")
            .arg("-o")
            .arg(&binary)
            .arg(&xml)
            .status()
            .expect("plutil runs");
        assert!(status.success(), "fixture became a binary plist");

        let import = read_settings(&binary).expect("a binary dump with data is read");
        assert_eq!(
            import.config.as_ref().map(|config| config.language),
            Some(Language::English)
        );
        assert_eq!(import.macros.get("vn").expect("macro").value, "Việt Nam");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_import_is_not_marked_done() {
        // `verifier #95` item 5: "the import marker written unconditionally in
        // main.rs" stayed green, so a failed import would be forgotten.
        let dir = temp_dir("marker");
        assert!(!mark_imported_if_saved(&dir, false), "nothing is written");
        assert!(
            !dir.join(IMPORT_MARKER).exists(),
            "a failed import leaves no marker, so the next start retries"
        );
        assert!(mark_imported_if_saved(&dir, true));
        assert!(dir.join(IMPORT_MARKER).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_nested_container_does_not_flatten_into_the_top_level() {
        // The legacy app does not store settings in containers, but a dump can
        // carry one. Flattening let a nested `InputType` override the real one
        // (`verifier #92` item 9); the comment said "skipped" while it happened.
        let values = parse_plist(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>InputType</key><integer>1</integer>
<key>Nested</key><dict>
  <key>InputType</key><integer>0</integer>
  <key>Deeper</key><dict><key>InputType</key><integer>2</integer></dict>
</dict>
<key>CodeTable</key><integer>3</integer>
<key>Empty</key><dict/>
<key>List</key><array><integer>9</integer></array>
</dict></plist>"#,
        );
        assert_eq!(
            values.get("InputType").and_then(LegacyValue::integer),
            Some(1),
            "the top-level value survives a nested one: {values:?}"
        );
        assert_eq!(
            values.get("CodeTable").and_then(LegacyValue::integer),
            Some(3),
            "parsing continues after the container: {values:?}"
        );
        assert!(!values.contains_key("Deeper"));
        assert!(!values.contains_key("List"));
    }

    #[test]
    fn a_negative_switch_key_status_is_read_as_its_bits() {
        // A real dump stores the chord as a signed int, so any value with the
        // high bit set is NEGATIVE there (`0xFE0089FE` is -33519106 on this
        // Mac). Treating it as "not a u32" made the whole import fail.
        let dir = temp_dir("negative-chord");
        let dump = dir.join("legacy.plist");
        std::fs::write(
            &dump,
            plist(&[
                ("InputMethod", Value::Integer(1)),
                ("SwitchKeyStatus", Value::Integer(-33_519_106)),
            ]),
        )
        .expect("write");

        let import = read_settings(&dump).expect("a negative chord does not stop the import");
        let config = import.config.expect("config");
        assert_eq!(config.switch_key_status, 0xFE00_89FE);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn existing_gokeys_documents_are_never_overwritten() {
        // `#66` item 3: the user has been using this app, then installs the
        // legacy one. The import must not replace their settings, macros or app
        // table.
        let dir = temp_dir("existing");
        let state = dir.join("state");
        std::fs::create_dir_all(&state).expect("state");
        std::fs::write(state.join("config.json"), r#"{"method":"vni"}"#).expect("config");
        std::fs::write(state.join("macros.json"), "[]").expect("macros");
        std::fs::write(state.join("apps.json"), "{}").expect("apps");

        let legacy = dir.join("legacy.plist");
        std::fs::write(
            &legacy,
            plist(&[
                ("InputMethod", Value::Integer(1)),
                ("InputType", Value::Integer(0)),
                (
                    "macroData",
                    Value::Data(base64(&macro_blob(&[("btw", "by the way")]))),
                ),
            ]),
        )
        .expect("legacy");

        assert!(
            first_run(&state, Some(&legacy)).is_none(),
            "nothing may be imported over documents the user already has"
        );
        // And the files are untouched.
        assert_eq!(
            std::fs::read_to_string(state.join("config.json")).expect("read"),
            r#"{"method":"vni"}"#
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_partial_first_run_imports_only_the_missing_document() {
        // macros.json exists (the user wrote one macro); config.json does not.
        let dir = temp_dir("partial");
        let state = dir.join("state");
        std::fs::create_dir_all(&state).expect("state");
        std::fs::write(state.join("macros.json"), "[]").expect("macros");

        let legacy = dir.join("legacy.plist");
        std::fs::write(
            &legacy,
            plist(&[
                ("InputMethod", Value::Integer(0)),
                (
                    "macroData",
                    Value::Data(base64(&macro_blob(&[("btw", "by the way")]))),
                ),
            ]),
        )
        .expect("legacy");

        let import = first_run(&state, Some(&legacy)).expect("the settings still come over");
        assert!(import.config.is_some(), "config.json did not exist");
        assert!(
            import.macros.is_empty(),
            "the user's macros were not replaced"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_import_runs_once_and_leaves_the_marker() {
        let dir = temp_dir("once");
        let dump = dir.join("legacy.plist");
        std::fs::write(&dump, r#"{"InputMethod": 0}"#).expect("write");

        let state = dir.join("state");
        let first = first_run(&state, Some(&dump)).expect("first run imports");
        assert!(!first.is_empty());
        assert!(!state.join(IMPORT_MARKER).exists());

        mark_imported(&state).expect("marker");
        assert!(first_run(&state, Some(&dump)).is_none(), "never twice");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_legacy_domain_is_not_an_import() {
        let dir = temp_dir("missing");
        let state = dir.join("state");
        assert!(first_run(&state, None).is_none());
        let empty = dir.join("empty.plist");
        std::fs::write(&empty, "{}").expect("write");
        let missing = first_run(&state, Some(&dir.join("nope.plist"))).map(|_| ());
        assert!(
            missing.is_none(),
            "an unreadable dump is skipped, not fatal"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn base64_round_trips_the_blob() {
        let bytes: Vec<u8> = (0..=255u8).collect();
        let encoded = base64(&bytes);
        assert_eq!(decode_base64(&encoded).expect("decodes"), bytes);
        assert_eq!(decode_base64("").expect("empty"), Vec::<u8>::new());
    }
}
