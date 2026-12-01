"""Cap this checkout's idle Cargo cache using tools/build-budget.toml; no Rust build."""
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


def targets_to_trim(env=None):
    """The target folders this host keeps: its build slots, else this checkout's target/.

    A host with slots (tools/build-budget.toml [hosts.*], KYUBI_BUILD_HOST) keeps one warm
    folder per slot under slots_dir, bounded by the same cap. Any other external target is
    refused, as before.
    """
    env = os.environ if env is None else env
    host = BUDGET["host_settings"](env)
    if host.get("slots_dir") and not env.get("CARGO_TARGET_DIR"):
        base = Path(host["slots_dir"]).expanduser()
        return [folder for folder in sorted(base.glob("slot-*")) if folder.is_dir()
                and folder.name[len("slot-"):].isdigit() and not folder.is_symlink()]
    target = BUDGET["target_dir"](env)
    if target != ROOT / "target":
        raise ValueError("Cache trim only supports this checkout's target/ or a host's build slots; external targets preserved")
    return [target]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="plan only; remove no artifacts")
    parser.add_argument("--settings", type=Path, default=BUDGET["SETTINGS_FILE"])
    args = parser.parse_args(argv)
    try:
        cap, keep, entries, timeout = cache_policy(args.settings)
        results = [TRIM["trim_cache"](target, cap, keep, entries, lambda: cargo_running(timeout),
                                      dry_run=args.dry_run) for target in targets_to_trim()]
        print(json.dumps(results[0] if len(results) == 1 else results))
        return 0
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.SubprocessError) as error:
        print(f"CACHE TRIM REFUSED: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
