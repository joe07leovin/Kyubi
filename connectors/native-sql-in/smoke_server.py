"""Reuse Batch 1 owned-container lifecycle; create source data only in the fixture."""
from pathlib import Path
import runpy
import sys
ROOT = Path(__file__).resolve().parents[2]
if __name__ == '__main__':
    dialect = sys.argv.pop(1)
    if dialect not in ('postgres', 'mysql', 'sqlserver'):
        raise SystemExit('Unknown fixture dialect')
    runpy.run_path(str(ROOT / 'crates/kyubi-sql-sink/tests/container.py'))['main'](Path(__file__).with_name(dialect+'-server.toml'))
