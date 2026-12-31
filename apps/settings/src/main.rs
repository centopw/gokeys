//! Tauri v2 shell for goKeys: the settings window and the menu-bar panel.
//!
//! `ui/index.html` is the whole setup as Vietnamese sentences on one page;
//! `ui/panel.html` is the menu-bar panel, the same app's second window;
//! `ui/setup.html` is Guided Setup A, which a first run opens and Settings can
//! reopen. All three share `ui/look.css`, `ui/common.js` and `ui/rules.js`, so
//! the surfaces cannot disagree about a setting. The crate talks to the daemon over the Unix
//! socket in [`gokeys_daemon::server`] for status and config, and to nothing
//! else: it never captures or posts keys, and it asks for no system permission.
//!
//! `--panel <x> <y> <w> <h> --ack <path>` is a click on the menu-bar icon: the
//! panel opens under that rectangle and the daemon hears `shown` or `hidden`
//! on the ack socket (`src/app/single.rs` has the wire).
//!
//! The crate builds with the `tauri-app` feature off, which is how CI and a
//! contributor without a display keep `cargo build --workspace` green; the
//! binary then prints the config document the window edits instead of opening
//! one. `scripts/run-ui.sh` builds with the feature on and launches the window.

// The shell's parts. Without the feature they exist only for the tests, which
// is why they are compiled for the feature or for a test run and not otherwise:
// a `cargo build --workspace` should not warn about a window it does not open.
/// The page a key names: a page file name, an English menu alias, or one of the
/// Vietnamese names the sidebar shows. `None` is a key this window does not
/// route, which is not an error — the window then keeps the page it is on.
#[cfg(any(feature = "tauri-app", test))]
#[allow(dead_code)] // the shell's commands use it; the default build only tests it
fn page_key(name: &str) -> Option<&'static str> {
    let key = match name.trim() {
        "tong-quan" | "overview" | "tổng quan" => "tong-quan",
        "bo-go" | "bộ gõ" | "input" | "settings" | "cai-dat" | "cài đặt" | "" => "",
        "phim-tat" | "hotkeys" | "phím tắt" => "phim-tat",
        "go-tat" | "macros" | "gõ tắt" => "go-tat",
        "chuyen-ma" | "convert" | "chuyển mã" => "chuyen-ma",
        "ung-dung" | "apps" | "ứng dụng" => "ung-dung",
        // The permissions live in the Hệ thống row of the one page now.
        "quyen-truy-cap" | "permissions" | "quyền truy cập" => "may",
        "gioi-thieu" | "about" | "giới thiệu" => "gioi-thieu",
        _ => return None,
    };
    Some(key)
}

#[cfg(any(feature = "tauri-app", test))]
mod config_store;
// The two pieces of arithmetic the window cannot be tested for on its own: what
// a save changes, and where the window opens. Both are pure, so both are proven
// here in the default build.
#[cfg(any(feature = "tauri-app", test))]
mod patch;
#[cfg(any(feature = "tauri-app", test))]
mod place;
#[cfg(any(feature = "tauri-app", test))]
mod store;
#[cfg(any(feature = "tauri-app", test))]
mod typing;
#[cfg(any(feature = "tauri-app", test))]
mod view;

#[cfg(feature = "tauri-app")]
mod app;

/// What this launch is for.
///
/// `--page <key>` (or `--page=<key>`) opens the window on that page; nothing
/// opens it at the top. `--background` opens no window at all: it claims
/// `window.sock` and waits, which is what the daemon starts when a click on the
/// menu-bar icon finds nobody listening. The panel is only ever asked for over
/// that socket (`panel x y w h`), never on the command line.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch {
    Page(String),
    Background,
}

/// The command line as a launch, or the reason it is not one.
#[cfg(any(feature = "tauri-app", test))]
fn launch_from(arguments: impl IntoIterator<Item = String>) -> Result<Launch, String> {
    let mut arguments = arguments.into_iter().peekable();
    let mut page: Option<String> = None;
    let mut background = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--page" => {
                let key = arguments
                    .next()
                    .ok_or_else(|| "--page needs a value".to_string())?;
                page = Some(page_key(&key).unwrap_or("").to_string());
            }
            "--background" => background = true,
            // `--page=key` is what a shell alias tends to produce.
            other => match other.strip_prefix("--page=") {
                Some(key) => page = Some(page_key(key).unwrap_or("").to_string()),
                None => return Err(format!("unknown argument {other}")),
            },
        }
    }
    if background && page.is_some() {
        return Err("--background opens no window; --page names one".to_string());
    }
    if background {
        return Ok(Launch::Background);
    }
    Ok(Launch::Page(page.unwrap_or_default()))
}

