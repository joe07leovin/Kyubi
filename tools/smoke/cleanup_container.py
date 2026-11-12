"""Delete one fixture only after verifying its random ownership label."""
import json
import subprocess
import sys

owner = sys.argv[1]
result = subprocess.run(["docker", "container", "inspect", owner], capture_output=True, text=True, timeout=30)
if result.returncode:
    if result.stdout.strip() == "[]":
        raise SystemExit(0)  # Nothing was created, or the owned fixture already exited.
    raise RuntimeError("cannot inspect owned fixture for cleanup")
containers = json.loads(result.stdout)
if len(containers) != 1 or containers[0].get("Config", {}).get("Labels", {}).get("kyubi.smoke") != owner:
    raise RuntimeError("refusing cleanup: fixture ownership label does not match")
subprocess.run(["docker", "rm", "-f", "-v", owner], check=True, capture_output=True, timeout=30)
