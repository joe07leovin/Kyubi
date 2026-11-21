"""Install Kyubi's .deb and .rpm on disposable systemd machines and prove the service.

    python3 packaging/tests/linux_check.py --archive kyubi-linux-x64.tar.gz --profile edge

Builds both packages with tools/package_install.py, then on an Ubuntu machine (Podman, systemd
as process 1, the checkout mounted read-only at its own path):

  install      the account, folders and settings exist; the service is enabled, not started
  source       one smoke source set up as the service's account (packaging/tests/configure_source.py)
  start        the service starts and seals readings
  stop         stopped while readings arrive: the log verifies, nothing confirmed is missing
  kill         ended hard (SIGKILL): the service manager starts it again; the log verifies
  reboot       the machine restarts: the service comes back by itself, the log verifies
  refused      the log folder cannot be written: the service does not start, says why, and
               stops trying after the set number of starts
  remove       uninstall and purge: the program is gone, data and settings stay

and on Red Hat family machines: on RHEL 10 the .rpm installs, the service is enabled, uninstall
keeps the data; on RHEL 9, whose C library is older than the program needs, it is refused.
Every step is timed; the table at the end is what the lane's Result quotes.
"""

import argparse
import os
import shutil
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import PLACES, ROOT, TIMES, nothing_missing, report, run, sealed_values, sealing, step, until  # noqa: E402

LINUX, PACKAGE = PLACES["linux"], PLACES["package"]
NAME, USER = PACKAGE["name"], PACKAGE["user"]
CONFIG = f"{LINUX['settings']}/kyubi.toml"


class Machine:
    """A disposable systemd machine in Podman."""

    def __init__(self, image, name, mounts, data=None):
        self.name = name
        run(["podman", "rm", "-f", name], check=False)
        volumes = sum((["-v", f"{source}:{target}:ro"] for source, target in mounts), [])
        if data:
            # The data folder on a real disk: a container's own overlay is refused by the log,
            # as it should be, so the machine gets a data disk like a real one.
            volumes += ["-v", f"{data}:{LINUX['data']}"]
        run(["podman", "run", "-d", "--name", name, "--hostname", "kyubi-check",
             "--systemd=always", *volumes, image])
        self.wait_booted()

    def sh(self, script, *, check=True, timeout=600):
        return run(["podman", "exec", self.name, "sh", "-c", script], check=check, timeout=timeout)

    def wait_booted(self):
        until(lambda: self.sh("systemctl is-system-running", check=False).stdout.strip()
              in ("running", "degraded"), "the machine to boot", 120)

    def kyubi(self, *words, check=True):
        quoted = " ".join(f"'{word}'" for word in words)
        return self.sh(f"runuser -u {USER} -- {LINUX['command']} --config {CONFIG} {quoted}", check=check)

    def start(self):
        """A person's start: systemd counts every start toward its limit, so clear the count."""
        self.sh(f"systemctl reset-failed {NAME}; systemctl start {NAME}")

    def state(self):
        return self.sh(f"systemctl is-active {NAME}", check=False).stdout.strip()

    def remove(self):
        run(["podman", "rm", "-f", self.name], check=False)


def build(args, out):
    run([sys.executable, str(ROOT / "tools/package_install.py"), "linux", "--archive", args.archive,
         "--profile", args.profile, "--version", args.version, "--out", str(out)])
    deb = next(out.glob("*.deb"))
    rpm = next(out.glob("*.rpm"))
    return deb, rpm


def image(containerfile, tag):
    context = Path(tempfile.mkdtemp(prefix="kyubi-check-image-"))
    try:
        proxy_ca = Path(os.environ.get("KYUBI_CHECK_PROXY_CA", "/root/.ccr/ca-bundle.crt"))
        (context / "proxy-ca.crt").write_bytes(proxy_ca.read_bytes() if proxy_ca.is_file() else b"")
        shutil.copy(containerfile, context / "Containerfile")
        proxies = sum((["--build-arg", name] for name in ("HTTPS_PROXY", "HTTP_PROXY") if name in os.environ), [])
        run(["podman", "build", "-q", "--network", "host", *proxies, "-t", tag, str(context)], timeout=1200)
    finally:
        shutil.rmtree(context)


def ubuntu(deb, disk):
    data = Path(tempfile.mkdtemp(prefix="kyubi-check-data-", dir=disk))
    machine = Machine("kyubi-check-ubuntu", "kyubi-check-ubuntu", [(ROOT, ROOT), (deb.parent, "/packages")],
                      data=data)
    try:
        install(machine, deb)
        endpoint = source(machine)
        start(machine)
        stop(machine)
        kill(machine)
        reboot(machine, endpoint)
        refused(machine)
        remove(machine)
    finally:
        if os.environ.get("KYUBI_CHECK_KEEP") != "1":
            machine.remove()
            run(["podman", "unshare", "rm", "-rf", str(data)], check=False)
            shutil.rmtree(data, ignore_errors=True)


