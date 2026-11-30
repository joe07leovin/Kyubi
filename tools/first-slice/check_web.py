"""Run browser checks against the disposable Rust fake engine, never a saved workspace.

The web gate and visual review share this runner. The reference and its fonts are served
locally; no outside font service or second backend implementation is needed.
"""
import argparse
import functools
import http.server
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]

# Specs this runner never starts, each with why and where it runs instead. They are named on every
# run (never skipped silently), and asking for one with --spec is refused.
SIMULATOR_ONLY = {
    "first-slice.cy.ts": "needs `kyubi run` reading the Mitsubishi memory simulator, prepared by "
                         "tools/first-slice/prepare.py (docs/tutorials/first-slice.md); the fake "
                         "engine has no press-line source to read",
}


def missing_captures(designs, manifest):
    tracked = subprocess.check_output(["git", "ls-files", "-z", "--", "*.built-*.png"], cwd=designs)
    expected = {Path(os.fsdecode(name)) for name in tracked.split(b"\0") if name}
    produced = {Path(line) for line in manifest.read_text(encoding="utf-8").splitlines()}
    return sorted(expected - produced)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spec", help="Run only the selected specs, without the full capture audit")
    parser.add_argument("--reverse", action="store_true",
                        help="Run the full set in reverse order: each spec must start from a known engine state")
    args = parser.parse_args()
    if args.spec is not None:
        refused = [s for s in args.spec.split(",") if Path(s).name in SIMULATOR_ONLY]
        if refused:
            raise SystemExit("\n".join(f"{s} does not run here: {SIMULATOR_ONLY[Path(s).name]}" for s in refused))
    env = dict(os.environ)
    # Do not inherit a different worktree's target directory from Cargo's config.
    target = ROOT / "target"
    env["CARGO_TARGET_DIR"] = str(target)
    env.update(CARGO_INCREMENTAL="0", CARGO_BUILD_JOBS="2", KYUBI_SKIP_DOCKER_TESTS="1")
    subprocess.run(["cargo", "build", "--locked", "-p", "kyubi-front-door", "--features",
                    "test-support", "--example", "front_door"], cwd=ROOT, env=env, check=True)
    env["KYUBI_FRONT_DOOR_TOKEN"] = "disposable-screen-check-only"
    fixture = tomllib.loads((ROOT / "config/front-door-fake.toml").read_text(encoding="utf-8"))
    env["KYUBI_FAKE_TIME_MS"] = str(fixture["at_ms"] + 4000)
    env.pop("ELECTRON_RUN_AS_NODE", None)
    suffix = ".exe" if os.name == "nt" else ""
    cypress = ROOT / "web/node_modules/.bin" / ("cypress.cmd" if os.name == "nt" else "cypress")
    # Serve only the reference and font files, not the checkout (which may have local data).
    with tempfile.TemporaryDirectory(prefix="kyubi-screen-check-") as temporary:
        folder = Path(temporary)
        specs = args.spec
        if specs is None:
            # The full set (every spec the fake engine can answer); only a complete capture run
            # can establish that an image has no producer.
            e2e = ROOT / "web/cypress/e2e"
            full = [p for p in sorted(e2e.glob("*.cy.ts"))
                    if not p.name.endswith((".real.cy.ts", ".walk.cy.ts")) and p.name not in SIMULATOR_ONLY]
            if args.reverse:
                full.reverse()
            for name, why in SIMULATOR_ONLY.items():
                print(f"NOT RUN HERE: {name}: {why}", flush=True)
            specs = ",".join(p.relative_to(ROOT / "web").as_posix() for p in full)
            manifest = folder / "produced-captures.txt"
            manifest.touch()
            env["KYUBI_CAPTURE_MANIFEST"] = str(manifest)
        (folder / "kyubi-ui-v26.html").write_bytes((ROOT / "docs/designs/kyubi-ui-v26.html").read_bytes())
        font_css = (ROOT / "web/src/styles/fonts.css").read_text(encoding="utf-8")
        fonts = ROOT / "web/src/fonts"
        for source in fonts.rglob("*.ttf"):
            destination = folder / "fonts" / source.relative_to(fonts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(source.read_bytes())
        (folder / "fonts.css").write_text(font_css.replace("../fonts/", "./fonts/"), encoding="utf-8")
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(folder))
        reference = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=reference.serve_forever, daemon=True).start()
        with (folder / "engine.log").open("w", encoding="utf-8") as log:
            server = subprocess.Popen([str(target / "debug/examples" / ("front_door" + suffix)), "127.0.0.1:0"],
                                      cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + 60
                while time.monotonic() < deadline:
                    output = (folder / "engine.log").read_text(encoding="utf-8")
                    ready = re.search(r"READY (127\.0\.0\.1:\d+)", output)
                    if ready:
                        break
                    if server.poll() is not None:
                        raise RuntimeError(output)
                    time.sleep(0.1)
                else:
                    raise RuntimeError("disposable screen engine did not start")
                env["KYUBI_WEB_URL"] = "http://" + ready[1]
                # The fake engine's own control port: Cypress resets it before every spec.
                control = re.search(r"CONTROL (127\.0\.0\.1:\d+)", output)
                if control is None:
                    raise RuntimeError("disposable screen engine printed no control port:\n" + output)
                env["KYUBI_FAKE_CONTROL"] = control[1]
                env["KYUBI_REFERENCE_URL"] = f"http://127.0.0.1:{reference.server_port}"
                subprocess.run([str(cypress), "run", "--headless", "--browser", "electron", "--spec", specs],
                               cwd=ROOT / "web", env=env, check=True)
                if args.spec is None:
                    missing = missing_captures(ROOT / "docs/designs", manifest)
                    if missing:
                        raise SystemExit("Built images without a Cypress capture on this head:\n"
                                         + "\n".join(path.as_posix() for path in missing))
            finally:
                server.terminate()
                try:
                    server.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()
                reference.shutdown()
                reference.server_close()


if __name__ == "__main__":
    main()