#[cfg(feature = "tauri-app")]
fn main() {
    let launch = match launch_from(std::env::args().skip(1)) {
        Ok(launch) => launch,
        Err(reason) => {
            eprintln!("gokeys-settings: {reason}");
            std::process::exit(2);
        }
    };
    app::run(launch);
}

#[cfg(not(feature = "tauri-app"))]
fn main() {
    use gokeys_core::Config;
    use gokeys_daemon::Daemon;
    use gokeys_platform::NullTransport;

    let config = Config::default();
    let daemon = Daemon::new(NullTransport, config.clone());

    println!("gokeys-settings {}", env!("CARGO_PKG_VERSION"));
    println!("The Tauri shell is off: run `scripts/run-ui.sh` to open the window.");
    println!("daemon health: {}", daemon.status().health.code());
    println!(
        "config the window edits:\n{}",
        serde_json::to_string_pretty(&config).expect("config serializes")
    );
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gokeys_core::Config;

    /// The front-end files, by the name a path from this crate's root uses.
    const SHIPPED: [&str; 14] = [
        "ui/index.html",
        "ui/panel.html",
        "ui/setup.html",
        "ui/app.js",
        "ui/panel.js",
        "ui/setup.js",
        "ui/setup-art.js",
        "ui/support.js",
        "ui/common.js",
        "ui/copy.js",
        "ui/rules.js",
        "ui/look.css",
        "ui/setup.css",
        "ui/guide.html",
    ];

    fn read(path: &str) -> String {
        let full = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
        std::fs::read_to_string(&full).unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
    }

    /// Every setting either surface edits, as the dotted path its control
    /// carries.
    fn edited_fields() -> BTreeSet<String> {
        let mut fields = BTreeSet::new();
        for page in [
            "ui/index.html",
            "ui/panel.html",
            "ui/panel.js",
            "ui/setup.js",
        ] {
            let text = read(page);
            for rest in text.split("data-field=\"").skip(1) {
                let field = rest.split('"').next().unwrap_or_default();
                // A template (`data-field="${field}"`) is the tick builder, not a
                // control's own name.
                if !field.is_empty() && !field.contains('$') {
                    fields.insert(field.to_string());
                }
            }
        }
        // The tick rows and the choices name their fields as data, not as markup:
        // `["field", "label", "tip"]` in one table (`copy.js`), used by both pages.
        for opener in [
            "  khi: [",
            "  advanced: [",
            "  nhanh: [",
            "  app: [",
            "  sua: [",
            "  macroToggles: [",
            "  hold: [",
            "  system: [",
        ] {
            for entry in table_entries(&read("ui/copy.js"), opener) {
                let field = &entry[0];
                if !field.is_empty() && !field.contains('$') {
                    fields.insert(field.clone());
                }
            }
        }
        // The converter's mark switch names its setting in one copy row, not
        // through `data-field`: read the name from there so a renamed path
        // cannot hide behind the page's tick builder.
        let copy = read("ui/copy.js");
        if let Some(start) = copy.find("removeMarks: [\"") {
            let rest = &copy[start + "removeMarks: [\"".len()..];
            if let Some(end) = rest.find('"') {
                fields.insert(rest[..end].to_string());
            }
        }
        // The beep is the toggle chord's own bit, named once beside it.
        fields.insert("switch_key_status".to_string());
        fields
    }

    /// Every leaf path of the default config, including the `convert` block.
    fn config_paths() -> BTreeSet<String> {
        fn walk(prefix: &str, value: &serde_json::Value, into: &mut BTreeSet<String>) {
            match value {
                serde_json::Value::Object(map) => {
                    for (key, value) in map {
                        let path = if prefix.is_empty() {
                            key.clone()
                        } else {
                            format!("{prefix}.{key}")
                        };
                        walk(&path, value, into);
                    }
                }
                _ => {
                    into.insert(prefix.to_string());
                }
            }
        }
        let mut paths = BTreeSet::new();
        walk(
            "",
            &serde_json::to_value(Config::default()).expect("the config serialises"),
            &mut paths,
        );
        paths
    }

    /// The values a `<select>` in the shipped markup offers.
    fn options_of(html: &str, id: &str) -> Vec<String> {
        let needle = format!("id=\"{id}\"");
        let at = html
            .find(&needle)
            .unwrap_or_else(|| panic!("{id} is in the markup"));
        let rest = &html[at..];
        let end = rest.find("</select>").expect("the select closes");
        rest[..end]
            .split("value=\"")
            .skip(1)
            .map(|chunk| chunk.split('"').next().unwrap_or_default().to_string())
            .collect()
    }

    /// The entries of a table in `copy.js`, as `["key", …]` lists.
    ///
    /// Each entry may span lines and may hold brackets of its own ("phím [ ]
    /// giữ nguyên"), so an entry is delimited by `],` and its key is the first
    /// quoted string inside it — never the deepest bracket.
    fn table_entries(script: &str, opener: &str) -> Vec<Vec<String>> {
        // The indent the opener sits at decides the closer that ends the table:
        // `  khi: [` closes with `  ],`, a nested `    cases: [` with `    ],`.
        let indent = opener.len() - opener.trim_start().len();
        let body = script
            .split_once(opener)
            .unwrap_or_else(|| panic!("{opener} is in the script"))
            .1;
        // A table assigned to a constant closes with `];`, one that is a field
        // closes with `],`.
        let end = ["],", "];"]
            .iter()
            .filter_map(|close| body.find(&format!("\n{}{close}", " ".repeat(indent))))
            .min()
            .expect("the table closes");
        body[..end]
            .split("],")
            .filter_map(|entry| {
                let mut parts = Vec::new();
                let mut rest = entry;
                while let Some(start) = rest.find('"') {
                    let after = &rest[start + 1..];
                    let stop = after.find('"')?;
                    parts.push(after[..stop].to_string());
                    rest = &after[stop + 1..];
                }
                (!parts.is_empty()).then_some(parts)
            })
            .collect()
    }

    /// The first value of each entry: the setting name or the option's key.
    fn pairs_of(script: &str, opener: &str) -> Vec<String> {
        table_entries(script, opener)
            .into_iter()
            .map(|entry| entry[0].clone())
            .collect()
    }

    /// A control the page draws must edit a setting the config has: a renamed
    /// field would otherwise be a control with nothing behind it.
    #[test]
    fn every_edited_field_is_a_real_setting() {
        let real = config_paths();
        let edited = edited_fields();
        let missing: Vec<&String> = edited
            .iter()
            .filter(|field| !real.contains(*field))
            .collect();
        assert!(
            missing.is_empty(),
            "these data-field names are not settings in gokeys_core::Config: {missing:?}"
        );
        // 24 settings, from the sheet's own tables: the four Khi gõ rows, the
        // four Gõ nhanh rows, the two Theo ứng dụng rows, the five Sửa lỗi
        // rows, the three Gõ tắt rows, the two hold chords, the three Hệ
        // thống rows, and the toggle chord's own beep bit.
        assert!(
            edited.len() >= 24,
            "the two surfaces edit {} settings; the sheet lists 24",
            edited.len()
        );
    }

    /// Every option of the sentence's pickers and the converter's is a value
    /// `gokeys_core` accepts — no menu entry that saves a string the daemon
    /// would drop.
    #[test]
    fn every_picker_offers_only_values_the_core_takes() {
        use gokeys_core::{CaseChange, Encoding, Method};

        fn names<T: serde::Serialize>(values: &[T]) -> Vec<String> {
            values
                .iter()
                .map(|value| {
                    serde_json::to_value(value)
                        .expect("a setting name serialises")
                        .as_str()
                        .expect("a setting name is a string")
                        .to_string()
                })
                .collect()
        }

        let html = read("ui/index.html");
        // Both pages take their choices from the one table (`copy.js`), so that
        // table is where the offered values are checked.
        let copy = read("ui/copy.js");
        let panel = read("ui/panel.js");
        let _ = &panel;
        assert_eq!(
            pairs_of(&copy, "  method: ["),
            names(&[
                Method::Telex,
                Method::Vni,
                Method::SimpleTelex1,
                Method::SimpleTelex2,
            ])
        );
        assert_eq!(pairs_of(&copy, "  encoding: ["), names(&Encoding::ALL));
        // The panel's pickers are built from the shared table, so the shared
        // table must offer exactly the core's names and nothing else.
        let shared = read("ui/common.js");
        assert_eq!(
            pairs_of(&shared, "const ENCODINGS = ["),
            names(&Encoding::ALL)
        );
        assert_eq!(
            pairs_of(&copy, "    cases: ["),
            names(&[
                CaseChange::None,
                CaseChange::Upper,
                CaseChange::Lower,
                CaseChange::FirstLetter,
                CaseChange::EachWord,
            ])
        );
        assert_eq!(
            pairs_of(&copy, "  language: ["),
            names(&[
                gokeys_core::Language::Vietnamese,
                gokeys_core::Language::English
            ]),
            "the language picker names the two Language variants"
        );
        assert_eq!(
            pairs_of(&copy, "  tone: ["),
            vec!["old".to_string(), "modern".to_string()],
            "the tone picker is the modern_orthography flag, not an enum"
        );
        let _ = (&html, options_of);
    }

    /// The three hints that were once wrong are printed exactly as the engine
    /// test proves them (`mod hints`), on both surfaces.
    #[test]
    fn the_checked_hints_are_the_ones_on_screen() {
        // Both surfaces print their explanations from the one table (`copy.js`),
        // so the words live there once.
        let copy = read("ui/copy.js");
        for hint in [
            "Dấu nằm yên ở chữ vừa đặt. hoafn → hòan; khi tắt: hoàn",
            "Gõ windows vẫn ra windows, không thành ưindows",
            "f → ph, j → gi. Với VNI: w → qu",
        ] {
            assert!(copy.contains(hint), "ui/copy.js is missing {hint:?}");
        }
    }

    /// A live panel repaints only when what it draws changed; the old-engine
    /// pause is drawn on its first page, so a change to it has to be in that
    /// comparison or the notice outlives the app it names.
    #[test]
    fn the_panel_repaints_when_the_old_engine_pause_changes() {
        let script = read("ui/panel.js");
        let signature = script
            .split_once("function signature() {")
            .expect("ui/panel.js has a signature()")
            .1;
        let signature = &signature[..signature.find("}").expect("it closes")];
        assert!(
            signature.contains("paused_by_engine"),
            "the panel's repaint signature leaves out daemon.paused_by_engine: {signature}"
        );
    }

    /// The design's sample data is not part of the product: a name, an address
    /// and a count that shipped once as if they were live are banned from every
    /// shipped file, and the design's `data.js` is not among them.
    #[test]
    fn no_sample_text_ships() {
        const BANNED: [&str; 3] = ["Tern", "Số 12 ngõ", "18.234"];
        for path in SHIPPED {
            let text = read(path);
            for word in BANNED {
                assert!(
                    !text.contains(word),
                    "{path} still carries the design's sample {word:?}"
                );
            }
        }
        assert!(
            !read("ui/index.html").contains("data.js")
                && !read("ui/panel.html").contains("data.js"),
            "the pages must not load the design's sample data"
        );
    }

    /// The old window — a sidebar, a page file per tab, its own stylesheet — is
    /// gone, not sitting beside the new one.
    #[test]
    fn the_old_window_is_gone() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        assert!(!root.join("pages").exists(), "old page files still ship");
        assert!(
            !root.join("app.css").exists(),
            "the old stylesheet still ships"
        );
        let index = read("ui/index.html");
        assert!(
            !index.contains("data-page"),
            "the old routing is still in the markup"
        );
        assert!(
            index.contains("data-nav"),
            "the sidebar's own navigation is missing"
        );
    }

    /// The stub view the checks lay out must be the real default config, so a
    /// renamed field cannot hide: if `gokeys_core::Config` and the fixture
    /// disagree, this fails and the fixture is regenerated from the type.
    ///
    ///     cargo run -q -p gokeys-settings --example stub-config > apps/settings/stub-config.json
    #[test]
    fn the_layout_fixture_is_the_real_default_config() {
        let fixture: serde_json::Value =
            serde_json::from_str(&read("stub-config.json")).expect("stub-config.json is JSON");
        let real = serde_json::to_value(Config::default()).expect("the default config serialises");
        assert_eq!(
            fixture, real,
            "apps/settings/stub-config.json is stale: \
             regenerate it with `cargo run -q -p gokeys-settings --example stub-config`"
        );
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn a_bare_launch_opens_the_window_at_the_top() {
        assert_eq!(
            super::launch_from(args(&[])),
            Ok(super::Launch::Page(String::new()))
        );
    }

    #[test]
    fn the_page_argument_keeps_its_old_keys() {
        for (key, page) in [
            ("go-tat", "go-tat"),
            ("macros", "go-tat"),
            ("gõ tắt", "go-tat"),
            ("phim-tat", "phim-tat"),
            ("quyen-truy-cap", "may"),
            ("cai-dat", ""),
        ] {
            assert_eq!(
                super::launch_from(args(&["--page", key])),
                Ok(super::Launch::Page(page.to_string())),
                "the menu's {key}"
            );
        }
        assert_eq!(
            super::launch_from(args(&["--page=chuyen-ma"])),
            Ok(super::Launch::Page("chuyen-ma".to_string()))
        );
    }

    #[test]
    fn a_background_launch_opens_no_window() {
        assert_eq!(
            super::launch_from(args(&["--background"])),
            Ok(super::Launch::Background)
        );
        // Nothing else is allowed to ride along: a window and no window in the
        // same launch is a typo, not a request.
        assert!(super::launch_from(args(&["--background", "--page", "go-tat"])).is_err());
        assert!(super::launch_from(args(&["--background", "--wat"])).is_err());
    }

    #[test]
    fn the_panel_is_never_a_command_line_argument() {
        // The click reaches the app on `window.sock`, not through argv.
        assert!(super::launch_from(args(&["--panel", "1", "2", "3", "4"])).is_err());
        assert!(super::launch_from(args(&["--ack", "/tmp/x"])).is_err());
    }
}

