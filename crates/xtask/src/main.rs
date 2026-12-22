//! Build orchestration for the hook subsystem.
//!
//! `cargo run -p xtask -- build-hook [--release] [--out <dir>]`
//!   Builds the runtime DLLs + injector exes for both the `x86_64-pc-windows-msvc` and
//!   `i686-pc-windows-msvc` targets and stages them under `<out>/hook/{runtime,injectors}`.
//!   Point the Tauri bundler's resources at `<out>/hook` so the app ships them. Plugins are
//!   **not** bundled — users install them from a repository or import a `.zip`.
//!
//! `cargo run -p xtask -- pack-plugin <game_id> [--release] [--out <dir>]`
//!   Builds a per-game plugin crate and writes `<out>/<game_id>_<arch>.zip` (its
//!   `manifest.json` + the built `.dll`) — the artifact you upload to a repository or import
//!   locally. Defaults `<out>` to `target/plugins`.
//!
//! `cargo run -p xtask -- build-plugins [--release] [--out <dir>]`
//!   Builds every game hook plugin crate found under `gr-hook-plugins-{x64,x86}` and stages
//!   each as a bare `<out>/<game_id>_<arch>/plugin.dll` — no zip, no manifest — ready to drop
//!   straight into a voice pack's plugin slot. Defaults `<out>` to `target/plugins-unpacked`.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const X64_TRIPLE: &str = "x86_64-pc-windows-msvc";
const X86_TRIPLE: &str = "i686-pc-windows-msvc";

/// `(crate name, target triple)` for the fixed (non-plugin) artifacts.
const RUNTIME_CRATES: &[(&str, &str)] = &[
    ("gr-hook-runtime-x64", X64_TRIPLE),
    ("gr-hook-runtime-x86", X86_TRIPLE),
];
const INJECTOR_CRATES: &[(&str, &str)] = &[
    ("gr-hook-injector-x64", X64_TRIPLE),
    ("gr-hook-injector-x86", X86_TRIPLE),
];
/// `(plugin group dir, arch token, target triple)`.
const PLUGIN_GROUPS: &[(&str, &str, &str)] = &[
    ("crates/gr-hook-plugins-x64", "x64", X64_TRIPLE),
    ("crates/gr-hook-plugins-x86", "x86", X86_TRIPLE),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build-hook") => build_hook(&args[1..]),
        Some("pack-plugin") => pack_plugin(&args[1..]),
        Some("build-plugins") => build_plugins(&args[1..]),
        _ => {
            eprintln!(
                "usage:\n  \
                 cargo run -p xtask -- build-hook [--release] [--out <dir>]\n  \
                 cargo run -p xtask -- pack-plugin <game_id> [--release] [--out <dir>]\n  \
                 cargo run -p xtask -- build-plugins [--release] [--out <dir>]"
            );
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("xtask: {e}");
        std::process::exit(1);
    }
}

