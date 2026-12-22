#!/usr/bin/env python3
"""Fill missing `resolved`/`integrity` metadata in package-lock.json.

npm keeps lockfile entries without `resolved`/`integrity` when it builds the
lock from an existing `node_modules` tree installed by another package manager
(Bun is this repository's normal package manager). `flatpak-node-generator`
then turns those entries into unusable local paths instead of cache sources,
which breaks `npm ci --offline` in the Flatpak build.

This command repairs those entries from the npm registry at the exact locked
version — it never changes package versions or the dependency graph. Regenerate
`flatpak/node-sources.json` afterwards and run `bin/check-flatpak-sources.py`.

Usage:
    python3 bin/sync-package-lock.py [package-lock.json]
"""

from __future__ import annotations

import concurrent.futures
import json
import sys
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = "https://registry.npmjs.org"


def package_name(install_path: str, entry: dict) -> str:
    if "name" in entry:
        return entry["name"]
    return install_path.rsplit("node_modules/", 1)[-1]


def fetch_metadata(name: str, version: str) -> tuple[str, str]:
    url = f"{REGISTRY}/{urllib.parse.quote(name, safe='@')}/{version}"
    request = urllib.request.Request(url, headers={"User-Agent": "gamereader-lockfile"})
    with urllib.request.urlopen(request, timeout=30) as response:
        dist = json.load(response)["dist"]
    return dist["tarball"], dist["integrity"]


def main() -> None:
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "package-lock.json"
    lock = json.loads(path.read_text(encoding="utf-8"))
    packages = lock["packages"]
    versions = {key: entry.get("version") for key, entry in packages.items()}

    missing = [
        (key, package_name(key, entry), entry["version"])
        for key, entry in packages.items()
        if key
        and not entry.get("link")
        and not entry.get("inBundle")
        and ("resolved" not in entry or "integrity" not in entry)
    ]
    if not missing:
        print("package-lock.json already has resolved/integrity for every package")
        return

    print(f"fetching registry metadata for {len(missing)} locked packages")
    errors: list[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
        futures = {
            pool.submit(fetch_metadata, name, version): key
            for key, name, version in missing
        }
        for future in concurrent.futures.as_completed(futures):
            key = futures[future]
            try:
                resolved, integrity = future.result()
            except Exception as error:  # noqa: BLE001 - report every package
                errors.append(f"{key}: {error}")
                continue
            packages[key]["resolved"] = resolved
            packages[key]["integrity"] = integrity

    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        raise SystemExit(1)
    if {key: entry.get("version") for key, entry in packages.items()} != versions:
        raise SystemExit("refusing to write: a package version changed")

    path.write_text(json.dumps(lock, indent=2) + "\n", encoding="utf-8")
    print(f"repaired {len(missing)} entries without changing locked versions")


if __name__ == "__main__":
    main()
