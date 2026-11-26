"""Run the reproducibility and hostile-input checks with isolated, hash-locked tooling."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
with tempfile.TemporaryDirectory() as directory:
    subprocess.run([sys.executable, "-m", "pip", "install", "--disable-pip-version-check",
                    "--only-binary=:all:", "--require-hashes", "--target", directory,
                    "-r", str(here / "requirements.txt")], check=True)
    subprocess.run([sys.executable, str(here / "test_import.py"), "-v"],
                   env={**os.environ, "PYTHONPATH": directory}, check=True)
