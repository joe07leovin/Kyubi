"""Compare every independent known-answer implementation with frozen vectors."""
import difflib
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
VECTORS = (
    ("tools/kat/kat.py", "crates/kyubi-core/tests/fixtures/kat-v1.txt"),
    ("tools/business-kat.py", "crates/kyubi-business/tests/fixtures/business-v1.txt"),
    ("tools/business-action-kat.py", "crates/kyubi-business/tests/fixtures/business-action-v1.txt"),
    ("tools/business-execution-kat.py",
     "crates/kyubi-business/tests/fixtures/business-execution-v1.txt"),
)


def main():
    failed = False
    for script, name in VECTORS:
        fixture = ROOT / name
        actual = subprocess.check_output([sys.executable, "-I", str(ROOT / script)],
                                         cwd=ROOT, text=True).splitlines(keepends=True)
        expected = fixture.read_text(encoding="utf-8").splitlines(keepends=True)
        if actual != expected:
            failed = True
            sys.stdout.writelines(difflib.unified_diff(expected, actual,
                                                     fromfile=str(fixture), tofile=script))
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
