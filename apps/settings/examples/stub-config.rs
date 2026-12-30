//! Print the shipped default config as the JSON the window's bridge answers.
//!
//! The page scripts (`check-layout.sh`, `check-actions.sh`) build their stubbed
//! `config` from this, not from a hand-written copy: a field renamed in
//! `gokeys_core::Config` then shows up as an empty row in their renders instead
//! of hiding behind a stub that still carried the old name.
//!
//!     cargo run -q -p gokeys-settings --example stub-config

fn main() {
    let config = gokeys_core::Config::default();
    match serde_json::to_string(&config) {
        Ok(json) => println!("{json}"),
        Err(error) => {
            eprintln!("stub-config: cannot serialise the default config: {error}");
            std::process::exit(1);
        }
    }
}
