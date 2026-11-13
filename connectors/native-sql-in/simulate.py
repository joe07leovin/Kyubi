"""Reuse the Batch 1 PostgreSQL/MySQL/TDS simulators with immutable polling rows."""
import asyncio
from pathlib import Path
import runpy
import sys

ROOT = Path(__file__).resolve().parents[2]
if __name__ == '__main__':
    if len(sys.argv) < 4 or sys.argv[1] not in ('postgres', 'mysql', 'sqlserver'):
        raise SystemExit('Expected dialect port receipts [control] [version]')
    dialect = sys.argv.pop(1)
    script = ROOT / 'connectors' / ('native-'+dialect) / 'simulate.py'
    protocol = runpy.run_path(str(script))
    asyncio.run(protocol['COMMON']['serve'](protocol['handle'], script))
