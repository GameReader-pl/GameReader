#!/usr/bin/env python3
"""Measure a process tree's PSS/RSS, grouped by role.

The board's Linux memory report compared whole desktop process trees, not one
PID: WebKitGTK runs its web, network and GPU work in helper processes, and an
OCR session adds MNN arenas plus capture buffers. This script walks the real
tree from `/proc`, reads `smaps_rollup` (PSS is the only useful shared-memory
number) and prints both per-process and per-role totals.

Usage:
    # Attach to an already-running app (repeatable snapshots):
    python3 bin/measure-memory.py --pid 1234 --samples 3 --interval 1

    # Spawn a command and measure it; the process group is terminated afterwards:
    python3 bin/measure-memory.py --spawn -- \
        flatpak run pl.gamereader.GameReader

    # Machine-readable output for a before/after table:
    python3 bin/measure-memory.py --pid 1234 --json /tmp/memory.json

Roles are derived from `/proc/<pid>/comm` and the command line:
GameReader, WebKitWebProcess, WebKitNetworkProcess, WebKitGPUProcess,
bwrap/flatpak wrapper, and other. The script deliberately does not count
unrelated desktop processes.

Exit status is 0 when every requested sample succeeded, 1 when the root PID
disappeared or `/proc` could not be read.
"""

from __future__ import annotations

import argparse
import json
import os
import signal
import subprocess
import sys
import time
from dataclasses import asdict, dataclass
from pathlib import Path

ROLE_ORDER = (
    "GameReader",
    "WebKitWebProcess",
    "WebKitNetworkProcess",
    "WebKitGPUProcess",
    "flatpak/bwrap",
    "other",
)


@dataclass
class ProcessSample:
    pid: int
    ppid: int
    role: str
    comm: str
    pss_kb: int
    rss_kb: int
    private_dirty_kb: int
    anonymous_kb: int


@dataclass
class Snapshot:
    elapsed_s: float
    total_pss_kb: int
    total_rss_kb: int
    processes: list[ProcessSample]
    roles: dict[str, dict[str, int]]


