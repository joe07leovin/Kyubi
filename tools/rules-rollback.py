"""Prove an older binary reads a real raw WAL beside site.toml and logs 5/6.

Usage: python tools/rules-rollback.py /absolute/path/to/older/kyubi
Requires local/block storage. UnsafeStorage is a refusal, never a successful check.
Reuses the real-WAL integration fixture rather than creating a second WAL harness.
"""
import os
import pathlib
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parents[1]
binary = pathlib.Path(sys.argv[1]).resolve(strict=True)
env = dict(os.environ, KYUBI_ROLLBACK_BINARY=str(binary))
subprocess.run(
    [sys.executable, str(root / "tools/build_setup.py"), "--", "cargo", "test",
     "-p", "kyubi-bin", "--test", "main",
     "wal_rules_logs::rules_and_definitions_roundtrip_beside_unchanged_raw", "--", "--exact", "--nocapture"],
    cwd=root, env=env, check=True,
)
print("PASS: older binary starts, reads and verifies raw beside site.toml and logs 5/6")
