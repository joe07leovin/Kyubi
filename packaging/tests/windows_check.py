"""Install Kyubi-Setup.exe on this Windows machine and prove the service (run as administrator).

    python packaging/tests/windows_check.py --installer dist/Kyubi-Setup-edge-0.1.0.exe

Meant for a disposable Windows machine (a CI runner or a test VM): it installs, starts and
uninstalls a real service. Steps, each timed, as linux_check.py does for the .deb:

  refused      /S /ROLE=<not a role>: exit 3, nothing installed
  install      silent install: program, data, settings and log folders, the service registered
               to start with Windows and not started; the folders closed to everyone but the
               service's account, administrators and the system
  source       one smoke source set up (configure_source.py), as an administrator would
  start        `sc start`: readings are sealed; the host writes its own log file
  stop         `sc stop` while readings arrive: the log verifies, nothing confirmed missing
  kill         the run ended hard (taskkill /F): the service manager starts it again
  uninstall    silent uninstall: service and program gone, data, settings and logs kept
  role         reinstall with /S /ROLE=<role>: install.toml names it; the data is the same;
               a role with screens: the service made the first-run state under its own account,
               GET /v1/first-run answers 200 at step admin, and the code the installer shows on
               its last page (first-run-code.txt) is the one the service takes
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
import urllib.error
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import PLACES, ROOT, nothing_missing, release_commit, report, run, screens_are_from, sealed_values, sealing, step, until  # noqa: E402

PACKAGE = PLACES["package"]
NAME = PACKAGE["name"]
PROGRAM_DATA = Path(os.environ.get("ProgramData", r"C:\ProgramData"))
PROGRAM_FILES = Path(os.environ.get("ProgramW6432", os.environ.get("ProgramFiles", r"C:\Program Files")))


def place(key):
    """A folder from places.toml, with the installer's names turned into this machine's."""
    text = PLACES["windows"][key]
    return Path(text.replace("$PROGRAMFILES64", str(PROGRAM_FILES)).replace("$APPDATA", str(PROGRAM_DATA)))


PROGRAM, DATA, SETTINGS, LOGS = place("program"), place("data"), place("settings"), place("logs")
CONFIG = SETTINGS / "kyubi.toml"
KYUBI = PROGRAM / "kyubi.exe"
# The service host's own log file, as service.toml names it.
HOST_LOG = LOGS / tomllib.loads((ROOT / "crates/kyubi-host/service.toml").read_text())["logs"]["file_name"]


def host_log():
    return HOST_LOG.read_text(encoding="utf-8", errors="replace") if HOST_LOG.exists() else ""


class Machine:
    def kyubi(self, *words, check=True):
        return run([str(KYUBI), "--config", str(CONFIG), *words], check=check)

    def state(self):
        out = run(["sc", "query", NAME], check=False).stdout
        for word in ("RUNNING", "STOPPED", "START_PENDING", "STOP_PENDING"):
            if word in out:
                return word
        return "MISSING"


@step("refused role (/S /ROLE=not-a-role)")
def refused(machine, installer):
    done = run([installer, "/S", "/ROLE=not-a-role"], check=False, timeout=600)
    assert done.returncode == 3, done.returncode
    assert not KYUBI.exists(), "an unknown role installed the program"


def installed_role():
    text = (PROGRAM / "install.toml").read_text(encoding="utf-8")
    return tomllib.loads(text)["install"]["profile"]


@step("install (Kyubi-Setup.exe /S)")
def install(machine, installer):
    run([installer, "/S"], timeout=600)
    until(lambda: KYUBI.is_file(), "the program", 60)
    for folder in (DATA, SETTINGS, LOGS):
        assert folder.is_dir(), folder
        acl = run(["icacls", str(folder)]).stdout
        assert f"NT SERVICE\\{NAME}" in acl, acl
        assert "Users" not in acl and "Everyone" not in acl, acl
    assert CONFIG.is_file()
    # Silent, no /ROLE, no earlier install: the unattended role, from places.toml.
    assert installed_role() == PACKAGE["role_unattended"], installed_role()
    assert machine.state() == "STOPPED", machine.state()
    config = run(["sc", "qc", NAME]).stdout
    assert "AUTO_START" in config and f"NT SERVICE\\{NAME}" in config, config


@step("source")
def source(machine, work):
    producer = subprocess.Popen([sys.executable, str(ROOT / "connectors/native-http-in/simulate.py"), "0"],
                                stdout=subprocess.PIPE, text=True)
    endpoint = producer.stdout.readline().split()[1]
    run([sys.executable, str(ROOT / "packaging/tests/configure_source.py"), "--case", "native-http-in",
         "--endpoint", endpoint, "--kyubi", f'"{KYUBI}" --config "{CONFIG}"',
         "--work", str(work), "--state", str(DATA)])
    return producer


@step("start")
def start(machine):
    run(["sc", "start", NAME])
    until(lambda: machine.state() == "RUNNING", "the service to run", 60)
    sealing(machine, 20)
    assert "started `kyubi run" in host_log(), host_log()[-1000:]


@step("stop while readings arrive")
def stop(machine):
    run(["sc", "stop", NAME])
    until(lambda: machine.state() == "STOPPED", "the service to stop", PACKAGE["stop_seconds"] + 30)
    log = host_log()
    assert "asking the run to stop as Ctrl+C does" in log and "Stopped:" in log, log[-2000:]
    assert "ending it hard" not in log, log[-2000:]
    print(f"    sealed 1..{nothing_missing(machine)}, no gap, log verifies")


@step("kill hard, started again by the service manager")
def kill(machine):
    run(["sc", "start", NAME])
    until(lambda: machine.state() == "RUNNING", "the service to run", 60)
    sealing(machine, len(sealed_values(machine)) + 10)
    # The run, not the host (both are kyubi.exe): the host names the run's process in its log,
    # reports the failure, and the service manager starts it again.
    child = re.findall(r"as process (\d+)", host_log())[-1]
    run(["taskkill", "/F", "/PID", child])
    until(lambda: machine.state() == "RUNNING", "the service manager to start it again", 120)
    sealing(machine, len(sealed_values(machine)) + 10)
    run(["sc", "stop", NAME])
    until(lambda: machine.state() == "STOPPED", "the service to stop", PACKAGE["stop_seconds"] + 30)
    print(f"    sealed 1..{nothing_missing(machine)}, no gap, log verifies")


@step("uninstall (/S) keeps the data")
def uninstall(machine):
    run([str(PROGRAM / "Uninstall.exe"), "/S"], timeout=600)
    until(lambda: machine.state() == "MISSING" and not KYUBI.exists(), "the service and program to go", 120)
    assert CONFIG.is_file() and any(DATA.iterdir()), "data or settings were removed"


def first_run_get(door):
    try:
        with urllib.request.urlopen(f"http://{door}/v1/first-run", timeout=10) as answer:
            return answer.status, json.loads(answer.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def first_run_post(door, path, body, token=None):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(f"http://{door}{path}", data=json.dumps(body).encode(),
                                     headers=headers, method="POST")
    try:
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.status, answer.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def door_call(door, method, path, body=None, token=None):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(f"http://{door}{path}", data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            return answer.status, json.loads(answer.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def expected_adapters(chosen):
    """The packages the installer ticks for a role: every adapter it ships for "everything",
    else the role's cards (tools/package_install.py, from the cards)."""
    sys.path.insert(0, str(ROOT / "tools"))
    import package_install  # noqa: E402
    keys = list(tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text())["profiles"])
    choices = package_install.adapter_choices(PROGRAM / "adapters/catalog.toml", keys)
    return sorted({p for c in choices if chosen in c["roles"] for p in c["packages"]})


