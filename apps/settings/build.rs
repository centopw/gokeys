fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=ui/index.html");

    // Only when the shell is enabled: tauri-build needs tauri.conf.json, the
    // icons and the front-end dist directory, and would fail the whole workspace
    // build on a machine that has none of the Tauri tooling.
    #[cfg(feature = "tauri-app")]
    tauri_build::build();
}
