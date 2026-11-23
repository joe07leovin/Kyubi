"""Install Kyubi's .deb and .rpm on disposable systemd machines and prove the service.

    python3 packaging/tests/linux_check.py --archive kyubi-edge-linux-x64.tar.gz \
        --adapter target/x86_64-unknown-linux-gnu/release/native-http-in

Both packages are built with tools/package_install.py. On the oldest systems we support the
whole service is proven, as below; on the newest, install and remove. Each machine runs in
Podman with systemd as process 1 and its data folder on a real disk (`--disk`); this host drives
it, so the machine needs nothing but systemd:

  install      the account, folders and settings exist; the service is enabled, not started
  source       one smoke source set up as the service's account (configure_source.py); the
               producer runs on this host and sends numbered readings
  start        the service starts and seals readings
  stop         stopped while readings arrive: the log verifies, nothing confirmed is missing
  kill         ended hard (SIGKILL): the service manager starts it again; the log verifies
  reboot       the machine restarts: the service comes back by itself, the log verifies
  refused      the log folder is missing: the service does not start, makes no new log,
               and names the folder
  remove       uninstall (and purge): the program is gone, data and settings stay

`--adapter` is the source package's program, built for the same C library baseline as Kyubi.
Every step is timed; the table at the end is what the lane's Result quotes.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import PLACES, ROOT, TIMES, nothing_missing, release_commit, report, run, screens_are_from, sealed_values, sealing, step, until  # noqa: E402

LINUX, PACKAGE = PLACES["linux"], PLACES["package"]
NAME, USER = PACKAGE["name"], PACKAGE["user"]
CONFIG = f"{LINUX['settings']}/kyubi.toml"

# Disposable machines, pinned by digest. "init" images boot systemd as they are; the Ubuntu
# ones get systemd from Ubuntu's archive first (systemd-ubuntu.Containerfile).
UBUNTU_OLDEST = "docker.io/library/ubuntu@sha256:8feb4d8ca5354def3d8fce243717141ce31e2c428701f6682bd2fafe15388214"  # 20.04
UBUNTU_NEWEST = "docker.io/library/ubuntu@sha256:9a04f13b3f80ef056361e30868593b1cfd2279fe19e4081cb93a90bf56819d6a"  # 24.04
RHEL_OLDEST = "docker.io/redhat/ubi8-init@sha256:55dbe0d417c7a8c883f5cd3f4500cd057dccacf05cc8fe66f45f318280fe7d33"
RHEL_NEWEST = "docker.io/redhat/ubi10-init@sha256:56b166666bfea9e23148aea63e035690dec4aca88372da83de0012d466aa5183"


class Machine:
    """A disposable systemd machine in Podman, on this host's network."""

    def __init__(self, image, name, label, package, mounts, data):
        self.name, self.label, self.package = name, label, package
        run(["podman", "rm", "-f", name], check=False)
        volumes = sum((["-v", f"{source}:{target}"] for source, target in mounts), [])
        # The data folder on a real disk: a container's own overlay is refused by the log, as it
        # should be, so the machine gets a data disk like a real one.
        volumes += ["-v", f"{data}:{LINUX['data']}"]
        run(["podman", "run", "-d", "--name", name, "--hostname", "kyubi-check", "--network", "host",
             "--systemd=always", *volumes, image])
        self.wait_booted()

    def sh(self, script, *, check=True, timeout=600):
        return run(["podman", "exec", self.name, "sh", "-c", script], check=check, timeout=timeout)

    def wait_booted(self):
        until(lambda: self.sh("systemctl is-system-running", check=False).stdout.strip()
              in ("running", "degraded"), "the machine to boot", 120)

    def command(self):
        return ["podman", "exec", self.name, "runuser", "-u", USER, "--", LINUX["command"], "--config", CONFIG]

    def kyubi(self, *words, check=True):
        return run([*self.command(), *words], check=check)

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
    return next(out.glob("*.deb")), next(out.glob("*.rpm"))


def ubuntu_image(base, tag):
    context = Path(tempfile.mkdtemp(prefix="kyubi-check-image-"))
    try:
        proxy_ca = Path(os.environ.get("KYUBI_CHECK_PROXY_CA", "/root/.ccr/ca-bundle.crt"))
        (context / "proxy-ca.crt").write_bytes(proxy_ca.read_bytes() if proxy_ca.is_file() else b"")
        shutil.copy(Path(__file__).with_name("systemd-ubuntu.Containerfile"), context / "Containerfile")
        proxies = sum((["--build-arg", name] for name in ("HTTPS_PROXY", "HTTP_PROXY") if name in os.environ), [])
        run(["podman", "build", "-q", "--network", "host", "--build-arg", f"BASE={base}", *proxies,
             "-t", tag, str(context)], timeout=1200)
    finally:
        shutil.rmtree(context)
    return tag


