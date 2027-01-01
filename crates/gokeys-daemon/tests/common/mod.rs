//! A processor over a shared text field, for the tests that type like a person.

#![allow(dead_code)] // Each test file uses its own part.

use std::sync::{Arc, Mutex};

use gokeys_core::{Code, Config, Edit, Ext, Key, Modifiers, Platform};
use gokeys_daemon::processor::Processor;
use gokeys_platform::{Disposition, Injector, KeyProcessor};

/// A new, empty folder of this test's own.
pub fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gokeys-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// The flip chord, `⌃⌥Z`.
pub fn flip_key() -> Key {
    Key::new(Code::Char('z')).with_mods(Modifiers {
        ctrl: true,
        alt: true,
        ..Modifiers::NONE
    })
}

/// The character a key types into the field. A shortcut (Command, Control,
/// Option) types none: the application handles it.
fn typed(key: &Key) -> Option<char> {
    if key.mods.ctrl || key.mods.alt || key.mods.cmd {
        return None;
    }
    match key.code {
        Code::Char(c) => Some(c),
        Code::Space => Some(' '),
        Code::Return => Some('\n'),
        Code::Tab => Some('\t'),
        _ => None,
    }
}

/// One key as a test types it.
pub fn char_key(c: char) -> Key {
    Key::new(match c {
        ' ' => Code::Space,
        '\n' => Code::Return,
        _ => Code::Char(c),
    })
}

/// An injector that applies its edits to a shared text field, the way the probe
/// sink in `gokeys-macos` does: delete, insert, and let a pass-through key
/// through.
#[derive(Default)]
pub struct Field {
    text: Arc<Mutex<String>>,
    /// Refuse every replacement, the way a lost post-event grant does.
    refuse: Arc<Mutex<bool>>,
    /// What was posted, for the assertions about the path.
    posted: Arc<Mutex<Vec<Edit>>>,
    /// The order the field saw: a smart correction, then the key the OS typed
    /// after it. The separator must come second or the correction would delete
    /// text the field does not have.
    log: Arc<Mutex<Vec<String>>>,
}

impl Field {
    fn apply_to(&mut self, edit: &Edit) {
        let mut text = self.text.lock().expect("field");
        match edit {
            Edit::PassThrough { .. } => {}
            Edit::Replace {
                back, text: insert, ..
            }
            | Edit::Macro {
                back, text: insert, ..
            } => {
                for _ in 0..*back {
                    text.pop();
                }
                text.push_str(insert);
            }
        }
    }
}

impl Injector for Field {
    fn apply(&mut self, edit: &Edit) -> bool {
        if *self.refuse.lock().expect("refuse") {
            return false;
        }
        self.log.lock().expect("log").push(format!(
            "post:{}:{}",
            edit.back(),
            edit.text().unwrap_or("")
        ));
        self.apply_to(edit);
        self.posted.lock().expect("posts").push(edit.clone());
        true
    }

    fn replay(&mut self, key: Key) -> bool {
        if *self.refuse.lock().expect("refuse") {
            return false;
        }
        if let Some(c) = typed(&key) {
            self.text.lock().expect("field").push(c);
        }
        true
    }

    fn passed_through(&mut self, key: Key, _ext: Ext) {
        // The OS types the key untouched.
        let mut text = self.text.lock().expect("field");
        match key.code {
            Code::Backspace => {
                text.pop();
            }
            Code::Char(_) | Code::Space | Code::Return | Code::Tab => {
                if let Some(c) = typed(&key) {
                    self.log.lock().expect("log").push(format!("type:{c}"));
                    text.push(c);
                }
            }
            _ => {}
        }
    }
}

/// A processor over a shared field, typed at like a person would.
pub struct World {
    /// The processor under test.
    pub processor: Processor,
    text: Arc<Mutex<String>>,
    refuse: Arc<Mutex<bool>>,
    posted: Arc<Mutex<Vec<Edit>>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl World {
    pub fn new(config: Config) -> Self {
        let text = Arc::new(Mutex::new(String::new()));
        let refuse = Arc::new(Mutex::new(false));
        let posted = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let field = Field {
            text: Arc::clone(&text),
            refuse: Arc::clone(&refuse),
            posted: Arc::clone(&posted),
            log: Arc::clone(&log),
        };
        Self {
            processor: Processor::new(config, Box::new(field)),
            text,
            refuse,
            posted,
            log,
        }
    }

    /// What the field holds now.
    pub fn field(&self) -> String {
        self.text.lock().expect("field").clone()
    }

    /// Keep the OS from posting a replacement: a lost post-event grant.
    pub fn refuse_posts(&self) {
        *self.refuse.lock().expect("refuse") = true;
    }

    pub fn allow_posts(&self) {
        *self.refuse.lock().expect("refuse") = false;
    }

    pub fn posts(&self) -> Vec<Edit> {
        self.posted.lock().expect("posts").clone()
    }

    /// What the field saw, in order: corrections and the characters the OS
    /// typed.
    pub fn log(&self) -> Vec<String> {
        self.log.lock().expect("log").clone()
    }

    pub fn key(&mut self, key: Key) -> Disposition {
        // The injector hears about every key the OS types (`passed_through`,
        // a refused post included), so the field needs no second copy here.
        self.processor.process(key)
    }

    /// Type `text`, one key per character; spaces are Space keys.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(char_key(c));
        }
    }

    pub fn flip(&mut self) -> Disposition {
        self.key(flip_key())
    }
}

pub fn smart_config() -> Config {
    let mut config = Config::legacy_defaults(Platform::MacOs);
    config.smart_typing = true;
    config
}
