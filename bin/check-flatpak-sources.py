#!/usr/bin/env python3
"""Verify the checked-in Flatpak offline sources cover both lockfiles.

The Flatpak manifest builds with `npm ci --offline` and
`cargo build --locked --offline`. A source list generated from an incomplete
lockfile, or not regenerated after a lockfile change, fails only after the
runner has paid for toolchain setup. This check is offline and runs before the
bundle build.

For npm it also rejects lockfile entries without `resolved`/`integrity`. npm
keeps those entries when `package-lock.json` is generated from a directory
whose `node_modules` was installed by another package manager (Bun), and
`flatpak-node-generator` turns them into unusable local paths instead of cache
sources. Regenerate the lockfile from an empty directory in that case.

For cargo it verifies every registry crate in `Cargo.lock` has a vendored
archive plus its `.cargo-checksum.json` with the lockfile checksum.

Usage:
    python3 bin/check-flatpak-sources.py
"""

from __future__ import annotations

import base64
import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NPM_CACHE = "flatpak-node/npm-cache/_cacache/content-v2/sha512"


def fail(errors: list[str], summary: str) -> None:
    if not errors:
        print(f"flatpak sources OK: {summary}")
        return
    for error in errors[:40]:
        print(f"error: {error}", file=sys.stderr)
    if len(errors) > 40:
        print(f"error: ... and {len(errors) - 40} more", file=sys.stderr)
    raise SystemExit(1)


def hex_digest(integrity: str) -> tuple[str, str]:
    """Return (algorithm, hex digest) for a Subresource Integrity string."""
    try:
        algorithm, encoded = integrity.split("-", 1)
        digest = base64.b64decode(encoded, validate=True).hex()
    except (ValueError, TypeError) as error:
        raise ValueError(f"invalid integrity {integrity!r}") from error
    return algorithm, digest


def check_npm_sources(errors: list[str]) -> int:
    lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
    sources = json.loads(
        (ROOT / "flatpak" / "node-sources.json").read_text(encoding="utf-8")
    )
    # A generator running on Windows can leave backslashes in the Node SDK
    # and esbuild commands. Bash then removes or preserves them as literals.
    for source in sources:
        for command in source.get("commands", []):
            if "\\" in command:
                errors.append(
                    "flatpak/node-sources.json: expected POSIX paths in generated "
                    f"commands. Regenerate on Linux or WSL: {command}"
                )
    files = {source["url"]: source for source in sources if source["type"] == "file"}
    archives = {source["url"]: source for source in sources if source["type"] == "archive"}

    checked = 0
    for install_path, package in lock.get("packages", {}).items():
        if not install_path or package.get("link") or package.get("inBundle"):
            continue
        checked += 1
        resolved = package.get("resolved")
        integrity = package.get("integrity")
        if not resolved or not integrity:
            errors.append(
                f"{install_path}: package-lock.json entry has no resolved/integrity; "
                "regenerate it from a directory without node_modules"
            )
            continue
        try:
            algorithm, digest = hex_digest(integrity)
        except ValueError as error:
            errors.append(f"{install_path}: {error}")
            continue
        source = files.get(resolved) or archives.get(resolved)
        if source is None:
            errors.append(
                f"{install_path}: flatpak/node-sources.json has no source for {resolved}"
            )
            continue
        cached = source.get(algorithm)
        if cached != digest:
            errors.append(
                f"{install_path}: {resolved} {algorithm} mismatch in "
                f"flatpak/node-sources.json"
            )
        if source["type"] == "file":
            expected_dest = f"{NPM_CACHE}/{digest[:2]}/{digest[2:4]}"
            if (
                source["dest"] != expected_dest
                or source["dest-filename"] != digest[4:]
            ):
                errors.append(
                    f"{install_path}: npm cache layout for {resolved} is not "
                    f"{expected_dest}/<digest>"
                )
    return checked


def check_cargo_sources(errors: list[str]) -> int:
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    sources = json.loads(
        (ROOT / "flatpak" / "cargo-sources.json").read_text(encoding="utf-8")
    )
    archives = {
        source["url"]: source
        for source in sources
        if source["type"] == "archive" and "sha256" in source
    }
    checksums = {
        source["dest"]: source
        for source in sources
        if source["type"] == "inline"
        and source.get("dest-filename") == ".cargo-checksum.json"
    }
    if not any(
        source.get("dest-filename") == "config"
        and 'replace-with = "vendored-sources"' in source.get("contents", "")
        for source in sources
    ):
        errors.append("flatpak/cargo-sources.json has no vendored-sources config")

    checked = 0
    expected_urls: set[str] = set()
    for package in lock.get("package", []):
        if not package.get("source", "").startswith("registry+"):
            continue
        checked += 1
        name, version = package["name"], package["version"]
        checksum = package.get("checksum")
        if not checksum:
            errors.append(f"{name} {version}: Cargo.lock entry has no checksum")
            continue
        url = f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
        expected_urls.add(url)
        archive = archives.get(url)
        if archive is None:
            errors.append(
                f"{name} {version}: flatpak/cargo-sources.json has no source for {url}"
            )
            continue
        if archive.get("sha256") != checksum:
            errors.append(f"{name} {version}: crate sha256 does not match Cargo.lock")
        vendor = f"cargo/vendor/{name}-{version}"
        if archive.get("dest") != vendor:
            errors.append(f"{name} {version}: crate is vendored outside {vendor}")
        sidecar = checksums.get(vendor)
        if sidecar is None:
            errors.append(f"{name} {version}: no vendored .cargo-checksum.json")
        elif json.loads(sidecar["contents"]).get("package") != checksum:
            errors.append(
                f"{name} {version}: .cargo-checksum.json does not match Cargo.lock"
            )

    stale = sorted(
        url
        for url in archives.keys() - expected_urls
        if url.startswith("https://static.crates.io/crates/")
    )
    for url in stale:
        errors.append(
            f"flatpak/cargo-sources.json vendors {url}, which is not in Cargo.lock; "
            "regenerate it"
        )
    return checked


def main() -> None:
    errors: list[str] = []
    npm_packages = check_npm_sources(errors)
    cargo_packages = check_cargo_sources(errors)
    fail(errors, f"{npm_packages} npm packages, {cargo_packages} cargo crates")


if __name__ == "__main__":
    main()