def installed_adapters(machine):
    """The adapters `kyubi adapters bundled` says are installed (the data folder's registry)."""
    rows = json.loads(machine.kyubi("adapters", "bundled", "--json").stdout)
    return sorted(r["id"] for r in rows if r["installed"])


def wizard(door, code, chosen):
    """The first run as a person walks it (Code, Admin, Recovery key, Done; no adapter step):
    the set-up's own list of adapters is exactly what the installer ticked for the role."""
    status, body = door_call(door, "POST", "/v1/first-run/admin",
                             {"code": code, "name": "check", "password": "check-" + "x" * 16})
    assert status == 200, (status, body)
    token = body["token"]
    status, choices = door_call(door, "POST", "/v1/look", {"operation": "setup_choices"}, token)
    assert status == 200, (status, choices)
    listed = sorted({a["id"] for a in choices["adapters"]})
    expected = expected_adapters(chosen)
    assert listed == expected, f"set-up lists {listed}, the installer ticked {expected}"
    # The packages are in the data folder, never elsewhere.
    assert (DATA / "adapter-packages").is_dir(), "no adapter-packages in the data folder"
    print(f"    /ROLE={chosen}: the set-up lists the {len(listed)} adapters the installer ticked")
    return token


@step("role (/S /ROLE=<role>) after uninstall keeps the data")
def role(machine, installer, chosen, walk=False):
    run([installer, "/S", f"/ROLE={chosen}"], timeout=600)
    until(lambda: KYUBI.is_file(), "the program", 60)
    assert installed_role() == chosen, installed_role()
    assert CONFIG.is_file() and any(DATA.iterdir()), "the data did not survive"
    # A role with screens: the browser set-up is prepared and the service is started for it.
    profiles = tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text())["profiles"]
    if PACKAGE["first_run_role"] in profiles[chosen]["roles"]:
        assert (SETTINGS / "front-door.toml").is_file(), "the front door was not set up"
        # The installer started the service and waited for it: running when it returns.
        assert machine.state() == "RUNNING", f"the installer left the service {machine.state()}"
        waited = machine.kyubi("first-run", "wait", "--seconds", "30").stdout.strip()
        assert waited == "open", waited
        # The installer waited for the service's code and put it on its last page.
        text = (DATA / "first-run-code.txt").read_text(encoding="utf-8")
        code = re.search(r"^One-time code: (\d{4}-\d{4})\s*$", text, re.M)
        assert code and "/#/first-run" in text, f"no one-time code for the last page: {text!r}"
        # A silent install writes the code it read to its install log: the file's code, exactly.
        logged = (LOGS / "install.log").read_text(encoding="utf-8", errors="replace")
        last = re.findall(r"with the one-time code (\S+)", logged)
        assert last and last[-1] == code.group(1), f"install log {last[-1:]} != file {code.group(1)}"
        assert (DATA / "first-run.json").is_file(), "the service made no first-run state"
        # The service reads its own state: the wizard, never "the set-up state is not available".
        door = tomllib.loads((SETTINGS / "front-door.toml").read_text())["bind"]
        status, body = first_run_get(door)
        assert status == 200 and body.get("step") == "admin", (status, body)
        # The program serves the screens of the commit being released, never an older web build.
        with urllib.request.urlopen(f"http://{door}/", timeout=10) as answer:
            screens_are_from(answer.read(), release_commit())
        # Administrators, the system and the service's account only.
        acl = run(["icacls", str(DATA / "first-run-code.txt")]).stdout
        assert "Everyone" not in acl and "BUILTIN\\Users" not in acl, acl
        # The code is taken with or without its dash: a wrong one counts, the right one is
        # not used up here (the check leaves the box at its first run).
        status, _ = first_run_post(door, "/v1/first-run/admin", {"code": "0000-0000", "name": "check", "password": "x" * 16})
        assert status == 401, status
        print(f"    /v1/first-run 200 step admin; code {code.group(1)[:2]}..-.... on the last page")
        # Set up, then installed again over the kept data: running, and "already set up".
        if walk:
            token = wizard(door, code.group(1), chosen)
        else:
            status, body = first_run_post(door, "/v1/first-run/admin", {"code": code.group(1), "name": "check", "password": "check-password-" + "x" * 8})
            assert status == 200, (status, body)
            token = json.loads(body)["token"]
        status, _ = first_run_post(door, "/v1/first-run/recovery", {}, token)
        assert status == 200, status
        status, _ = first_run_post(door, "/v1/first-run/finish", {"stored": True}, token)
        assert status == 200, status
        run([installer, "/S", f"/ROLE={chosen}"], timeout=600)
        assert machine.state() == "RUNNING", f"the reinstall left the service {machine.state()}"
        waited = machine.kyubi("first-run", "wait", "--seconds", "30").stdout.strip()
        assert waited == "finished", waited
        assert first_run_get(door)[0] == 410
        assert not (DATA / "first-run-code.txt").exists(), "a code was shown for a box set up already"
        assert (LOGS / "install.log").read_text(encoding="utf-8", errors="replace").rstrip().endswith(
            "Already set up: sign in with your name and password."), "the reinstall did not say it was set up"
        print("    reinstall over a finished set-up: running, /v1/first-run 410, no code")
    run([str(PROGRAM / "Uninstall.exe"), "/S"], timeout=600)
    until(lambda: machine.state() == "MISSING" and not KYUBI.exists(), "the service and program to go", 120)


