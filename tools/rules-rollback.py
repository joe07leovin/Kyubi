"""Exercise an explicitly supplied older binary beside isolated rules folders.

Usage: python tools/rules-rollback.py /absolute/path/to/older/kyubi
This checks read-only startup/config isolation; WAL tests separately require local disk.
"""
import pathlib
import subprocess
import sys
import tempfile

binary = pathlib.Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory(prefix="rules-rollback-") as tmp:
    root = pathlib.Path(tmp)
    config = root / "channels.toml"
    config.write_text('[edge]\nid="rollback-box"\n', encoding="utf-8")
    command = [str(binary), "--config", str(config), "--state", str(root / "state"), "settings", "show"]
    before = subprocess.run(command, text=True, capture_output=True, check=True)
    (root / "site.toml").write_text(
        'site="site"\nrules_log_dir="rules"\ndefinitions_log_dir="definitions"\nrules_pack_dir="packs"\n',
        encoding="utf-8",
    )
    for name in ("rules", "definitions"):
        folder = root / name
        folder.mkdir()
        # Deliberately unreadable as an old manifest: startup must never touch it.
        (folder / "MANIFEST").write_bytes(b"future rules log: must not be opened")
    after = subprocess.run(command, text=True, capture_output=True, check=True)
    assert before.stdout == after.stdout, "site.toml changed old collector configuration"
    assert before.stderr == after.stderr, "old collector inspected an independent rules folder"
print("PASS: older binary starts unchanged beside site.toml and isolated rules folders")
