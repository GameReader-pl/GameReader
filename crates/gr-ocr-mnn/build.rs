use std::path::{Path, PathBuf};

/// Install prefix (`lib/MNN.lib` + `include/`) of a prebuilt MNN. When set, the
/// CMake build is skipped — CI fetches it from the `native-libs-*` release.
const PREFIX_ENV: &str = "GR_MNN_PREFIX";

fn main() {
    println!("cargo:rerun-if-env-changed={PREFIX_ENV}");

    let shim_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("cpp");
    println!("cargo:rerun-if-changed={}", shim_dir.display());

    let mnn_prefix = match std::env::var_os(PREFIX_ENV) {
        Some(prefix) => prebuilt_mnn(PathBuf::from(prefix)),
        None => {
            // Upstream MNN, pinned as a git submodule (`modules/MNN`, tag
            // `3.6.2`) rather than copied into the tree — see the root
            // `README.md`. A fresh clone needs `git submodule update --init`
            // before this crate can build.
            let mnn_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules/MNN");
            if !mnn_src.join("CMakeLists.txt").is_file() {
                panic!(
                    "MNN sources are missing at {} — run `git submodule update --init --recursive` (or set {PREFIX_ENV} to a prebuilt MNN)",
                    mnn_src.display()
                );
            }
            // Track the whole upstream tree, not just CMakeLists.txt: a
            // restored or extracted target tree can hold objects newer than a
            // changed MNN source, and Cargo would then leave the old CMake
            // output in place. A local edit to one .cpp must rerun the build
            // script for the same reason.
            println!("cargo:rerun-if-changed={}", mnn_src.display());
            build_mnn(&mnn_src)
        }
    };
    build_shim(&shim_dir, &mnn_prefix);

    println!(
        "cargo:rustc-link-search=native={}",
        mnn_prefix.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=MNN");
    link_cxx_runtime();
}

/// Validate a prebuilt MNN prefix. Fails here with the variable named, rather
/// than later as an opaque linker or missing-header error.
fn prebuilt_mnn(prefix: PathBuf) -> PathBuf {
    let header = prefix.join("include/MNN/Interpreter.hpp");
    if !header.is_file() {
        panic!(
            "{PREFIX_ENV}={} has no include/MNN/Interpreter.hpp — expected an MNN install prefix",
            prefix.display()
        );
    }
    println!("cargo:rerun-if-changed={}", header.display());
    prefix
}

/// Configure and build MNN itself. Everything not on the CPU inference path is
/// switched off — `MNN_BUILD_TOOLS` in particular defaults to ON upstream and
/// would build a pile of executables we never ship.
fn build_mnn(src: &Path) -> PathBuf {
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let x86 = matches!(
        std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
        Ok("x86_64") | Ok("x86")
    );

    let mut cfg = cmake::Config::new(src);
    cfg
        // One static archive linked straight into the exe. `MNN_SEP_BUILD`
        // only applies to shared builds, but upstream defaults it ON, so it is
        // set explicitly rather than left to interact with the shared flag.
        .define("MNN_BUILD_SHARED_LIBS", "OFF")
        .define("MNN_SEP_BUILD", "OFF")
        // Nothing but the inference path. Upstream defaults TOOLS to ON.
        .define("MNN_BUILD_TOOLS", "OFF")
        .define("MNN_BUILD_CONVERTER", "OFF")
        .define("MNN_BUILD_QUANTOOLS", "OFF")
        .define("MNN_BUILD_DEMO", "OFF")
        .define("MNN_BUILD_TEST", "OFF")
        .define("MNN_BUILD_BENCHMARK", "OFF")
        .define("MNN_JNI", "OFF")
        // The GPU belongs to the game we are reading subtitles out of; a
        // contended GPU backend would be slower and less predictable than the
        // CPU one. No OpenCL/Vulkan/Metal/CUDA.
        .define("MNN_OPENCL", "OFF")
        .define("MNN_VULKAN", "OFF")
        .define("MNN_METAL", "OFF")
        .define("MNN_CUDA", "OFF")
        // MNN's own thread pool rather than OpenMP — no libomp to redistribute
        // and no interaction with rayon's pool elsewhere in the workspace.
        .define("MNN_USE_THREAD_POOL", "ON")
        .define("MNN_OPENMP", "OFF")
        // Required for weight-quantised (int8) models, which the model
        // conversion script emits as one of its variants.
        .define("MNN_LOW_MEMORY", "ON")
        // Rust always links the release (non-`d`) MSVC CRT regardless of Cargo
        // profile — a Debug CMake build pulls in debug-CRT-only symbols that
        // don't exist there. Same reason gr-opus/build.rs forces Release.
        .profile("Release");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // MNN's CMakeLists asks for `-std=c++11` and, on Linux, also defines
        // `__STRICT_ANSI__`, but CMake appends its own `-std=gnu++11` after
        // both (CXX_EXTENSIONS defaults ON) and the GNU dialect wins. GCC 16
        // then predefines `__GLIBCXX_TYPE_INT_N_0=__int128` for the GNU
        // dialect, while libstdc++ 16's new strict-mode `std::abs(__int128)`
        // overload is enabled by MNN's manual `__STRICT_ANSI__`. Both expand
        // to the same signature and `<bits/std_abs.h>` fails to compile
        // (Flatpak SDK GCC 16.2). Emit the strict dialect MNN asks for so the
        // macro is not predefined; Windows is MSVC and unaffected.
        cfg.define("CMAKE_CXX_EXTENSIONS", "OFF");
    }

    if x86 {
        // Runtime-dispatched SIMD kernels: MNN selects between SSE/AVX2/AVX512
        // per CPUID at startup, so compiling them costs build time and binary
        // size but never portability.
        //
        // AVX512 is deliberately OFF on non-Windows targets. MNN 3.6.1's
        // AVX512 int8 kernels misdecode Polish diacritics on AMD Zen 4 with
        // GCC 15 (the same model/frame reads `limuzyne` instead of
        // `limuzynę`); AVX2 is correct and still runtime-dispatched. The
        // defect was observed on 3.6.1, so the Linux default stays AVX2 until
        // 3.6.2's int8 path is re-checked. Windows keeps its existing build.
        // Set `GR_MNN_AVX512=1` to opt in for a benchmark/diagnostic build.
        let windows_target = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
        let avx512 = std::env::var("GR_MNN_AVX512")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(windows_target);
        println!("cargo:rerun-if-env-changed=GR_MNN_AVX512");
        cfg.define("MNN_USE_SSE", "ON")
            .define("MNN_AVX2", "ON")
            .define("MNN_AVX512", if avx512 { "ON" } else { "OFF" });
    }

    if msvc {
        // The whole MSVC build links the static CRT (see `.cargo/config.toml`);
        // MNN defaults to /MD, which would collide at link time (LNK2038).
        cfg.define("MNN_WIN_RUNTIME_MT", "ON");
    }

    cfg.build()
}

