use std::path::{Path, PathBuf};

/// Install prefix (`lib/opus.lib`) of a prebuilt libopus. When set, the CMake
/// build is skipped — CI fetches it from the `native-libs-*` release.
const PREFIX_ENV: &str = "GR_OPUS_PREFIX";

fn main() {
    println!("cargo:rerun-if-env-changed={PREFIX_ENV}");

    let dst = match std::env::var_os(PREFIX_ENV) {
        Some(prefix) => prebuilt_opus(PathBuf::from(prefix)),
        None => build_opus(),
    };

    println!(
        "cargo:rustc-link-search=native={}",
        dst.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=opus");
}

/// Validate a prebuilt libopus prefix, naming the variable on failure.
fn prebuilt_opus(prefix: PathBuf) -> PathBuf {
    let lib_dir = prefix.join("lib");
    if !lib_dir.is_dir() {
        panic!(
            "{PREFIX_ENV}={} has no lib/ directory — expected a libopus install prefix",
            prefix.display()
        );
    }
    println!("cargo:rerun-if-changed={}", lib_dir.display());
    prefix
}

fn build_opus() -> PathBuf {
    // Upstream libopus, pinned as a git submodule (`modules/libopus`, tag
    // `v1.6.1`) rather than copied into the tree — see the root `README.md`.
    // A fresh clone needs `git submodule update --init` before this crate can
    // build.
    let opus_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules/libopus");
    if !opus_src.join("CMakeLists.txt").is_file() {
        panic!(
            "libopus sources are missing at {} — run `git submodule update --init --recursive` (or set {PREFIX_ENV} to a prebuilt libopus)",
            opus_src.display()
        );
    }

    println!("cargo:rerun-if-changed={}", opus_src.display());

    let dst = cmake::Config::new(&opus_src)
        .define("OPUS_BUILD_TESTING", "OFF")
        .define("OPUS_BUILD_PROGRAMS", "OFF")
        .define("OPUS_BUILD_SHARED_LIBRARY", "OFF")
        // GNUInstallDirs picks `lib64` on 64-bit Linux when it cannot identify
        // the distribution, and the Flatpak build sandbox has none of the
        // release files it checks. The archive would then land in
        // `<dst>/lib64` while this script links `<dst>/lib`, which rustc
        // reports as a bare "could not find native static library `opus`".
        // Pin the layout instead of relying on host detection.
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        // This toolchain's `rustc` links the *static* CRT (`/defaultlib:libcmt`
        // in the link line) — libopus's CMake build defaults to the dynamic
        // CRT (`/MD`), which compiles calls like `floor` as DLL-import
        // thunks (`__imp_floor`) that don't exist when linked into a
        // static-CRT binary. Match Rust's model explicitly rather than
        // relying on the default.
        .define("OPUS_STATIC_RUNTIME", "ON")
        // Rust always links the release (non-`d`) MSVC CRT regardless of
        // Cargo profile — a Debug CMake build pulls in debug-CRT-only
        // symbols (e.g. `_CrtDbgReportW`) that don't exist there, so this
        // must be forced to Release independent of `cargo build`/`test`
        // profile.
        .profile("Release")
        .build();

    // Fail here with the path named instead of letting rustc blame the link
    // line when the install layout changes again.
    let lib_dir = dst.join("lib");
    let installed = ["libopus.a", "opus.lib"]
        .iter()
        .any(|archive| lib_dir.join(archive).is_file());
    if !installed {
        panic!(
            "libopus built but installed no static archive in {} — check CMAKE_INSTALL_LIBDIR and libopus's install rules",
            lib_dir.display()
        );
    }
    dst
}