def install(machine):
    @step(f"install ({machine.label})")
    def body():
        tool = "dpkg -i" if machine.package.suffix == ".deb" else "rpm -i"
        machine.sh(f"{tool} /packages/{machine.package.name}")
        machine.sh(f"getent passwd {USER}")
        for folder in (LINUX["data"], f"{LINUX['data']}/raw", LINUX["settings"], LINUX["logs"]):
            owner = machine.sh(f"stat -c '%U %a' {folder}").stdout.split()
            assert owner == [USER, "750"], f"{folder}: {owner}"
        settings = machine.sh(f"cat {CONFIG}").stdout
        assert 'id = "kyubi-check"' in settings and LINUX["data"] in settings, settings
        assert machine.sh(f"systemctl is-enabled {NAME}").stdout.strip() == "enabled"
        assert machine.state() == "inactive", "started before a source was set up"
        shown = machine.sh(f"systemctl show {NAME} -p User -p ProtectSystem -p NoNewPrivileges -p KillMode").stdout
        for expected in (f"User={USER}", "ProtectSystem=strict", "NoNewPrivileges=yes", "KillMode=mixed"):
            assert expected in shown, shown
        machine.kyubi("--version")
        # The program embeds the screens of the commit being released, never an older web build.
        if machine.kyubi("first-run", "--help", check=False).returncode == 0:
            binary = machine.sh(f"readlink -f {LINUX['command']}").stdout.strip()
            marker = machine.sh(f"grep -ao 'kyubi-build\" content=\"[^\"]*' {binary} | head -1").stdout
            screens_are_from(f'<meta name="{marker.strip()}">'.encode(), release_commit())
        # A build with the screen: the set-up Form's Schema step offers the schema packs shipped
        # beside the program (packaging/data-folders.toml), as a new site names no folder.
        if machine.kyubi("first-run", "--help", check=False).returncode == 0:
            schemas = machine.kyubi("first-run", "schemas").stdout
            assert f"{LINUX['program']}/context/schema" in schemas, schemas
            assert re.search(r"^\s+isa95$", schemas, re.M), schemas
            machine.sh(f"test -f {LINUX['program']}/connectors/ask-claude/provider.toml")
    body()


def source(machine, adapter, work):
    @step(f"source ({machine.label})")
    def body():
        producer = subprocess.Popen([sys.executable, str(ROOT / "connectors/native-http-in/simulate.py"), "0"],
                                    stdout=subprocess.PIPE, text=True)
        endpoint = producer.stdout.readline().split()[1]
        uid = machine.sh(f"id -u {USER}").stdout.strip()
        run([sys.executable, str(ROOT / "packaging/tests/configure_source.py"), "--case", "native-http-in",
             "--endpoint", endpoint, "--kyubi", " ".join(machine.command()), "--owner", uid,
             "--work", str(work), "--state", LINUX["data"], "--artifact", str(adapter)])
        return producer
    return body()


def service(machine):
    @step(f"start ({machine.label})")
    def start():
        machine.start()
        until(lambda: machine.state() == "active", "the service to run", 30)
        sealing(machine, 20)

    @step(f"stop while readings arrive ({machine.label})")
    def stop():
        machine.sh(f"systemctl stop {NAME}", timeout=PACKAGE["stop_seconds"] + 30)
        assert machine.state() == "inactive"
        log = machine.sh(f"journalctl -u {NAME} -o cat").stdout
        assert "Running; stop with" in log and "Stopped:" in log, log[-2000:]
        print(f"    sealed 1..{nothing_missing(machine)}, no gap, log verifies")

    @step(f"kill hard, started again by systemd ({machine.label})")
    def kill():
        machine.start()
        sealing(machine, len(sealed_values(machine)) + 10)
        machine.sh(f"systemctl kill -s KILL {NAME}")
        until(lambda: machine.sh(f"systemctl show {NAME} -p NRestarts").stdout.strip() != "NRestarts=0",
              "systemd to start it again", PACKAGE["restart_seconds"] + 30)
        until(lambda: machine.state() == "active", "the service to run again", 60)
        sealing(machine, len(sealed_values(machine)) + 10)
        machine.sh(f"systemctl stop {NAME}")
        print(f"    sealed 1..{nothing_missing(machine)}, no gap, log verifies")

    @step(f"reboot: the service comes back ({machine.label})")
    def reboot():
        machine.start()
        run(["podman", "restart", "-t", str(PACKAGE["stop_seconds"]), machine.name], timeout=300)
        machine.wait_booted()
        until(lambda: machine.state() == "active", "the service after the reboot", 60)
        sealing(machine, len(sealed_values(machine)) + 10)
        machine.sh(f"systemctl stop {NAME}")
        print(f"    sealed 1..{nothing_missing(machine)} across the reboot, no gap, log verifies")

    @step(f"missing log folder: no start, no new log, says why ({machine.label})")
    def refused():
        # A data disk that did not mount, a folder moved away: the service must not start a new
        # log elsewhere. systemd refuses before Kyubi runs and names the missing folder.
        raw = f"{LINUX['data']}/raw"
        machine.sh(f"mv {raw} {raw}.away && systemctl reset-failed {NAME}")
        assert machine.sh(f"systemctl start {NAME}", check=False).returncode != 0, "the start was not refused"
        assert machine.state() != "active"
        status = machine.sh(f"systemctl status {NAME} --no-pager", check=False).stdout
        reasons = [line.strip() for line in status.splitlines() if f"AssertPathIsDirectory={raw}" in line]
        print(f"    refused: {reasons[-1] if reasons else status[-400:]}")
        assert reasons, status
        assert machine.sh(f"test -e {raw}", check=False).returncode != 0, "a new log folder was made"
        machine.sh(f"mv {raw}.away {raw}")
        machine.start()
        until(lambda: machine.state() == "active", "the service with its log back", 30)
        machine.sh(f"systemctl stop {NAME}")
        nothing_missing(machine)

    start()
    stop()
    kill()
    reboot()
    refused()


