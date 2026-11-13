"""Run the common owned sender with this package's format fixture."""
from pathlib import Path
import runpy
ROOT=Path(__file__).resolve().parents[2]
if __name__=='__main__':
    runpy.run_path(str(ROOT/'crates/kyubi-push-source/tests/producer.py'))['main'](Path(__file__).with_name('fixture.toml'))
