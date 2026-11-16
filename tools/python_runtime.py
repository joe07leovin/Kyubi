"""Bootstrap the tools' Python 3.11 language/library prerequisite, even from Python 3.8."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

MINIMUM = (3, 11)  # tomllib entered the Python standard library in 3.11.


def candidates():
    configured = os.environ.get("KYUBI_TEST_PLUGIN_PYTHON")
    if configured:
        yield [configured]
    launcher = shutil.which("py")
    if launcher:
        yield [launcher, "-3"]
        # A manually installed runtime may not be the launcher's default.
        found = subprocess.run([launcher, "-0p"], capture_output=True, text=True)
        for line in found.stdout.splitlines():
            path = line.strip().split(" ", 1)[-1].strip().lstrip("*").strip()
            if Path(path).is_file():
                yield [path]
    if os.name == "nt" and os.environ.get("LOCALAPPDATA"):
        for path in sorted((Path(os.environ["LOCALAPPDATA"]) / "Programs/Python").glob("Python*/python.exe"), reverse=True):
            yield [str(path)]
    for name in ("python3", "python"):
        path = shutil.which(name)
        if path:
            yield [path]


def ensure():
    if sys.version_info >= MINIMUM:
        return
    for command in candidates():
        try:
            probe = subprocess.run(command + ["-c", "import sys; raise SystemExit(sys.version_info < (3, 11))"],
                                   capture_output=True)
            if probe.returncode == 0:
                raise SystemExit(subprocess.call(command + sys.argv))
        except OSError:
            continue
    raise SystemExit("Python 3.11 or later is required. Set KYUBI_TEST_PLUGIN_PYTHON to its python.exe, or install it for py -3; then run the same command again.")
