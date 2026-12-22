//! Regenerates `src/lib/bindings.ts` from the `#[tauri::command]` surface.
//! Run with `bun run bindings` (= `cargo run -p gr-tauri --example export-bindings`).
//!
//! Deliberately an **example**, not a `src/bin/` target: `tauri build` compiles every bin of
//! the app package and the bundler ships all non-main bins as "external binaries", so living
//! under `src/bin/` put a 22 MB copy of this dev-only tool inside the installer. The bundler
//! does not look at `examples/`. Don't move it back.

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo");
    let crate_dir = PathBuf::from(&manifest_dir);
    let workspace_root = crate_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("crate is in <workspace>/crates/<crate>");
    let out_path = workspace_root.join("src/lib/bindings.ts");
    let out_str = out_path.to_str().expect("utf-8 path");
    gr_tauri_lib::export_bindings::export_ts(out_str)
        .expect("failed to export TypeScript bindings");
    println!("wrote {}", out_path.display());
}
