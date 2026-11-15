"""Transparent disposable process-loss fixture; no adapter protocol inspection."""
import io
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

marker, poll, close_ms, program, *arguments = sys.argv[1:]
# Reuse the path helper without initializing runpy on the Describe deadline.
sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tools/smoke"))
from storage import native_path
marker = native_path(marker)
poll = float(poll)
close_seconds = int(close_ms) / 1000
if marker.exists():
    raise SystemExit(1)
try:
    # Preserve the reviewed runtime spelling: launchers may derive their home from it.
    child = subprocess.Popen([program, *arguments], executable=program, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
except FileNotFoundError:
    if os.name != "nt":
        raise
    # Windows needs an explicit extended application path for long native binaries.
    # A failed CreateProcess created no child; argv[0] still keeps its original spelling.
    child = subprocess.Popen([program, *arguments], executable=native_path(program), stdin=subprocess.PIPE, stdout=subprocess.PIPE)


def forward(source, target):
    try:
        while packet := os.read(source.fileno(), io.DEFAULT_BUFFER_SIZE):
            target.write(packet)
            target.flush()
    except (OSError, ValueError):
        pass
    finally:
        target.close()


threading.Thread(target=forward, args=(sys.stdin.buffer, child.stdin), daemon=True).start()
output = threading.Thread(target=forward, args=(child.stdout, sys.stdout.buffer), daemon=True)
output.start()
try:
    while child.poll() is None:
        if marker.exists():
            raise SystemExit(1)
        time.sleep(poll)
    output.join()
    raise SystemExit(child.returncode)
finally:
    if child.poll() is None:
        child.terminate()
        try:
            child.wait(timeout=close_seconds)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