@step("reset a test box (uninstall /S /DELETEDATA deletes everything, secrets included)")
def reset(machine, installer, chosen):
    run([installer, "/S", f"/ROLE={chosen}"], timeout=600)
    until(lambda: KYUBI.is_file(), "the program", 60)
    # The secrets folder the service's account alone holds (made by the first run above).
    secrets = DATA / "secrets"
    profiles = tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text())["profiles"]
    if PACKAGE["first_run_role"] in profiles[chosen]["roles"]:
        assert secrets.is_dir(), "the first run left no secrets to delete"
    run([str(PROGRAM / "Uninstall.exe"), "/S", "/DELETEDATA"], timeout=600)
    until(lambda: machine.state() == "MISSING" and not KYUBI.exists(), "the service and program to go", 120)
    until(lambda: not DATA.exists() and not SETTINGS.exists() and not LOGS.exists(),
          "the data, settings and logs to be deleted", 120)


@step("adapters (/S /ADAPTERS=a,b), then Modify unticks one")
def adapters(machine, installer):
    shipped = expected_adapters("everything")
    assert len(shipped) >= 2, f"this installer ships {shipped}"
    two = shipped[:2]
    run([installer, "/S", "/ROLE=edge", f"/ADAPTERS={','.join(two)}"], timeout=600)
    until(lambda: KYUBI.is_file(), "the program", 60)
    assert installed_adapters(machine) == sorted(two), installed_adapters(machine)
    # Modify (the installer kept beside the program, as Apps & features runs it): one unticked.
    assert (PROGRAM / "Kyubi-Setup.exe").is_file(), "no installer kept for Modify"
    run([str(PROGRAM / "Kyubi-Setup.exe"), "/S", f"/ADAPTERS={two[0]}"], timeout=600)
    assert installed_adapters(machine) == [two[0]], installed_adapters(machine)
    # An adapter this installer does not carry: refused (exit 3) before anything changes.
    done = run([installer, "/S", "/ADAPTERS=not-an-adapter"], check=False, timeout=600)
    assert done.returncode == 3, done.returncode
    assert installed_adapters(machine) == [two[0]], installed_adapters(machine)
    print(f"    /ADAPTERS installed {two}; Modify left {two[0]}; an unknown one refused")
    run([str(PROGRAM / "Uninstall.exe"), "/S", "/DELETEDATA"], timeout=600)
    until(lambda: machine.state() == "MISSING" and not KYUBI.exists(), "the service and program to go", 120)


