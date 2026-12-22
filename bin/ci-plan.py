"""Select CI suites from both sides of the PR diff."""

import os
import subprocess


JS_DEPENDENCIES = {"package.json", "package-lock.json", "bun.lock", "flatpak/node-sources.json"}
FRONTEND_FILES = JS_DEPENDENCIES | {
    ".prettierignore", ".prettierrc", "components.json", "eslint.config.js",
    "svelte.config.js", "tsconfig.json", "vite.config.js", "vitest.config.ts",
}


def is_frontend(path: str) -> bool:
    if path == "src/lib/bindings.ts":
        return False
    return path in FRONTEND_FILES or path.startswith(("src/", "tests/frontend/", "static/"))


PACKAGE_FILES = {
    ".gitmodules", "LICENSE", "Cargo.lock", "Cargo.toml",
    "package.json", "package-lock.json", "bun.lock", "rust-toolchain.toml",
    "vite.config.js", "svelte.config.js", "crates/gr-tauri/Cargo.toml",
    "crates/gr-tauri/build.rs", "crates/gr-os-windows/src/store_updates.rs",
    "bin/ci-plan.py", "bin/test-ci-plan.py", "bin/set-test-updater-key.ps1",
    "sonar-backend.properties", "sonar-project.properties",
}

PACKAGE_PREFIXES = (
    ".github/", ".cargo/", "flatpak/", "modules/", "crates/gr-tauri/msix/",
    "crates/gr-tauri/nsis/", "crates/gr-tauri/tauri.", "crates/gr-update/",
    "crates/gr-tauri/src/app_update", "crates/gr-core/src/app_update",
    "crates/gr-tauri/src/commands/app_update", "crates/gr-tauri/icons/",
    "crates/gr-tauri/capabilities/", "resources/",
)


def needs_packages(path: str) -> bool:
    if path.startswith("bin/") and any(word in path for word in ("release", "flatpak", "update-manifest")):
        return True
    return path in PACKAGE_FILES or path.startswith(PACKAGE_PREFIXES)


def plan(event, ref="", paths=()):
    if event == "workflow_dispatch":
        return "full", True, True
    if event == "push" and ref.startswith("refs/tags/v"):
        # Release builds the real packages after CI.
        return "full", False, False
    if event != "pull_request":
        raise SystemExit(f"Unexpected CI event: {event}")

    code = [p for p in paths if not p.lower().endswith(".md")]
    notes = "CHANGELOG.md" in paths
    if not code and paths:
        return "docs", False, notes
    # The npm cache is generated from package-lock.json. Updating it alongside
    # JS dependencies does not require either native platform or installer.
    if code and all(map(is_frontend, code)):
        return "frontend", False, notes or bool(JS_DEPENDENCIES.intersection(code))
    if any(needs_packages(p) for p in code):
        return "full", True, True
    if code and all(p.startswith("crates/") and p.endswith(".rs") for p in code):
        return "native", False, notes
    return "full", False, notes


if __name__ == "__main__":
    event = os.environ["GITHUB_EVENT_NAME"]
    paths = []
    if event == "pull_request":
        # A rename out of a code directory must still test the deletion.
        diff = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", os.environ["BASE"], "HEAD", "--"]
        )
        paths = [os.fsdecode(path) for path in diff.split(b"\0") if path]
    suite, packages, validate = plan(event, os.environ.get("GITHUB_REF", ""), paths)
    print(f"suite={suite}")
    print(f"packages={str(packages).lower()}")
    print(f"validate={str(validate).lower()}")