/// Builds + stages the generic machinery (runtime DLLs + injector exes) shipped by the
/// installer. Plugins are not bundled.
fn build_hook(args: &[String]) -> Result<()> {
    let root = workspace_root()?;
    let release = args.iter().any(|a| a == "--release");
    let out = arg_value(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target").join("hook-resources"));
    let profile = if release { "release" } else { "debug" };

    for (krate, triple) in RUNTIME_CRATES {
        cargo_build(&root, krate, triple, release)?;
    }
    for (krate, triple) in INJECTOR_CRATES {
        cargo_build(&root, krate, triple, release)?;
    }

    let runtime_out = out.join("hook").join("runtime");
    stage(
        &artifact(&root, X64_TRIPLE, profile, "gr_hook_runtime_x64.dll"),
        &runtime_out,
    )?;
    stage(
        &artifact(&root, X86_TRIPLE, profile, "gr_hook_runtime_x86.dll"),
        &runtime_out,
    )?;

    let injectors_out = out.join("hook").join("injectors");
    stage(
        &artifact(&root, X64_TRIPLE, profile, "gr_hook_injector_x64.exe"),
        &injectors_out,
    )?;
    stage(
        &artifact(&root, X86_TRIPLE, profile, "gr_hook_injector_x86.exe"),
        &injectors_out,
    )?;

    println!(
        "staged hook runtime + injectors into {}",
        out.join("hook").display()
    );
    Ok(())
}

/// Builds the plugin crate(s) whose `manifest.json` `game_id` matches, packing each into a
/// `<game_id>_<arch>.zip` (manifest + the single built DLL) for distribution / import.
fn pack_plugin(args: &[String]) -> Result<()> {
    let root = workspace_root()?;
    let game_id = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .ok_or("usage: pack-plugin <game_id> [--release] [--out <dir>]")?;
    let release = args.iter().any(|a| a == "--release");
    let profile = if release { "release" } else { "debug" };
    let out = arg_value(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target").join("plugins"));
    fs::create_dir_all(&out)?;

    let mut packed = 0;
    for (group_dir, arch, triple) in PLUGIN_GROUPS {
        let Some(plugin_dir) = find_plugin_dir(&root, group_dir, &game_id)? else {
            continue;
        };
        let cargo_toml = plugin_dir.join("Cargo.toml");
        let manifest_path = plugin_dir.join("manifest.json");
        let pkg = package_name(&cargo_toml)?;
        cargo_build(&root, &pkg, triple, release)?;

        let dll_name = format!("{}.dll", lib_name(&cargo_toml, &pkg));
        let built = artifact(&root, triple, profile, &dll_name);
        if !built.is_file() {
            return Err(format!("expected built plugin DLL not found: {}", built.display()).into());
        }

        let zip_path = out.join(format!("{game_id}_{arch}.zip"));
        write_plugin_zip(&zip_path, &manifest_path, &dll_name, &built)?;
        packed += 1;
    }

    if packed == 0 {
        return Err(format!("no plugin crate found for game_id `{game_id}`").into());
    }
    println!("packed {packed} plugin zip(s) into {}", out.display());
    Ok(())
}

/// Finds the crate directory under `group_dir` whose `manifest.json` declares `game_id`.
fn find_plugin_dir(root: &Path, group_dir: &str, game_id: &str) -> Result<Option<PathBuf>> {
    Ok(list_plugin_dirs(root, group_dir)?
        .into_iter()
        .find(|(_, id)| id == game_id)
        .map(|(dir, _)| dir))
}

/// Lists every crate directory under `group_dir` that has a `manifest.json`, paired with its
/// declared `game_id`.
fn list_plugin_dirs(root: &Path, group_dir: &str) -> Result<Vec<(PathBuf, String)>> {
    let dir = root.join(group_dir);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut plugins = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let plugin_dir = entry?.path();
        let manifest_path = plugin_dir.join("manifest.json");
        if !manifest_path.is_file() {
            continue;
        }
        let meta: Value = serde_json::from_str(&fs::read_to_string(&manifest_path)?)?;
        let Some(game_id) = meta["game_id"].as_str() else {
            continue;
        };
        plugins.push((plugin_dir, game_id.to_owned()));
    }
    Ok(plugins)
}

/// Builds every game hook plugin crate found under both plugin groups and stages each as a
/// bare `<out>/<game_id>_<arch>/plugin.dll` — no zip, no manifest — for dropping straight
/// into a voice pack's plugin slot.
fn build_plugins(args: &[String]) -> Result<()> {
    let root = workspace_root()?;
    let release = args.iter().any(|a| a == "--release");
    let profile = if release { "release" } else { "debug" };
    let out = arg_value(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target").join("plugins-unpacked"));

    let mut built = 0;
    for (group_dir, arch, triple) in PLUGIN_GROUPS {
        for (plugin_dir, game_id) in list_plugin_dirs(&root, group_dir)? {
            let cargo_toml = plugin_dir.join("Cargo.toml");
            let pkg = package_name(&cargo_toml)?;
            cargo_build(&root, &pkg, triple, release)?;

            let dll_name = format!("{}.dll", lib_name(&cargo_toml, &pkg));
            let built_dll = artifact(&root, triple, profile, &dll_name);
            if !built_dll.is_file() {
                return Err(format!(
                    "expected built plugin DLL not found: {}",
                    built_dll.display()
                )
                .into());
            }

            let dest_dir = out.join(format!("{game_id}_{arch}"));
            fs::create_dir_all(&dest_dir)?;
            let dest = dest_dir.join("plugin.dll");
            fs::copy(&built_dll, &dest)?;
            println!("staged {}", dest.display());
            built += 1;
        }
    }

    if built == 0 {
        return Err("no plugin crates found under gr-hook-plugins-{x64,x86}".into());
    }
    println!("built {built} plugin DLL(s) into {}", out.display());
    Ok(())
}

/// Writes a plugin package `.zip`: `manifest.json` verbatim + the single `.dll` (stored,
/// no compression — the host reads the manifest in place and extracts the DLL once).
fn write_plugin_zip(
    zip_path: &Path,
    manifest_path: &Path,
    dll_name: &str,
    dll_src: &Path,
) -> Result<()> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut zip = ZipWriter::new(File::create(zip_path)?);
    zip.start_file("manifest.json", options)?;
    zip.write_all(&fs::read(manifest_path)?)?;
    zip.start_file(dll_name, options)?;
    zip.write_all(&fs::read(dll_src)?)?;
    zip.finish()?;
    println!("packed {}", zip_path.display());
    Ok(())
}

/// Fails early when a cross target's `rust-std` is missing, rather than letting `cargo build`
/// die a hundred lines deep in a dependency with "can't find crate for `core`".
///
/// `rust-toolchain.toml` lists both Windows triples, so rustup installs them on its own for
/// anyone whose toolchain it manages — this only catches the setups it doesn't (a distro or
/// hand-built rustc, `RUSTUP_TOOLCHAIN` pointing elsewhere), where the fix has to be manual.
fn ensure_target_installed(triple: &str) -> Result<()> {
    let Ok(out) = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
    else {
        return Ok(()); // No rustup — not our toolchain to diagnose.
    };
    if !out.status.success() {
        return Ok(());
    }
    if String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line.trim() == triple)
    {
        return Ok(());
    }
    Err(format!("target `{triple}` is not installed — run `rustup target add {triple}` (`rust-toolchain.toml` lists it, so this usually means rustup is not managing the active toolchain)").into())
}