def setup_edit(door, token, edit):
    """One set-up draft edit as the screens make it: review on the draft, apply, wait for its job.
    Returns the job's last progress."""
    status, current = door_call(door, "POST", "/v1/look", {"operation": "setup_draft"}, token)
    assert status == 200, (status, current)
    status, review = door_call(door, "POST", "/v1/set-up/review",
                               {"resource": "draft", "candidate": {"id": "setup-draft", "digest": current["view"]},
                                "edit": edit}, token)
    assert status == 200, (status, review)
    digest = review.get("digest") or review.get("review", {}).get("digest")
    status, job = door_call(door, "POST", "/v1/set-up/apply", {"digest": digest, "approvals": []}, token)
    assert status == 200, (status, job)
    progress = {}
    def ended():
        nonlocal progress
        progress = door_call(door, "POST", "/v1/jobs/progress", job, token)[1]
        return progress.get("state") in ("complete", "failed")
    until(ended, f"the set-up edit {edit['edit']}", 180)
    return progress


@step("an MQTT TLS source in set-up (service account): Choose points lists what the broker has")
def mqtt_tls_browse(machine, installer, mosquitto, tls):
    """The owner's case: the service, a set-up draft only (nothing applied), an MQTT source over
    TLS with its CA under the settings folder and its login in the secret store. Choose points
    starts the adapter as the service's account and lists the points a publisher sends."""
    mosquitto, tls = Path(mosquitto), Path(tls)
    for needed in [mosquitto / "mosquitto.exe", mosquitto / "mosquitto_pub.exe",
                   tls / "ca.pem", tls / "server.pem", tls / "server.key"]:
        assert needed.is_file(), f"missing {needed}"
    work = Path(tempfile.mkdtemp(prefix="kyubi-mqtt-tls-"))
    (work / "mosquitto.conf").write_text(
        "listener 8883 127.0.0.1\n"
        f"cafile {tls / 'ca.pem'}\ncertfile {tls / 'server.pem'}\nkeyfile {tls / 'server.key'}\n"
        "allow_anonymous true\n", encoding="utf-8")
    broker = subprocess.Popen([str(mosquitto / "mosquitto.exe"), "-c", str(work / "mosquitto.conf")])
    publisher = None
    try:
        run([installer, "/S", "/ROLE=everything"], timeout=600)
        until(lambda: KYUBI.is_file(), "the program", 60)
        door = tomllib.loads((SETTINGS / "front-door.toml").read_text())["bind"]
        text = (DATA / "first-run-code.txt").read_text(encoding="utf-8")
        code = re.search(r"^One-time code: (\d{4}-\d{4})\s*$", text, re.M).group(1)
        status, body = first_run_post(door, "/v1/first-run/admin", {"code": code, "name": "check", "password": "check-password-" + "x" * 8})
        assert status == 200, (status, body)
        token = json.loads(body)["token"]
        # The CA where the owner put it: the settings folder, readable by the service.
        ca = SETTINGS / "broker-ca.pem"
        ca.write_bytes((tls / "ca.pem").read_bytes())
        status, choices = door_call(door, "POST", "/v1/look", {"operation": "setup_choices"}, token)
        mqtt = next(a for a in choices["adapters"] if a["id"] == "native-mqtt-in")
        assert setup_edit(door, token, {"edit": "add", "direction": "in", "id": "broker-1",
                                        "adapter": mqtt["id"], "version": mqtt["version"]})["state"] == "complete"
        assert setup_edit(door, token, {"edit": "settings", "id": "broker-1", "values": {
            "host": "localhost", "port": "8883", "tls": "true", "ca_file": str(ca),
            "language": "topic-value.json", "topics": '["plant/#"]', "client_id_prefix": "kyubi-check-"}})["state"] == "complete"
        publisher = subprocess.Popen(
            ["cmd", "/c", f"for /L %i in (1,1,200) do @\"{mosquitto / 'mosquitto_pub.exe'}\" -h localhost -p 8883 "
             f"--cafile \"{tls / 'ca.pem'}\" -t plant/line1/pump3/speed -m %i & timeout /t 1 >nul"])
        assert setup_edit(door, token, {"edit": "browse", "id": "broker-1"})["state"] == "complete"
        status, current = door_call(door, "POST", "/v1/look", {"operation": "setup_draft"}, token)
        source = next(c for c in current["draft"]["sources"] if c["id"] == "broker-1")
        found = [p["channel"]["address"] for p in source["found"]]
        cause = (source.get("test") or {}).get("cause")
        assert "plant/line1/pump3/speed" in found, f"browse found {found}; said {cause!r}"
        # Nothing was applied: the source lives only in the draft.
        status, flows = door_call(door, "POST", "/v1/look", {"operation": "sources"}, token)
        assert "broker-1" not in json.dumps(flows), "the browse applied the source"
        # Never silent: the browse and its outcome are in the program's log.
        logged = host_log()
        assert "Browse of source broker-1" in logged, "the browse left nothing in the log"
        assert "\u00e2\u20ac" not in logged, "the log holds double-encoded text"
        print(f"    TLS browse as the service found {len(found)} point(s) before anything was applied")
    finally:
        if publisher:
            publisher.kill()
        broker.kill()
        run([str(PROGRAM / "Uninstall.exe"), "/S", "/DELETEDATA"], check=False, timeout=600)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--installer", required=True)
    parser.add_argument("--role", default=PACKAGE["role_default"],
                        help="a role this installer offers, for the last step")
    parser.add_argument("--mosquitto", help="a folder with mosquitto.exe and mosquitto_pub.exe: "
                        "adds the MQTT TLS browse step (with --tls)")
    parser.add_argument("--tls", help="a folder with ca.pem, server.pem and server.key for that broker")
    parser.add_argument("--wizard", action="store_true",
                        help="walk the first run (uses the code): admin, and the set-up lists the "
                             "adapters the installer ticked for the role")
    args = parser.parse_args()
    if os.name != "nt":
        raise SystemExit("windows_check.py installs a Windows service; run it on Windows")
    machine = Machine()
    work = Path(tempfile.mkdtemp(prefix="kyubi-windows-check-"))
    producer = None
    try:
        refused(machine, str(Path(args.installer).resolve()))
        install(machine, str(Path(args.installer).resolve()))
        producer = source(machine, work)
        start(machine)
        stop(machine)
        kill(machine)
        uninstall(machine)
        role(machine, str(Path(args.installer).resolve()), args.role, args.wizard)
        reset(machine, str(Path(args.installer).resolve()), args.role)
        adapters(machine, str(Path(args.installer).resolve()))
        if args.mosquitto and args.tls:
            mqtt_tls_browse(machine, str(Path(args.installer).resolve()), args.mosquitto, args.tls)
    finally:
        if producer:
            producer.kill()
    report()
    print("WINDOWS CHECK PASSED")


if __name__ == "__main__":
    main()