def remove(machine):
    @step(f"remove keeps the data ({machine.label})")
    def body():
        machine.sh(f"runuser -u {USER} -- touch {LINUX['data']}/kept")
        before = machine.sh(f"du -sb {LINUX['data']}").stdout.split()[0]
        if machine.package.suffix == ".deb":
            machine.sh(f"dpkg -r {NAME} && dpkg --purge {NAME}")
        else:
            machine.sh(f"rpm -e {NAME}")
        assert machine.sh(f"test -e {LINUX['program']}/kyubi", check=False).returncode != 0, "program left"
        assert machine.sh(f"du -sb {LINUX['data']}").stdout.split()[0] == before, "data changed"
        machine.sh(f"test -f {CONFIG}")
        assert machine.sh(f"systemctl cat {NAME}", check=False).returncode != 0, "the unit is still there"
    body()


def prove(image, name, label, package, disk, adapter, whole):
    data = Path(tempfile.mkdtemp(prefix="kyubi-check-data-", dir=disk))
    work = Path(tempfile.mkdtemp(prefix="kyubi-check-work-", dir=disk))
    machine = Machine(image, name, label, package, [(package.parent, "/packages"), (work, work)], data)
    producer = None
    try:
        install(machine)
        if whole:
            producer = source(machine, adapter, work)
            service(machine)
        remove(machine)
    finally:
        if producer:
            producer.kill()
        if os.environ.get("KYUBI_CHECK_KEEP") != "1":
            machine.remove()
            shutil.rmtree(data, ignore_errors=True)
            shutil.rmtree(work, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--archive", required=True)
    parser.add_argument("--adapter", required=True,
                        help="native-http-in built for the same C library baseline as the archive")
    parser.add_argument("--profile", default="edge")
    parser.add_argument("--version", default="0.1.0")
    parser.add_argument("--disk", default=str(ROOT / "target"),
                        help="a folder on a disk the log accepts (ext4, xfs, ...) for the data")
    args = parser.parse_args()
    out = Path(tempfile.mkdtemp(prefix="kyubi-check-packages-"))
    adapter = Path(args.adapter).resolve()
    try:
        started = time.monotonic()
        deb, rpm = build(args, out)
        TIMES.append(("build .deb and .rpm", time.monotonic() - started))
        for package in (deb, rpm):
            print(f"{package.name}  {package.stat().st_size} bytes")
        oldest = ubuntu_image(UBUNTU_OLDEST, "kyubi-check-ubuntu-oldest")
        newest = ubuntu_image(UBUNTU_NEWEST, "kyubi-check-ubuntu-newest")
        prove(RHEL_OLDEST, "kyubi-check-rhel8", "RHEL 8, .rpm", rpm, args.disk, adapter, whole=True)
        prove(oldest, "kyubi-check-ubuntu2004", "Ubuntu 20.04, .deb", deb, args.disk, adapter, whole=True)
        prove(RHEL_NEWEST, "kyubi-check-rhel10", "RHEL 10, .rpm", rpm, args.disk, adapter, whole=False)
        prove(newest, "kyubi-check-ubuntu2404", "Ubuntu 24.04, .deb", deb, args.disk, adapter, whole=False)
    finally:
        shutil.rmtree(out)
    report()
    print("LINUX CHECK PASSED")


if __name__ == "__main__":
    main()
