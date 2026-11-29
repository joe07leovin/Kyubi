"""Cap idle Cargo caches using tools/build-budget.toml; no Rust build.

Trims this checkout's target/ (or CARGO_TARGET_DIR), or each --target given, to keep_gb once it
passes max_target_gb, oldest dependency outputs first. A target whose build is running (its
profile lock is held) is left alone; other targets' builds do not stop it. Safe to run from a
timer (launchd, systemd, Task Scheduler): it only removes files and never stops a process.
"""
import argparse
import ctypes
import json
import math
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
BUDGET = runpy.run_path(str(ROOT / "tools/build_budget.py"))
TRIM = runpy.run_path(str(ROOT / "tools/trim_build.py"))


def windows_cargo(deadline):
    # Win32 ABI constants/layout, not operating policy:
    # https://learn.microsoft.com/windows/win32/api/tlhelp32/ns-tlhelp32-processentry32w
    from ctypes import wintypes as w

    class Entry(ctypes.Structure):
        _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD),
                    ("heap", ctypes.c_size_t), ("module", w.DWORD), ("threads", w.DWORD),
                    ("parent", w.DWORD), ("priority", w.LONG), ("flags", w.DWORD),
                    ("name", w.WCHAR * w.MAX_PATH)]

    api = ctypes.WinDLL("kernel32", use_last_error=True)
    api.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]
    api.CreateToolhelp32Snapshot.restype = w.HANDLE
    for function in (api.Process32FirstW, api.Process32NextW):
        function.argtypes = [w.HANDLE, ctypes.POINTER(Entry)]
        function.restype = w.BOOL
    api.CloseHandle.argtypes = [w.HANDLE]
    api.CloseHandle.restype = w.BOOL
    snap_process = 0x00000002
    no_more_files = 18
    handle = api.CreateToolhelp32Snapshot(snap_process, 0)
    if handle == ctypes.c_void_p(-1).value or handle is None:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        entry = Entry()
        entry.size = ctypes.sizeof(entry)
        found = api.Process32FirstW(handle, ctypes.byref(entry))
        while found:
            if time.monotonic() >= deadline:
                raise TimeoutError("Cargo process probe exceeded configured deadline")
            if entry.name.casefold() == "cargo.exe":
                return True
            found = api.Process32NextW(handle, ctypes.byref(entry))
        if ctypes.get_last_error() != no_more_files:
            raise ctypes.WinError(ctypes.get_last_error())
        return False
    finally:
        if not api.CloseHandle(handle):
            raise ctypes.WinError(ctypes.get_last_error())


def linux_cargo(deadline, proc=Path("/proc")):
    # /proc/<pid>/comm is the kernel's process-name interface, not a storage setting.
    with os.scandir(proc) as entries:
        for entry in entries:
            if time.monotonic() >= deadline:
                raise TimeoutError("Cargo process probe exceeded configured deadline")
            if entry.name.isascii() and entry.name.isdecimal():
                try:
                    if (Path(entry.path) / "comm").read_bytes().rstrip(b"\n") == b"cargo":
                        return True
                except FileNotFoundError:
                    pass  # A process exited between the snapshot and its name read.
    return False


def cargo_running(timeout):
    if not math.isfinite(timeout) or timeout <= 0:
        raise ValueError("Process-probe deadline must be positive and finite")
    deadline = time.monotonic() + timeout
    if os.name == "nt":
        return windows_cargo(deadline)
    if sys.platform.startswith("linux"):
        return linux_cargo(deadline)
    if sys.platform == "darwin":
        # macOS ships pgrep; no shell, output capture or localized prose parsing.
        result = subprocess.run(["/usr/bin/pgrep", "-x", "cargo"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=timeout)
        if result.returncode in (0, 1):
            return result.returncode == 0
        raise RuntimeError("Cannot establish whether Cargo is running")
    raise RuntimeError("Unsupported process probe; cache preserved")


def cache_policy(path):
    values = BUDGET["settings"](path)
    cache = values["target_cache"]
    if not isinstance(cache, dict):
        raise ValueError("target_cache must be a settings table")
    cap, keep, timeout, entries = (values["max_target_gb"], cache["keep_gb"],
                                   cache["probe_timeout_seconds"], cache["scan_entries"])
    if (any(type(n) not in (int, float) or not math.isfinite(n) or n <= 0
            for n in (cap, keep, timeout)) or keep >= cap
            or type(entries) is not int or entries <= 0):
        raise ValueError("Cache policy requires finite positive cap/keep/deadline, keep < cap, and entry budget")
    return int(cap * BUDGET["GB"]), int(keep * BUDGET["GB"]), entries, timeout


def cargo_target(target):
    """A folder this tool may trim: this checkout's target/, or a Cargo target folder elsewhere
    (CARGO_TARGET_DIR) that carries Cargo's own CACHEDIR.TAG marker."""
    target = Path(target).resolve()
    if target == ROOT / "target" or (target / "CACHEDIR.TAG").is_file():
        return target
    raise ValueError(f"{target} carries no Cargo CACHEDIR.TAG; external targets preserved")


def target_busy(target):
    """A build is using this target: one of its profile locks is held. Scoped to the folder,
    so another target's build on the same machine never stops this trim (hole 59)."""
    return bool(BUDGET["_held_locks"](target))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="plan only; remove no artifacts")
    parser.add_argument("--settings", type=Path, default=BUDGET["SETTINGS_FILE"])
    parser.add_argument("--target", type=Path, action="append",
                        help="a Cargo target folder to trim; repeat for more (default: this "
                             "checkout's target or CARGO_TARGET_DIR)")
    parser.add_argument("--machine-probe", action="store_true",
                        help="also refuse while any cargo runs on this machine (the old rule)")
    args = parser.parse_args(argv)
    try:
        cap, keep, entries, timeout = cache_policy(args.settings)
    except (OSError, ValueError, KeyError) as error:
        print(f"CACHE TRIM REFUSED: {error}", file=sys.stderr)
        return 2
    status = 0
    for given in args.target or [BUDGET["target_dir"]()]:
        try:
            target = cargo_target(given)
            probed = []

            def busy(target=target, probed=probed):
                # The lock probe runs once, before trim_cache takes the profile leases; while
                # it holds them no build of this target can start, and a second probe would
                # only see the leases it holds itself.
                if not probed:
                    probed.append(True)
                    if target_busy(target):
                        return True
                return bool(args.machine_probe and cargo_running(timeout))

            result = TRIM["trim_cache"](target, cap, keep, entries, busy, dry_run=args.dry_run)
            print(json.dumps({"target": str(target), **result}))
        except (OSError, ValueError, RuntimeError, KeyError, subprocess.SubprocessError) as error:
            print(f"CACHE TRIM REFUSED: {given}: {error}", file=sys.stderr)
            status = 2
    return status


if __name__ == "__main__":
    raise SystemExit(main())
