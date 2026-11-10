"""Run the installed-package selective-reload rehearsal.

Provide --java, --jar and --console-runner as documented by the shared fixture.
The fixture owns disposable state and uses the normal Kyubi CLI.
"""
from pathlib import Path
import runpy
import sys
ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "connectors/tests"))
if "--mixed-reload-only" not in sys.argv:
    sys.argv.append("--mixed-reload-only")
runpy.run_path(str(ROOT / "connectors/tests/conformance.py"), run_name="__main__")