fn cargo_build(root: &Path, pkg: &str, triple: &str, release: bool) -> Result<()> {
    ensure_target_installed(triple)?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut cmd = Command::new(cargo);
    cmd.current_dir(root)
        .args(["build", "-p", pkg, "--target", triple]);
    if release {
        cmd.arg("--release");
    }
    println!("building {pkg} for {triple}");
    let status = cmd.status()?;
    if !status.success() {
        return Err(format!("`cargo build -p {pkg} --target {triple}` failed").into());
    }
    Ok(())
}

fn artifact(root: &Path, triple: &str, profile: &str, file: &str) -> PathBuf {
    root.join("target").join(triple).join(profile).join(file)
}

fn stage(src: &Path, dest_dir: &Path) -> Result<()> {
    if !src.is_file() {
        return Err(format!("expected artifact not found: {}", src.display()).into());
    }
    fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(src.file_name().ok_or("artifact has no file name")?);
    fs::copy(src, &dest)?;
    println!("staged {}", dest.display());
    Ok(())
}

fn package_name(cargo_toml: &Path) -> Result<String> {
    let text = fs::read_to_string(cargo_toml)?;
    let value: toml::Value = toml::from_str(&text)?;
    value
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: missing package.name", cargo_toml.display()).into())
}

/// The built cdylib's file stem: `[lib].name` if set, else the package name with `-`→`_`.
fn lib_name(cargo_toml: &Path, pkg: &str) -> String {
    if let Ok(text) = fs::read_to_string(cargo_toml) {
        if let Ok(value) = toml::from_str::<toml::Value>(&text) {
            if let Some(name) = value
                .get("lib")
                .and_then(|l| l.get("name"))
                .and_then(|n| n.as_str())
            {
                return name.to_owned();
            }
        }
    }
    pkg.replace('-', "_")
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn workspace_root() -> Result<PathBuf> {
    // CARGO_MANIFEST_DIR is `<root>/crates/xtask`.
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| "could not locate workspace root".into())
}
