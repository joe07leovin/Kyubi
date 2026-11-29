"""Run the existing real-engine site/source/sign walk against this checkout's packaged program."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def site(root=ROOT):
    folder = Path(tempfile.mkdtemp(prefix="kyubi-owner-site-")).resolve()
    program = folder / "program"
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
    try:
        # Reuse the release walk packager so current web assets are embedded before the
        # flow starts. Its build runs only on the mini and reuses this existing target.
        subprocess.run([sys.executable, str(root / "tools/e2e-real/program.py"), str(program),
                        "--target-dir", str(target)], cwd=root, check=True)
        env = dict(os.environ, KYUBI_E2E_PROGRAM=str(program), KYUBI_E2E_DIR=str(folder / "world"))
        npm = "npm.cmd" if os.name == "nt" else "npm"
        subprocess.run([npm, "--prefix", str(root / "web"), "run", "e2e:real", "--",
                        "--spec", "cypress/e2e/real-flow.real.cy.ts"], cwd=root, env=env, check=True)
    except BaseException:
        print(f"Owner-flow fixture kept for diagnosis: {folder}", file=sys.stderr)
        raise
    else:
        # Only the temporary directory this invocation created, never a site or build folder.
        if folder.parent != Path(tempfile.gettempdir()).resolve() or not folder.name.startswith("kyubi-owner-site-"):
            raise ValueError("refuse cleanup outside the owned flow fixture")
        shutil.rmtree(folder)
    print("OWNER FLOW site/source/sign PASS (real engine and installed packages)")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("flow", choices=["site"])
    parser.parse_args(argv)
    site()


if __name__ == "__main__":
    main()
