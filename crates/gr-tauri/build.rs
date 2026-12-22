fn main() {
    tauri_build::build();

    // Cargo's -tests selector covers integration targets but misses the library
    // test harness. Every executable that links Wry needs Common Controls 6
    // or the Windows loader can fail with 0xC0000139 before main.
    #[cfg(target_env = "msvc")]
    {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' \
             name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
             processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
        // Tauri already supplies the app manifest in the binary's resource.lib.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    }
}
