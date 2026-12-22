"""Select package rehearsals from the PR diff. Test suites always run."""

import os
import subprocess


PACKAGE_FILES = {
    ".gitmodules", "CHANGELOG.md", "LICENSE", "Cargo.lock", "Cargo.toml",
    "package.json", "package-lock.json", "bun.lock", "rust-toolchain.toml",
    "vite.config.js", "svelte.config.js", "crates/gr-tauri/Cargo.toml",
    "crates/gr-tauri/build.rs", "crates/gr-os-windows/src/store_updates.rs",
    "bin/ci-plan.py", "bin/set-test-updater-key.ps1",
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


if __name__ == "__main__":
    event = os.environ["GITHUB_EVENT_NAME"]
    if event == "workflow_dispatch":
        packages = True
    elif event == "push" and os.environ["GITHUB_REF"].startswith("refs/tags/v"):
        # Release calls CI for the tagged commit and handles packaging itself.
        packages = False
    elif event == "pull_request":
        diff = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", os.environ["BASE"], "HEAD", "--"]
        )
        packages = any(needs_packages(os.fsdecode(path)) for path in diff.split(b"\0") if path)
    else:
        raise SystemExit(f"Unexpected CI event: {event}")
    print(f"packages={str(packages).lower()}")
