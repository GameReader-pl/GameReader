#!/usr/bin/env python3
"""Fail when the Flatpak Cargo cache can restore stale native outputs.

The cached release `target/` tree contains MNN and libopus objects built from
the git submodules under `modules/`. Two properties keep a restored tree
honest:

1. The restore step in the Flatpak build workflow is exact-key only. A
   `restore-keys` prefix that omits submodule revisions and build inputs would
   restore a target tree from a different native identity on a miss. The
   workflow lives at `.github/workflows/flatpak-build.yml` (manual or called by
   CI and Release). This checker also accepts a parked copy
   under `.github/disabled-workflows/` and requires exactly one.
2. `flatpak/pl.gamereader.GameReader.yml` normalizes only `cargo/vendor`
   mtimes. Cargo's `rerun-if-changed` and CMake compare timestamps, so a
   changed native source must be seen as newer than the cached object.

The script also runs the manifest's actual normalization command against a
small fixture and compares source/output mtimes the way Cargo does, so the
regression is reproducible without a Flatpak runtime or an application build.

Usage:
    python3 bin/check-flatpak-cache.py
    python3 bin/check-flatpak-cache.py --self-test
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "flatpak" / "pl.gamereader.GameReader.yml"
MNN_BUILD_SCRIPT = ROOT / "crates" / "gr-ocr-mnn" / "build.rs"

CACHE_STEP = "Restore the Flatpak Cargo cache"
CACHE_KEY_INPUTS = (
    "'Cargo.lock'",
    "'Cargo.toml'",
    "'.cargo/config.toml'",
    "'rust-toolchain.toml'",
    "'package-lock.json'",
    "'flatpak/pl.gamereader.GameReader.yml'",
    "'crates/**/build.rs'",
    "'crates/gr-ocr-mnn/cpp/**'",
)


def workflow_locations(root: Path) -> tuple[Path, Path]:
    """Active and parked locations of the Flatpak build workflow."""
    return (
        root / ".github" / "workflows" / "flatpak-build.yml",
        root / ".github" / "disabled-workflows" / "flatpak-build.yml",
    )


def discover_workflow(root: Path) -> Path:
    """Return the single checked-in Flatpak build workflow.

    The packaging recipe is shared by the CI and release workflows. If packaging
    is parked again it can be moved under `.github/disabled-workflows/`; both
    locations are legitimate, but a tree with both files or neither has lost
    or duplicated the pipeline. Reject both states with the expected paths
    instead of failing on a hard-coded one.
    """
    active, parked = workflow_locations(root)
    existing = [path for path in (active, parked) if path.is_file()]
    candidates = ", ".join(str(path.relative_to(root)) for path in (active, parked))
    if len(existing) == 1:
        return existing[0]
    if not existing:
        raise FileNotFoundError(
            f"Flatpak build workflow not found; expected exactly one of: {candidates}"
        )
    raise RuntimeError(
        f"ambiguous Flatpak build workflow: both {candidates} exist; "
        "keep exactly one"
    )


def self_test_workflow_discovery() -> None:
    """Exercise active, parked, absent and ambiguous workflow trees."""
    with tempfile.TemporaryDirectory(prefix="gamereader-flatpak-workflow-") as tmp:
        root = Path(tmp)
        active, parked = workflow_locations(root)
        try:
            discover_workflow(root)
        except FileNotFoundError:
            pass
        else:
            raise AssertionError("missing workflow was not rejected")

        active.parent.mkdir(parents=True)
        active.write_text("name: Flatpak build\n", encoding="utf-8")
        assert discover_workflow(root) == active

        parked.parent.mkdir(parents=True)
        parked.write_text("name: Flatpak build\n", encoding="utf-8")
        try:
            discover_workflow(root)
        except RuntimeError:
            pass
        else:
            raise AssertionError("ambiguous workflow locations were not rejected")

        active.unlink()
        assert discover_workflow(root) == parked

    print("flatpak workflow discovery OK: active, parked, absent, ambiguous")


def fail(errors: list[str], summary: str) -> None:
    if not errors:
        print(f"flatpak cache compatibility OK: {summary}")
        return
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    raise SystemExit(1)


def named_step(text: str, name: str) -> str | None:
    """Return one YAML step block, using its list-item indentation as the end."""
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if line.strip() != f"- name: {name}":
            continue
        indent = len(line) - len(line.lstrip(" "))
        block = []
        for candidate in lines[index:]:
            stripped = candidate.strip()
            candidate_indent = len(candidate) - len(candidate.lstrip(" "))
            if block and stripped and candidate_indent == indent and stripped.startswith("- "):
                break
            block.append(candidate)
        return "\n".join(block)
    return None


def normalization_command(manifest: str) -> str | None:
    commands = [
        line.strip()[2:]
        for line in manifest.splitlines()
        if line.strip().startswith("- find ") and "touch" in line
    ]
    if len(commands) > 1:
        return None
    return commands[0] if commands else None


def cargo_reuses_cached_object(source_mtime: float, object_mtime: float) -> bool:
    """Cargo/CMake treat an input at or below the output mtime as unchanged."""
    return source_mtime <= object_mtime


def run_normalization_fixture(command: str, errors: list[str]) -> None:
    with tempfile.TemporaryDirectory(prefix="gamereader-flatpak-cache-") as tmp:
        fixture = Path(tmp)
        vendor = fixture / "cargo" / "vendor" / "example" / "lib.rs"
        vendor.parent.mkdir(parents=True)
        vendor.write_text("// vendored crate\n", encoding="utf-8")

        mnn_source = fixture / "modules" / "MNN" / "CMakeLists.txt"
        opus_source = fixture / "modules" / "libopus" / "CMakeLists.txt"
        for source in (mnn_source, opus_source):
            source.parent.mkdir(parents=True)
            source.write_text("cmake_minimum_required(VERSION 3.20)\n", encoding="utf-8")

        cached_object = fixture / "cached" / "MNN" / "CMakeFiles" / "MNN.dir" / "core.o"
        cached_object.parent.mkdir(parents=True)
        cached_object.write_bytes(b"cached native object")

        # The cache entry was produced by an earlier run; the checkout/update
        # of a changed submodule happened after it.
        now = time.time()
        object_mtime = now - 3600
        os.utime(cached_object, (object_mtime, object_mtime))
        for source in (mnn_source, opus_source):
            os.utime(source, (now, now))

        result = subprocess.run(
            ["sh", "-c", command],
            cwd=fixture,
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if result.returncode != 0:
            errors.append(f"manifest normalization command failed: {command}")
            return

        if int(vendor.stat().st_mtime) != 0:
            errors.append(
                "manifest did not normalize cargo/vendor mtimes to epoch zero; "
                f"got {vendor.stat().st_mtime}"
            )

        for source in (mnn_source, opus_source):
            source_mtime = source.stat().st_mtime
            if source_mtime <= object_mtime:
                errors.append(
                    f"manifest normalization made {source.relative_to(fixture)} "
                    "older than the cached native object; a changed submodule "
                    "revision would reuse stale MNN/libopus code"
                )
            if cargo_reuses_cached_object(source_mtime, object_mtime):
                errors.append(
                    f"fixture: {source.relative_to(fixture)} is still considered "
                    "fresh after the manifest normalization command"
                )

        # Model the supported case explicitly: an unchanged source is older
        # than its object and Cargo reuses the artifact.
        if not cargo_reuses_cached_object(1000.0, 2000.0):
            errors.append("fixture: unchanged native input was incorrectly treated as stale")

        # And the old, unsafe case: epoch-zero source vs. a newer object is
        # exactly what silently reused stale native code.
        if not cargo_reuses_cached_object(0.0, object_mtime):
            errors.append("fixture: epoch-zero source no longer models the unsafe reuse case")


def check_workflow(text: str, errors: list[str]) -> None:
    step = named_step(text, CACHE_STEP)
    if step is None:
        errors.append(f"workflow has no '{CACHE_STEP}' step")
        return
    if not re.search(r"uses: actions/cache/restore@[0-9a-f]{40}\b", step):
        errors.append(f"'{CACHE_STEP}' must pin actions/cache/restore to a commit")
    if "restore-keys" in step:
        errors.append(
            f"'{CACHE_STEP}' has a restore-keys fallback; a prefix that drops the "
            "submodule/build-input identity can restore incompatible native outputs"
        )
    for key_input in CACHE_KEY_INPUTS:
        if key_input not in step:
            errors.append(f"'{CACHE_STEP}' key is missing {key_input}")
    for expression in ("env.GR_CARGO_LTO", "steps.submodules.outputs.sha"):
        if expression not in step:
            errors.append(f"'{CACHE_STEP}' key is missing {expression}")


def check_manifest(text: str, errors: list[str]) -> str | None:
    command = normalization_command(text)
    if command is None:
        errors.append("manifest must contain exactly one `find ... touch` normalization command")
        return None
    if "cargo/vendor" not in command:
        errors.append("manifest normalization command does not cover cargo/vendor")
    if "modules" in command:
        errors.append(
            "manifest normalizes native module mtimes; changed MNN/libopus sources "
            "can then look older than restored objects"
        )
    return command


def check_mnn_build_script(text: str, errors: list[str]) -> None:
    """A local .cpp edit must rerun CMake, not only a CMakeLists change."""
    tracks_whole_tree = re.search(
        r'rerun-if-changed=\{\}"[^\n]*mnn_src\.display\(\)', text
    )
    if tracks_whole_tree is None:
        errors.append(
            "crates/gr-ocr-mnn/build.rs must emit rerun-if-changed for the whole "
            "MNN tree (mnn_src), so a local source edit reruns CMake"
        )


def check_exact_key_rejects_changed_native_revision(errors: list[str]) -> None:
    def key(submodule_sha: str) -> str:
        return f"flatpak-cargo-Linux-X64-false-lock-and-build-inputs-{submodule_sha}"

    unchanged = key("22244de5a79bd1d6d623c32e72bf1954b56235be")
    changed = key("0000000000000000000000000000000000000000")
    if unchanged != key("22244de5a79bd1d6d623c32e72bf1954b56235be"):
        errors.append("exact cache key is not stable for unchanged native inputs")
    if changed == unchanged:
        errors.append("exact cache key does not include the native submodule revision")
    # `check_workflow` rejects any restore-keys fallback, so the changed key
    # above has no prefix it could match.


def main() -> None:
    if sys.argv[1:] == ["--self-test"]:
        self_test_workflow_discovery()
        return
    if sys.argv[1:]:
        print(
            "usage: python3 bin/check-flatpak-cache.py [--self-test]",
            file=sys.stderr,
        )
        raise SystemExit(2)

    errors: list[str] = []
    try:
        workflow = discover_workflow(ROOT).read_text(encoding="utf-8")
    except (OSError, RuntimeError) as error:
        errors.append(str(error))
    else:
        check_workflow(workflow, errors)
    manifest = MANIFEST.read_text(encoding="utf-8")

    command = check_manifest(manifest, errors)
    if command is not None:
        run_normalization_fixture(command, errors)
    check_mnn_build_script(MNN_BUILD_SCRIPT.read_text(encoding="utf-8"), errors)
    check_exact_key_rejects_changed_native_revision(errors)

    fail(
        errors,
        "exact-key restore only, native modules keep real mtimes, "
        "changed native revision cannot reuse cached objects",
    )


if __name__ == "__main__":
    main()
