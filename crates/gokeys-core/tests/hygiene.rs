//! Hygiene rules for the engine crate: it must never write anything but the
//! edit a key produces.
//!
//! A `println!`/`eprintln!`/`dbg!` in the engine would land in the daemon's log
//! and contain what the person types — their passwords, their messages. It is
//! also how a debugging session leaks into a release. The scan below is a test
//! so it runs on every `cargo test`, not only when someone remembers to grep.

use std::path::Path;

/// Every `.rs` file under `src/`, recursively.
fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("src is readable") {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_engine_crate_never_prints() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(!files.is_empty(), "no sources found under {root:?}");

    let mut offenders = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("a UTF-8 source file");
        for (line, source) in text.lines().enumerate() {
            // `println!`/`dbg!`/`eprintln!` as macro invocations, not as words
            // in a doc comment about them.
            for bad in [
                "println!",
                "eprintln!",
                "dbg!",
                "print!",
                "write!",
                "writeln!",
            ] {
                if let Some(at) = source.find(bad) {
                    // A doc or line comment is fine: format descriptions name
                    // `println!` on purpose.
                    let before = &source[..at];
                    let commented = before.trim_start().starts_with("//") || before.contains("// ");
                    if !commented {
                        offenders.push(format!(
                            "{}:{}: {}",
                            file.display(),
                            line + 1,
                            source.trim()
                        ));
                    }
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "the engine must not print (it would log what people type):\n{}",
        offenders.join("\n")
    );
}