@step("install (.deb)")
def install(machine, deb):
    machine.sh(f"dpkg -i /packages/{deb.name}")
    machine.sh(f"getent passwd {USER}")
    for folder in (LINUX["data"], LINUX["settings"], LINUX["logs"]):
        owner = machine.sh(f"stat -c '%U %a' {folder}").stdout.split()
        assert owner == [USER, "750"], f"{folder}: {owner}"
    settings = machine.sh(f"cat {CONFIG}").stdout
    assert 'id = "kyubi-check"' in settings and LINUX["data"] in settings, settings
    assert machine.sh(f"systemctl is-enabled {NAME}").stdout.strip() == "enabled"
    assert machine.state() == "inactive", "started before a source was set up"
    # Hardening the unit asks for, as systemd sees it.
    shown = machine.sh(f"systemctl show {NAME} -p User -p ProtectSystem -p NoNewPrivileges -p KillMode").stdout
    for expected in (f"User={USER}", "ProtectSystem=strict", "NoNewPrivileges=yes", "KillMode=mixed"):
        assert expected in shown, shown


@step("source")
def source(machine):
    machine.sh("systemd-run --unit=kyubi-check-producer --property=Restart=always "
               f"python3 {ROOT}/connectors/native-http-in/simulate.py 0")
    ready = []

    def port():
        log = machine.sh("journalctl -u kyubi-check-producer -o cat", check=False).stdout
        ready[:] = [line.split()[1] for line in log.splitlines() if line.startswith("READY ")]
        return bool(ready)
    until(port, "the producer", 30)
    kyubi = f"runuser -u {USER} -- {LINUX['command']} --config {CONFIG}"
    machine.sh(f"python3 {ROOT}/packaging/tests/configure_source.py --case native-http-in "
               f"--endpoint {ready[-1]} --kyubi '{kyubi}' --owner {USER} "
               f"--work /var/tmp/kyubi-check --state {LINUX['data']}")
    return ready[-1]


@step("start")
def start(machine):
    machine.start()
    until(lambda: machine.state() == "active", "the service to run", 30)
    sealing(machine, 20)


@step("stop while readings arrive")
def stop(machine):
    machine.sh(f"systemctl stop {NAME}", timeout=PACKAGE["stop_seconds"] + 30)
    assert machine.state() == "inactive"
    log = machine.sh(f"journalctl -u {NAME} -o cat").stdout
    assert "Running; stop with" in log, log[-2000:]
    top = nothing_missing(machine)
    print(f"    sealed 1..{top}, no gap, log verifies")


@step("kill hard, started again by systemd")
def kill(machine):
    before = len(sealed_values(machine))
    machine.start()
    sealing(machine, before + 10)
    machine.sh(f"systemctl kill -s KILL {NAME}")
    until(lambda: machine.sh(f"systemctl show {NAME} -p NRestarts").stdout.strip() != "NRestarts=0",
          "systemd to start it again", PACKAGE["restart_seconds"] + 30)
    until(lambda: machine.state() == "active", "the service to run again", 60)
    sealing(machine, len(sealed_values(machine)) + 10)
    machine.sh(f"systemctl stop {NAME}")
    top = nothing_missing(machine)
    print(f"    sealed 1..{top}, no gap, log verifies")


@step("reboot: the service comes back")
def reboot(machine, endpoint):
    machine.start()
    run(["podman", "restart", "-t", str(PACKAGE["stop_seconds"]), machine.name], timeout=300)
    machine.wait_booted()
    until(lambda: machine.state() == "active", "the service after the reboot", 60)
    # The producer was a one-off unit; start it again on the port Kyubi listens on.
    machine.sh(f"systemd-run --unit=kyubi-check-producer2 python3 "
               f"{ROOT}/connectors/native-http-in/simulate.py {endpoint.rsplit(':', 1)[1]}")
    sealing(machine, len(sealed_values(machine)) + 10)
    machine.sh(f"systemctl stop {NAME}")
    top = nothing_missing(machine)
    print(f"    sealed 1..{top} across the reboot, no gap, log verifies")


@step("missing log folder: no start, no new log, says why")
def refused(machine):
    # A data disk that did not mount, a folder moved away: the service must not start a new
    # log elsewhere. systemd refuses before Kyubi runs and names the missing folder.
    raw = f"{LINUX['data']}/raw"
    machine.sh(f"mv {raw} {raw}.away && systemctl reset-failed {NAME}")
    refused_start = machine.sh(f"systemctl start {NAME}", check=False)
    assert refused_start.returncode != 0, "the start was not refused"
    assert machine.state() != "active"
    status = machine.sh(f"systemctl status {NAME} --no-pager", check=False).stdout
    reasons = [line.strip() for line in status.splitlines() if f"AssertPathIsDirectory={raw}" in line]
    print(f"    refused: {reasons[-1] if reasons else status[-400:]}")
    assert reasons, status
    assert machine.sh(f"test -e {raw}", check=False).returncode != 0, "a new log folder was made"
    assert machine.sh(f"systemctl show {NAME} -p NRestarts").stdout.strip() == "NRestarts=0"
    machine.sh(f"mv {raw}.away {raw}")
    machine.start()
    until(lambda: machine.state() == "active", "the service with its log back", 30)
    machine.sh(f"systemctl stop {NAME}")
    nothing_missing(machine)