#[cfg(test)]
mod hints {
    use gokeys_core::{Config, Method};

    /// Each hint on the page is an example a person can type. These run the
    /// example through the real engine with the setting off and on, so the words
    /// on screen cannot drift from what the setting does.
    ///
    /// A word ends with a space, the way a person types it: the quick-consonant
    /// and wrong-spelling checks run at a word break, not on every key.
    fn typed(config: &Config, keys: &str) -> String {
        // A rewrite at a word break eats the break; the trailing space is not
        // part of the example's words either way.
        crate::typing::replay(config, keys)
            .output
            .trim_end()
            .to_string()
    }

    /// `free_mark`: "Dấu đứng yên khi gõ tiếp: hoafn ra hòan, không phải hoàn".
    #[test]
    fn the_free_mark_hint_is_true() {
        let base = Config::default();
        assert_eq!(
            typed(
                &Config {
                    free_mark: true,
                    ..base.clone()
                },
                "hoafn"
            ),
            "hòan",
            "with Bỏ dấu tự do on, the mark stays where it was typed"
        );
        assert_eq!(
            typed(
                &Config {
                    free_mark: false,
                    ..base
                },
                "hoafn"
            ),
            "hoàn",
            "with it off, the mark moves to the right vowel"
        );
    }

    /// `restore_if_wrong_spelling`: "Gõ windows vẫn ra windows, không thành
    /// ưindows".
    #[test]
    fn the_restore_hint_is_true() {
        let base = Config::default();
        assert_eq!(
            typed(
                &Config {
                    restore_if_wrong_spelling: true,
                    ..base.clone()
                },
                "windows "
            ),
            "windows",
            "with Khôi phục từ sai on, the raw keys come back"
        );
        assert_eq!(
            typed(
                &Config {
                    restore_if_wrong_spelling: false,
                    ..base
                },
                "windows "
            ),
            "ưindows",
            "with it off, w is still transformed"
        );
    }

    /// `quick_start_consonant`: "f ra ph, j ra gi. Với VNI, w ra qu". In Telex
    /// `wa` is always "ưa", which is why the hint names VNI.
    #[test]
    fn the_quick_start_hint_is_true() {
        let base = Config::default();
        let telex = |keys: &str, on: bool| {
            typed(
                &Config {
                    quick_start_consonant: on,
                    ..base.clone()
                },
                keys,
            )
        };
        assert_eq!(telex("fa ", true), "pha");
        assert_eq!(telex("ja ", true), "gia");
        assert_eq!(telex("fa ", false), "fa");
        assert_eq!(telex("ja ", false), "ja");
        assert_eq!(telex("wa ", true), "ưa", "Telex w is always ư");
        assert_eq!(telex("wa ", false), "ưa");

        let vni = |on: bool| {
            typed(
                &Config {
                    method: Method::Vni,
                    quick_start_consonant: on,
                    ..base.clone()
                },
                "wa ",
            )
        };
        assert_eq!(vni(true), "qua", "VNI w is qu when the option is on");
        assert_eq!(vni(false), "wa");
    }
}
