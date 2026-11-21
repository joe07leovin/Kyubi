"""Install Kyubi.pkg on this Mac and prove the launchd daemon and the role (run with sudo).

    sudo python3 packaging/tests/macos_check.py --pkg dist/Kyubi-everything-0.9.0.pkg --role central

Meant for a disposable Mac (a CI runner, the Mac mini): it installs and removes a real daemon.

  install      `installer -pkg` with a choices file ticking --role: program, account, folders,
               settings, install.toml naming the role, the daemon registered with launchd
  status       `kyubi service status` names the daemon
  uninstall    uninstall.sh: daemon, program and command gone; data, settings and logs kept
  again        uninstalled, then installed with no role ticked: the unattended role, data kept
"""

import argparse
import os
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import PLACES, ROOT, report, run, step, until  # noqa: E402

MAC = PLACES["macos"]
PROGRAM, DATA, SETTINGS, LOGS = (Path(MAC[k]) for k in ("program", "data", "settings", "logs"))
SERVICE = tomllib.loads((ROOT / "crates/kyubi-host/service.toml").read_text())["launchd"]
LABEL = SERVICE["label"]
DAEMON = Path(SERVICE["daemons"]) / f"{LABEL}.plist"


def installed_role():
    return tomllib.loads((PROGRAM / "install.toml").read_text())["install"]["profile"]


def choices(pkg, ticked):
    """A choices file for `installer -applyChoiceChangesXML`: only `ticked` roles selected."""
    listed = run(["installer", "-showChoiceChangesXML", "-pkg", pkg]).stdout
    ids = [line.strip()[len("<string>"):-len("</string>")] for line in listed.splitlines()
           if line.strip().startswith("<string>role-")]
    entries = "".join(
        f"<dict><key>attributeSetting</key><integer>{1 if i == f'role-{ticked}' else 0}</integer>"
        f"<key>choiceAttribute</key><string>selected</string>"
        f"<key>choiceIdentifier</key><string>{i}</string></dict>" for i in ids)
    path = Path(tempfile.mkdtemp()) / "choices.xml"
    path.write_text('<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" '
                    '"http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><array>'
                    f"{entries}</array></plist>")
    return str(path)


@step("install (installer -pkg, a role ticked)")
def install(pkg, role):
    run(["installer", "-pkg", pkg, "-target", "/", "-applyChoiceChangesXML", choices(pkg, role)], timeout=600)
    assert (PROGRAM / "kyubi").is_file()
    for folder in (DATA, SETTINGS, LOGS):
        assert folder.is_dir(), folder
    assert (SETTINGS / "kyubi.toml").is_file()
    assert installed_role() == role, installed_role()
    assert DAEMON.is_file(), DAEMON
    assert "\\" not in DAEMON.read_text()
    run(["launchctl", "print", f"system/{LABEL}"])
    assert not (PROGRAM / "role-choice").exists(), "role markers left behind"
    # A role with screens: the browser set-up is prepared before launchd starts the daemon.
    profiles = tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text())["profiles"]
    if PLACES["package"]["first_run_role"] in profiles[role]["roles"]:
        assert (DATA / "first-run.json").is_file(), "no one-time code was made"
        assert (SETTINGS / "front-door.toml").is_file(), "the front door was not set up"
        until(lambda: run(["curl", "-s", "-o", "/dev/null", "-w", "%{http_code}",
                           "http://127.0.0.1:9470/v1/first-run"], check=False).stdout == "200",
              "the wizard to answer", 60)


@step("status")
def status():
    out = run([str(PROGRAM / "kyubi"), "service", "status"]).stdout
    assert LABEL in out and "registered" in out, out


@step("uninstall keeps the data")
def uninstall():
    (DATA / "keep").write_text("data")
    run([str(PROGRAM / "uninstall.sh")])
    assert not PROGRAM.exists() and not DAEMON.exists()
    assert run(["launchctl", "print", f"system/{LABEL}"], check=False).returncode != 0
    assert (DATA / "keep").read_text() == "data" and (SETTINGS / "kyubi.toml").is_file()


@step("install again with no role ticked keeps the settings")
def again(pkg):
    run(["installer", "-pkg", pkg, "-target", "/", "-applyChoiceChangesXML", choices(pkg, "none")], timeout=600)
    assert installed_role() == PLACES["package"]["role_unattended"], installed_role()
    assert (DATA / "keep").read_text() == "data"
    run([str(PROGRAM / "uninstall.sh"), "--delete-data"])
    assert not DATA.exists()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--pkg", required=True)
    parser.add_argument("--role", required=True, help="a role the pkg offers")
    args = parser.parse_args()
    if sys.platform != "darwin" or os.geteuid() != 0:
        raise SystemExit("macos_check.py installs a launchd daemon; run it with sudo on a Mac")
    pkg = str(Path(args.pkg).resolve())
    install(pkg, args.role)
    status()
    uninstall()
    again(pkg)
    report()
    print("MACOS CHECK PASSED")


if __name__ == "__main__":
    main()