@step("remove and purge keep the data")
def remove(machine):
    before = machine.sh(f"du -sb {LINUX['data']}").stdout.split()[0]
    machine.sh(f"dpkg -r {NAME}")
    assert machine.sh(f"test -e {LINUX['program']}/kyubi", check=False).returncode != 0
    machine.sh(f"dpkg --purge {NAME}")
    after = machine.sh(f"du -sb {LINUX['data']}").stdout.split()[0]
    assert before == after, (before, after)
    machine.sh(f"test -f {CONFIG}")
    assert machine.sh(f"systemctl cat {NAME}", check=False).returncode != 0, "the unit is still there"


# Red Hat family machines that boot systemd as they are, pinned by digest: RHEL 10 has a C
# library new enough for the release program, RHEL 9 does not and must be refused clearly.
RHEL_NEW = "docker.io/redhat/ubi10-init@sha256:56b166666bfea9e23148aea63e035690dec4aca88372da83de0012d466aa5183"
RHEL_OLD = "docker.io/redhat/ubi9-init@sha256:84f3207555ff5f0aacd51e34b1e8fcaf2714375ead0733aefc57f5b0ac9ba944"


def red_hat(rpm):
    machine = Machine(RHEL_NEW, "kyubi-check-rhel10", [(rpm.parent, "/packages")])
    try:
        rpm_install(machine, rpm)
        rpm_remove(machine, rpm)
    finally:
        if os.environ.get("KYUBI_CHECK_KEEP") != "1":
            machine.remove()
    machine = Machine(RHEL_OLD, "kyubi-check-rhel9", [(rpm.parent, "/packages")])
    try:
        rpm_too_old(machine, rpm)
    finally:
        machine.remove()


@step("install (.rpm, RHEL 10)")
def rpm_install(machine, rpm):
    machine.sh(f"rpm -i /packages/{rpm.name}")
    machine.sh(f"getent passwd {USER}")
    for folder in (LINUX["data"], f"{LINUX['data']}/raw", LINUX["settings"], LINUX["logs"]):
        owner = machine.sh(f"stat -c '%U %a' {folder}").stdout.split()
        assert owner == [USER, "750"], f"{folder}: {owner}"
    assert machine.sh(f"systemctl is-enabled {NAME}").stdout.strip() == "enabled"
    assert machine.state() == "inactive", "started before a source was set up"
    machine.kyubi("--version")
    machine.sh(f"runuser -u {USER} -- touch {LINUX['data']}/kept")


@step("remove (.rpm) keeps the data")
def rpm_remove(machine, rpm):
    machine.sh(f"rpm -e {NAME}")
    machine.sh(f"test -f {LINUX['data']}/kept && test -f {CONFIG}")
    assert machine.sh(f"test -e {LINUX['program']}/kyubi", check=False).returncode != 0
    assert machine.sh(f"systemctl cat {NAME}", check=False).returncode != 0, "the unit is still there"


@step("too old a system (RHEL 9) is refused with its reason")
def rpm_too_old(machine, rpm):
    refused = machine.sh(f"rpm -i /packages/{rpm.name}", check=False)
    assert refused.returncode != 0, "installed on a C library the program cannot run on"
    reason = (refused.stdout + refused.stderr).strip()
    assert "glibc" in reason, reason
    print(f"    refused: {reason.splitlines()[-1].strip()}")
    assert machine.sh(f"test -e {LINUX['program']}", check=False).returncode != 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--archive", required=True)
    parser.add_argument("--profile", default="edge")
    parser.add_argument("--version", default="0.1.0")
    parser.add_argument("--skip-rpm", action="store_true")
    parser.add_argument("--disk", default=str(ROOT / "target"),
                        help="a folder on a disk the log accepts (ext4, xfs, ...) for the data")
    args = parser.parse_args()
    out = Path(tempfile.mkdtemp(prefix="kyubi-check-packages-"))
    try:
        started = time.monotonic()
        deb, rpm = build(args, out)
        TIMES.append(("build .deb and .rpm", time.monotonic() - started))
        for package in (deb, rpm):
            print(f"{package.name}  {package.stat().st_size} bytes")
        image(Path(__file__).with_name("systemd-ubuntu.Containerfile"), "kyubi-check-ubuntu")
        ubuntu(deb, Path(args.disk))
        if not args.skip_rpm:
            red_hat(rpm)
    finally:
        shutil.rmtree(out)
    report()
    print("LINUX CHECK PASSED")


if __name__ == "__main__":
    main()
