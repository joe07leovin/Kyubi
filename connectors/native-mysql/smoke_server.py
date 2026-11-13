"""Pinned real destination plus independent remote receipt observation."""
from pathlib import Path
import runpy
ROOT = Path(__file__).resolve().parents[2]
if __name__ == '__main__':
    runpy.run_path(str(ROOT / 'crates/kyubi-sql-sink/tests/container.py'))['main'](Path(__file__).with_name('smoke-server.toml'))