def read_text(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except (FileNotFoundError, PermissionError, ProcessLookupError):
        return None


def read_ppid(pid: int) -> int | None:
    stat = read_text(Path(f"/proc/{pid}/stat"))
    if not stat:
        return None
    # `comm` may contain spaces and parentheses; fields after the final `)` are
    # stable: state ppid ...
    close = stat.rfind(")")
    if close < 0:
        return None
    fields = stat[close + 2 :].split()
    if len(fields) < 2:
        return None
    try:
        return int(fields[1])
    except ValueError:
        return None


def read_comm(pid: int) -> str:
    return (read_text(Path(f"/proc/{pid}/comm")) or "").strip()


def read_cmdline(pid: int) -> str:
    raw = read_text(Path(f"/proc/{pid}/cmdline")) or ""
    return raw.replace("\0", " ").strip()


def read_smaps_rollup(pid: int) -> dict[str, int]:
    text = read_text(Path(f"/proc/{pid}/smaps_rollup"))
    values: dict[str, int] = {}
    if not text:
        return values
    for line in text.splitlines():
        key, _, rest = line.partition(":")
        if key in {"Pss", "Rss", "Private_Dirty", "Anonymous"}:
            parts = rest.split()
            if parts:
                try:
                    values[key] = int(parts[0])
                except ValueError:
                    pass
    return values


def read_status_rss(pid: int) -> int:
    text = read_text(Path(f"/proc/{pid}/status"))
    if not text:
        return 0
    for line in text.splitlines():
        if line.startswith("VmRSS:"):
            parts = line.split()
            if len(parts) >= 2:
                try:
                    return int(parts[1])
                except ValueError:
                    return 0
    return 0


def classify(comm: str, cmdline: str) -> str:
    haystack = f"{comm} {cmdline}".lower()
    if "webkitswebprocess" in haystack or "webkitwebprocess" in haystack:
        return "WebKitWebProcess"
    if "webkitnetworkprocess" in haystack:
        return "WebKitNetworkProcess"
    if "webkitgpuprocess" in haystack or "webkitwebprocessgpu" in haystack:
        return "WebKitGPUProcess"
    if "gamereader" in haystack and "flatpak" not in haystack and "bwrap" not in haystack:
        return "GameReader"
    if "bwrap" in haystack or "flatpak" in haystack:
        return "flatpak/bwrap"
    return "other"


def process_tree(root_pid: int) -> list[int]:
    children: dict[int, list[int]] = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        ppid = read_ppid(pid)
        if ppid is not None:
            children.setdefault(ppid, []).append(pid)
    tree: list[int] = []
    pending = [root_pid]
    seen: set[int] = set()
    while pending:
        pid = pending.pop()
        if pid in seen:
            continue
        seen.add(pid)
        tree.append(pid)
        pending.extend(children.get(pid, []))
    return tree


def snapshot(root_pid: int, started: float) -> Snapshot:
    roles: dict[str, dict[str, int]] = {
        role: {"pss_kb": 0, "rss_kb": 0, "processes": 0} for role in ROLE_ORDER
    }
    processes: list[ProcessSample] = []
    for pid in process_tree(root_pid):
        smaps = read_smaps_rollup(pid)
        if not smaps:
            continue
        comm = read_comm(pid)
        role = classify(comm, read_cmdline(pid))
        pss = smaps.get("Pss", 0)
        rss = smaps.get("Rss", 0) or read_status_rss(pid)
        sample = ProcessSample(
            pid=pid,
            ppid=read_ppid(pid) or 0,
            role=role,
            comm=comm,
            pss_kb=pss,
            rss_kb=rss,
            private_dirty_kb=smaps.get("Private_Dirty", 0),
            anonymous_kb=smaps.get("Anonymous", 0),
        )
        processes.append(sample)
        roles[role]["pss_kb"] += pss
        roles[role]["rss_kb"] += rss
        roles[role]["processes"] += 1
    return Snapshot(
        elapsed_s=round(time.monotonic() - started, 3),
        total_pss_kb=sum(p.pss_kb for p in processes),
        total_rss_kb=sum(p.rss_kb for p in processes),
        processes=sorted(processes, key=lambda p: p.pss_kb, reverse=True),
        roles=roles,
    )


def print_snapshot(snapshot_: Snapshot) -> None:
    print(f"\n=== t+{snapshot_.elapsed_s:.3f}s ===")
    print(
        f"tree total: PSS {snapshot_.total_pss_kb / 1024:.1f} MiB, "
        f"RSS {snapshot_.total_rss_kb / 1024:.1f} MiB, "
        f"{len(snapshot_.processes)} processes"
    )
    for role in ROLE_ORDER:
        values = snapshot_.roles[role]
        if values["processes"] == 0:
            continue
        share = (
            values["pss_kb"] * 100.0 / snapshot_.total_pss_kb
            if snapshot_.total_pss_kb
            else 0.0
        )
        print(
            f"  {role:<20} PSS {values['pss_kb'] / 1024:9.1f} MiB  "
            f"RSS {values['rss_kb'] / 1024:9.1f} MiB  "
            f"({values['processes']} proc, {share:4.1f}% PSS)"
        )
    print("  top processes by PSS:")
    for sample in snapshot_.processes[:8]:
        print(
            f"    {sample.pid:>7} {sample.role:<20} "
            f"PSS {sample.pss_kb / 1024:8.1f} MiB  "
            f"RSS {sample.rss_kb / 1024:8.1f} MiB  {sample.comm}"
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--pid", type=int, help="root process to measure")
    source.add_argument(
        "--spawn",
        action="store_true",
        help="spawn the command after `--`, then measure it",
    )
    parser.add_argument("--samples", type=int, default=1)
    parser.add_argument("--interval", type=float, default=1.0)
    parser.add_argument("--json", type=Path, help="write all snapshots as JSON")
    args, unknown = parser.parse_known_args()
    if unknown and not args.spawn:
        parser.error(f"unrecognized arguments: {' '.join(unknown)}")

    child: subprocess.Popen[str] | None = None
    if args.spawn:
        command = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
        if not command:
            parser.error("--spawn requires a command after `--`")
        child = subprocess.Popen(
            command,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        root_pid = child.pid
        print(f"spawned {command!r} as {root_pid}; waiting for the app tree")
        time.sleep(3.0)
    else:
        root_pid = args.pid

    started = time.monotonic()
    snapshots: list[Snapshot] = []
    try:
        for index in range(max(1, args.samples)):
            if index:
                time.sleep(max(0.0, args.interval))
            if not Path(f"/proc/{root_pid}").exists():
                print(f"root process {root_pid} disappeared", file=sys.stderr)
                return 1
            sample = snapshot(root_pid, started)
            snapshots.append(sample)
            print_snapshot(sample)
    finally:
        if child is not None:
            try:
                os.killpg(child.pid, signal.SIGTERM)
                child.wait(timeout=10)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass

    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        args.json.write_text(
            json.dumps(
                {
                    "root_pid": root_pid,
                    "snapshots": [
                        {
                            **asdict(sample),
                            "processes": [asdict(proc) for proc in sample.processes],
                        }
                        for sample in snapshots
                    ],
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"\nwrote {args.json}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
