fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    // The whole front end, not just the two HTML files: a font, a stylesheet or
    // a script has to reach the embedded asset map, and `generate_context!`
    // only rebuilds it when the crate itself is recompiled.
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=icons");

    // Only when the shell is enabled: tauri-build needs tauri.conf.json, the
    // icons and the front-end dist directory, and would fail the whole workspace
    // build on a machine that has none of the Tauri tooling.
    //
    // The context is generated here rather than by the `generate_context!` macro
    // for exactly that reason: the build script is rerun when anything under
    // `ui/` changes, so a new page or script is embedded on the next build
    // instead of the next time `main.rs` happens to be touched.
    #[cfg(feature = "tauri-app")]
    if let Err(error) = tauri_build::try_build(
        tauri_build::Attributes::new().codegen(tauri_build::CodegenContext::new()),
    ) {
        panic!("tauri-build failed: {error}");
    }
}