/// Compile the hand-written C ABI shim over MNN's C++ API.
fn build_shim(shim_dir: &Path, mnn_prefix: &Path) {
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file(shim_dir.join("gr_mnn.cpp"))
        .include(shim_dir)
        .include(mnn_prefix.join("include"))
        // MNN is built with exceptions and RTTI disabled; the shim matches so
        // the two halves agree, and it has no use for either.
        .define("MNN_SHIM_NO_EXCEPTIONS", None)
        // `cc` mirrors Cargo's OPT_LEVEL, so a `tauri dev` build would compile
        // the shim at /Od. It is never the code being debugged.
        .opt_level(3)
        .warnings(false);

    if msvc {
        // `cl` rejects `-std:c++11` outright (its floor is c++14) — leave the
        // MSVC default alone; the shim uses nothing past C++11 anyway.
        build.flag_if_supported("/EHs-c-").flag_if_supported("/GR-");
    } else {
        build
            .std("c++11")
            .flag_if_supported("-fno-exceptions")
            .flag_if_supported("-fno-rtti");
    }

    build.compile("gr_mnn_shim");
}

/// MSVC links the C++ runtime implicitly; every other toolchain needs it named.
fn link_cxx_runtime() {
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match (target_os.as_str(), target_env.as_str()) {
        (_, "msvc") => {}
        ("macos", _) | ("ios", _) => println!("cargo:rustc-link-lib=dylib=c++"),
        _ => println!("cargo:rustc-link-lib=dylib=stdc++"),
    }
}
