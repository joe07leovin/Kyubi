"""Nexo on Kubernetes and two plant boxes in AWS, end to end, in one command.

    python3 tools/cloud/harness.py plan
    python3 tools/cloud/harness.py run --operator-cidr 203.0.113.7/32 \\
        --central-image dist/kyubi-central-linux-x64.oci.tar --site-package dist/kyubi_0.1.0_amd64.deb \\
        --packages target/release

`plan` touches no cloud: it checks the tools and the inputs, validates and tests the Terraform
layout (deploy/cloud/aws), lints and renders the chart for Nexo, and lists the steps. `run`
needs AWS keys and does: up, central, sites, cross-site, outage, update, rollback, then
teardown, always (also after a failure; `--keep` leaves the machines for a person to look).
Every size, version and wait is in tools/cloud/harness.toml.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import ipaddress
import json
import os
import runpy
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.request
from collections.abc import Callable
from pathlib import Path

import tomllib

ROOT = Path(__file__).resolve().parents[2]
LAYOUT = ROOT / "deploy/cloud/aws"
CHART = ROOT / "packaging/helm"
SETTINGS_FILE = Path(__file__).with_name("harness.toml")
STEPS = ("up", "central", "sites", "cross-site", "outage", "update", "rollback")
# What `plan` needs, and what `run` needs on top.
TOOLS = ("terraform", "helm", "openssl")
RUN_TOOLS = ("ssh", "scp", "ssh-keygen")
SECTIONS = {"aws", "build", "nexo", "outage", "waits"}


class StepFailed(Exception):
    """A step did not give what it proves."""


def settings(path: Path = SETTINGS_FILE) -> dict:
    """The harness settings; an unknown or missing section is refused."""
    value = tomllib.loads(path.read_text(encoding="utf-8"))
    if set(value) != SECTIONS:
        raise SystemExit(f"{path.name}: sections must be exactly {sorted(SECTIONS)}, not {sorted(value)}")
    return value


def operator(cidr: str) -> str:
    """The operator's address range: one address or a small range, never the whole internet."""
    network = ipaddress.ip_network(cidr, strict=False)
    if network.version != 4 or network.prefixlen < 24:
        raise SystemExit("--operator-cidr must be your own IPv4 address (a /32) or a range of /24 or narrower")
    return str(network)


def missing_credentials(environment: dict, choices: list[list[str]]) -> list[str] | None:
    """None when one set of AWS credentials is present; else the first set's names."""
    for names in choices:
        if all(environment.get(name) for name in names):
            return None
    return choices[0]


class Shell:
    """Runs local programs; the one place a process starts (tests replace it)."""

    def __init__(self, timeout: int):
        self.timeout = timeout

    def run(self, argv: list, *, cwd: Path | None = None, env: dict | None = None,
            input: bytes | None = None) -> str:
        done = subprocess.run([str(a) for a in argv], cwd=cwd, env=env, input=input,
                              capture_output=True, timeout=self.timeout, check=False)
        if done.returncode != 0:
            raise StepFailed(f"{Path(str(argv[0])).name} {' '.join(map(str, argv[1:3]))} failed: "
                             f"{done.stderr.decode(errors='replace')[-2000:]}")
        return done.stdout.decode(errors="replace")


class Terraform:
    """The run's own copy of the layout, its state beside it in the evidence folder."""

    def __init__(self, shell: Shell, folder: Path, variables: dict):
        self.shell, self.folder = shell, folder
        self.variables = folder / "run.tfvars.json"
        if not folder.exists():
            shutil.copytree(LAYOUT, folder, ignore=shutil.ignore_patterns(".terraform*", "*.tfstate*", "tests"))
        self.variables.write_text(json.dumps(variables, indent=1), encoding="utf-8")

    def __call__(self, *words: str) -> str:
        return self.shell.run(["terraform", *words], cwd=self.folder,
                              env=dict(os.environ, TF_IN_AUTOMATION="1"))

    def up(self) -> dict:
        self("init", "-input=false")
        self("apply", "-input=false", "-auto-approve", f"-var-file={self.variables.name}")
        return {k: v["value"] for k, v in json.loads(self("output", "-json")).items()}

    def down(self) -> list[str]:
        """Destroy everything; what the state still lists afterwards (nothing, when it worked)."""
        self("destroy", "-input=false", "-auto-approve", f"-var-file={self.variables.name}")
        return [line for line in self("state", "list").splitlines() if line.strip()]


class Ssh:
    """Commands on the run's machines, with the run's own key and known hosts."""

    def __init__(self, shell: Shell, evidence: Path, user: str):
        self.shell, self.user = shell, user
        self.options = ["-i", evidence / "ssh-key", "-o", f"UserKnownHostsFile={evidence / 'known_hosts'}",
                        "-o", "StrictHostKeyChecking=accept-new", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]

    def __call__(self, host: str, command: str, input: bytes | None = None) -> str:
        return self.shell.run(["ssh", *self.options, f"{self.user}@{host}", command], input=input)

    def put(self, host: str, local: Path, remote: str) -> None:
        self.shell.run(["scp", *self.options, "-r", local, f"{self.user}@{host}:{remote}"])


def pki(shell: Shell, folder: Path, address: str, days: int) -> None:
    """A disposable CA and Nexo's server certificate naming its public address."""
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)

    def openssl(*words):
        shell.run(["openssl", *words])
    for name in ("ca", "server"):
        openssl("genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", folder / f"{name}.key")
    openssl("req", "-new", "-x509", "-key", folder / "ca.key", "-out", folder / "ca.pem", "-subj", "/CN=Kyubi harness CA",
            "-days", str(days), "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    openssl("req", "-new", "-key", folder / "server.key", "-out", folder / "server.csr", "-subj", "/CN=nexo")
    (folder / "server.ext").write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n"
                                       f"extendedKeyUsage=serverAuth\nsubjectAltName=IP:{address}\n", encoding="ascii")
    openssl("x509", "-req", "-in", folder / "server.csr", "-CA", folder / "ca.pem", "-CAkey", folder / "ca.key",
            "-set_serial", str(secrets.randbits(120)), "-days", str(days), "-extfile", folder / "server.ext",
            "-out", folder / "server.pem")


class Nexo:
    """Nexo's front door, called from the operator's machine like a person and like a box."""

    def __init__(self, address: str, port: int, ca: Path, token: str, timeout: int):
        self.base, self.token, self.timeout = f"https://{address}:{port}", token, timeout
        self.context = ssl.create_default_context(cafile=str(ca))

    def call(self, operation: dict, path: str = "/v1/link", human: bool = False) -> dict:
        headers = {"Content-Type": "application/json"}
        if human:
            headers["Authorization"] = "Bearer " + self.token
        request = urllib.request.Request(self.base + path, data=json.dumps(operation).encode(), headers=headers)
        with urllib.request.urlopen(request, context=self.context, timeout=self.timeout) as response:
            return json.loads(response.read(8 * 1024 * 1024))

    def heads(self) -> dict[str, int]:
        """Each site's sealed head in Nexo's copy."""
        items = self.call({"operation": "sites", "after": None, "limit": 256}, "/v1/look", True)["items"]
        return {item["site"]: (item["head"] or {}).get("sequence", 0) for item in items}


def until(what: str, check: Callable[[], object], seconds: int, poll: int,
          clock: Callable[[], float] = time.monotonic, sleep: Callable[[float], None] = time.sleep):
    """`check()`'s first true answer within `seconds`; else the step fails, naming `what`."""
    deadline = clock() + seconds
    last = None
    while True:
        try:
            value = check()
            if value:
                return value
        except (StepFailed, OSError, ValueError, KeyError) as error:
            last = error
        if clock() >= deadline:
            raise StepFailed(f"{what} not within {seconds} s" + (f" (last: {last})" if last else ""))
        sleep(poll)


def advanced(before: dict[str, int], now: dict[str, int], sites: list[str], by: int = 1) -> bool:
    """Whether every site's head moved at least `by` past where it was."""
    return all(now.get(site, 0) >= before.get(site, 0) + by for site in sites)


class Run:
    """One run: its evidence folder, machines and the steps over them."""

    def __init__(self, args, config: dict, shell: Shell, evidence: Path):
        self.args, self.config, self.shell, self.evidence = args, config, shell, evidence
        self.waits = config["waits"]
        self.run_id = evidence.name
        aws = config["aws"]
        self.sites: list[str] = aws["sites"]
        self.terraform = Terraform(shell, evidence / "terraform", {
            "region": args.region or aws["region"], "run_id": self.run_id, "operator_cidr": args.operator_cidr,
            "ssh_public_key": (evidence / "ssh-key.pub").read_text(encoding="ascii").strip(),
            "central_instance_type": aws["central_instance_type"], "site_instance_type": aws["site_instance_type"],
            "sites": self.sites, "k3s_version": aws["k3s_version"], "lifetime_minutes": aws["lifetime_minutes"],
            "volume_gb": aws["volume_gb"], "vpc_cidr": aws["vpc_cidr"], "nexo_port": aws["nexo_port"],
        })
        self.addresses: dict = {}
        self.ssh: Ssh | None = None
        self.nexo: Nexo | None = None
        self.token = secrets.token_hex(32)

    # -- helpers ---------------------------------------------------------------------------
    def wait(self, what, check, seconds_key):
        return until(what, check, self.waits[seconds_key], self.waits["poll"])

    def kubectl(self, command: str, input: bytes | None = None) -> str:
        nexo = self.config["nexo"]
        return self.ssh(self.addresses["central"], f"sudo k3s kubectl -n {nexo['namespace']} {command}", input)

    def helm(self, *words: str) -> str:
        nexo = self.config["nexo"]
        return self.ssh(self.addresses["central"],
                        "sudo helm --kubeconfig /etc/rancher/k3s/k3s.yaml -n " + nexo["namespace"] + " " + " ".join(words))

    def verify_copies(self):
        """Each site's copy in Nexo verifies with the ordinary log reader."""
        program = self.places["program"]
        for site in self.sites:
            said = self.kubectl(f"exec {self.config['nexo']['release']}-0 -- {program}/kyubi verify "
                                f"--log {self.places['data']}/central/copies/{site}/raw")
            if "verified" not in said.lower():
                raise StepFailed(f"{site}'s copy in Nexo does not verify: {said.strip()[:300]}")

    def resumed(self, what: str):
        before = self.nexo.heads()
        self.wait(what, lambda: advanced(before, self.nexo.heads(), self.sites), "head_advance")
        self.verify_copies()

    # -- steps -----------------------------------------------------------------------------
    def up(self):
        self.addresses = self.terraform.up()
        self.ssh = Ssh(self.shell, self.evidence, self.addresses.get("ssh_user", "ubuntu"))
        for host in [self.addresses["central"], *self.addresses["sites"].values()]:
            self.wait(f"SSH on {host}", lambda host=host: self.ssh(host, "true") == "", "ssh_ready")

    def central(self):
        central, nexo = self.addresses["central"], self.config["nexo"]
        self.wait("k3s node ready", lambda: " Ready " in self.ssh(central, "sudo k3s kubectl get nodes"), "k3s_ready")
        pki(self.shell, self.evidence / "pki", central, nexo["validity_days"])
        image = Path(self.args.central_image)
        self.ssh(central, "sudo k3s ctr images import -", input=image.read_bytes())
        build = self.config["build"]
        reference = f"{build['image_repository']}:{build['version']}"
        self.ssh(central, f"sudo k3s ctr images tag --force {self.args.image_name} {reference} && "
                          f"sudo k3s ctr images tag --force {reference} {build['image_repository']}:{build['update_tag']}")
        self.kubectl("create namespace " + nexo["namespace"] + " --dry-run=client -o yaml | sudo k3s kubectl apply -f -")
        keys = {"KYUBI_NEXO_CA_KEY": (self.evidence / "pki/ca.key").read_text(),
                "KYUBI_NEXO_SERVER_KEY": (self.evidence / "pki/server.key").read_text(),
                "KYUBI_NEXO_TOKEN": self.token}
        secret = {"apiVersion": "v1", "kind": "Secret", "metadata": {"name": "nexo-keys"}, "type": "Opaque",
                  "data": {k: base64.b64encode(v.encode()).decode() for k, v in keys.items()}}
        # The keys go in on standard input, never on a command line.
        self.kubectl("apply -f -", input=json.dumps(secret).encode())
        self.places = runpy.run_path(str(ROOT / "tools/package_install.py"))["values_for"]("container", build["central_profile"])
        values = self.evidence / "nexo-values.json"
        values.write_text(json.dumps(self.nexo_values(central)), encoding="utf-8")
        chart = self.evidence / "chart"
        self.shell.run([sys.executable, ROOT / "tools/package_install.py", "chart", "--profile", build["central_profile"],
                        "--version", build["version"], "--out", chart])
        # Helm on the node is the operator's own (Linux, checked by plan): no download there.
        self.ssh.put(central, Path(shutil.which("helm")), "helm")
        self.ssh(central, "sudo install -m 755 helm /usr/local/bin/helm")
        self.ssh.put(central, chart / self.places["name"], "nexo-chart")
        self.ssh.put(central, values, "nexo-values.json")
        self.helm("install", nexo["release"], "nexo-chart", "-f", "nexo-values.json", "--wait",
                  f"--timeout {self.waits['pod_ready']}s")
        self.nexo = Nexo(central, self.config["aws"]["nexo_port"], self.evidence / "pki/ca.pem", self.token,
                         self.waits["request"])
        self.wait("Nexo answering", lambda: self.nexo.heads() == {}, "pod_ready")

    def nexo_values(self, address: str) -> dict:
        """The chart values for Nexo: config/nexo.toml with this run's paths, port and keys."""
        nexo, build = self.config["nexo"], self.config["build"]
        document = tomllib.loads((ROOT / "config/nexo.toml").read_text(encoding="utf-8"))
        ca = (self.evidence / "pki/ca.pem").read_bytes()
        document["authority"].update(certificate=f"{self.places['settings']}/ca.pem", sha256=hashlib.sha256(ca).hexdigest())
        document["engine"]["directory"] = f"{self.places['data']}/central"
        document["door"]["bind"] = f"0.0.0.0:{nexo['container_port']}"
        document["door"]["tls"].update(certificate=f"{self.places['settings']}/server.pem",
                                       client_ca=f"{self.places['settings']}/ca.pem")
        dump = runpy.run_path(str(ROOT / "connectors/sealed-link/simulate.py"))["document"]
        return {"role": "nexo", "image": {"repository": build["image_repository"], "tag": build["version"],
                                          "pullPolicy": "Never"},
                "settings": dump(document), "secretRefs": ["nexo-keys"],
                "settingsFiles": {"ca.pem": ca.decode(), "server.pem": (self.evidence / "pki/server.pem").read_text()},
                "nexo": {"port": nexo["container_port"]},
                "service": {"type": "LoadBalancer", "port": self.config["aws"]["nexo_port"]},
                "persistence": {"size": nexo["volume"], "accessModes": ["ReadWriteOnce"]}}

    def sites_step(self):
        """Each box: the Linux package, a simulated source, enrolled through Nexo, the link."""
        for name, host in self.addresses["sites"].items():
            box = SiteBox(self, name, host)
            box.provision()
        self.wait("both sites in Nexo", lambda: set(self.nexo.heads()) == set(self.sites), "catch_up")

    def cross_site(self):
        minimum = self.waits["minimum_records"]
        self.wait("each site's records in Nexo",
                  lambda: all(v >= minimum for v in self.nexo.heads().values()) and len(self.nexo.heads()) == len(self.sites),
                  "catch_up")
        self.resumed("both sites' copies growing")

    def outage(self):
        site = self.sites[0]
        host, central = self.addresses["sites"][site], self.addresses["central"]
        rule = f"OUTPUT -d {central} -p tcp --dport {self.config['aws']['nexo_port']} -j DROP"
        box = SiteBox(self, site, host)
        own = box.head()
        self.ssh(host, f"sudo iptables -I {rule}")
        try:
            time.sleep(self.config["outage"]["link_down_seconds"])
            during = box.head()
            if during <= own:
                raise StepFailed(f"{site} stopped collecting while it could not reach Nexo")
        finally:
            self.ssh(host, f"sudo iptables -D {rule}")
        self.wait(f"{site} caught up after the link outage",
                  lambda: self.nexo.heads().get(site, 0) >= during, "catch_up")
        self.kubectl(f"delete pod {self.config['nexo']['release']}-0 --wait=true")
        self.kubectl(f"wait --for=condition=Ready pod/{self.config['nexo']['release']}-0 --timeout={self.waits['pod_ready']}s")
        self.resumed("both sites after the Nexo pod was replaced")

    def update(self):
        build = self.config["build"]
        self.helm("upgrade", self.config["nexo"]["release"], "nexo-chart", "--reuse-values",
                  f"--set image.tag={build['update_tag']}", "--wait", f"--timeout {self.waits['pod_ready']}s")
        image = self.kubectl(f"get pod {self.config['nexo']['release']}-0 -o jsonpath='{{.spec.containers[0].image}}'")
        if not image.strip().endswith(build["update_tag"]):
            raise StepFailed(f"Nexo did not move to {build['update_tag']}: {image}")
        self.resumed("both sites after the update")

    def rollback(self):
        build = self.config["build"]
        self.helm("rollback", self.config["nexo"]["release"], "1", "--wait", f"--timeout {self.waits['pod_ready']}s")
        image = self.kubectl(f"get pod {self.config['nexo']['release']}-0 -o jsonpath='{{.spec.containers[0].image}}'")
        if not image.strip().endswith(":" + build["version"]):
            raise StepFailed(f"Nexo did not roll back to {build['version']}: {image}")
        self.resumed("both sites after the rollback")

    def teardown(self) -> list[str]:
        return self.terraform.down()

    def steps(self) -> dict[str, Callable[[], None]]:
        return {"up": self.up, "central": self.central, "sites": self.sites_step, "cross-site": self.cross_site,
                "outage": self.outage, "update": self.update, "rollback": self.rollback}


class SiteBox:
    """One plant box over SSH: its work folder mirrors the local one at the same relative path."""

    def __init__(self, run: Run, name: str, host: str):
        self.run, self.name, self.host = run, name, host
        self.local = run.evidence / "sites" / name
        self.remote = f"/home/{run.addresses.get('ssh_user', 'ubuntu')}/harness"

    def ssh(self, command: str, input: bytes | None = None) -> str:
        return self.run.ssh(self.host, command, input)

    def cli(self, *words) -> str:
        """`kyubi` on the box, local paths in the words turned into the box's."""
        self.run.ssh.put(self.host, self.local, self.remote)
        local = str(self.local)
        argv = [str(w).replace(local, f"{self.remote}/{self.name}") for w in words]
        return self.ssh("kyubi --config " + f"{self.remote}/{self.name}/channels.toml " + " ".join(map(quote, argv)))

    def head(self) -> int:
        items = json.loads(self.cli("sites"))["items"]
        return (items[0]["head"] or {}).get("sequence", 0) if items else 0

    def provision(self):
        run = self.run
        self.local.mkdir(parents=True, exist_ok=True)
        package = Path(run.args.site_package)
        self.ssh(f"mkdir -p {self.remote}")
        run.ssh.put(self.host, package, f"{self.remote}/{package.name}")
        # The package's own service is not used: this box runs the harness's settings.
        self.ssh(f"sudo apt-get install -y {self.remote}/{package.name} && sudo systemctl disable --now kyubi || true")
        smoke = runpy.run_path(str(ROOT / "tools/smoke/run.py"))
        source = tomllib.loads((ROOT / "connectors/template-source/smoke.toml").read_text())["case"][1]
        link = tomllib.loads((ROOT / "connectors/sealed-link/smoke.toml").read_text())["case"][0]
        state = f"{self.remote}/{self.name}/state"
        (self.local / "channels.toml").write_text(smoke["CONFIG"](self.name, Path(state)), encoding="utf-8")
        packages = Path(run.args.packages)
        simulator = f"{self.remote}/template-source"
        run.ssh.put(self.host, packages / "template-source", simulator)
        port = 47000
        self.ssh(f"sudo systemd-run --unit kyubi-simulator {simulator} --simulate 127.0.0.1:{port}")
        variables = {"root": packages.parent.parent, "python": sys.executable, "suffix": "", "work": self.local, "state": state,
                         "config": self.local / "channels.toml", "port": port, "endpoint": f"127.0.0.1:{port}"}
        source = dict(source, artifact=str(packages / "template-source"),
                      manifest_command=[str(packages / "template-source"), "--package-manifest", "{artifact_name}",
                                        "{artifact_hash}", "{artifact_bytes}"])
        smoke["install"](source, variables, self.cli)
        site = self.enrol()
        settings = {"endpoint": f"https://{run.addresses['central']}:{run.config['aws']['nexo_port']}/v1/link",
                        "site": site, "ca": f"{self.remote}/{self.name}/ca.pem",
                        "ca_sha256": hashlib.sha256((run.evidence / "pki/ca.pem").read_bytes()).hexdigest(),
                        "certificate": f"{self.remote}/{self.name}/box.pem",
                        "certificate_sha256": hashlib.sha256((self.local / "box.pem").read_bytes()).hexdigest(),
                        "client_key": "env:KYUBI_LINK_KEY"}
        shutil.copy2(run.evidence / "pki/ca.pem", self.local / "ca.pem")
        link = dict(link, settings=settings, artifact=str(packages / "sealed-link"),
                    manifest_command=[str(packages / "sealed-link"), "--package-manifest", "{artifact_name}",
                                      "{artifact_hash}", "{artifact_bytes}"])
        smoke["install"](link, variables, self.cli)
        # The box's private key reaches the service through a file only it reads, never argv.
        key = (self.local / "box.key").read_text(encoding="ascii")
        self.ssh(f"install -m 600 /dev/stdin {self.remote}/{self.name}/link.env",
                 input=("KYUBI_LINK_KEY=" + json.dumps(key)).encode())
        self.ssh(f"sudo systemd-run --unit kyubi-plant -p EnvironmentFile={self.remote}/{self.name}/link.env "
                 f"kyubi --config {self.remote}/{self.name}/channels.toml run")

    def enrol(self) -> str:
        """Invite, enrol, approve: the same calls a person and a box make (sealed-link docs)."""
        run, nexo = self.run, self.run.nexo
        site = "plant-" + self.name
        run.shell.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                       "-out", self.local / "box.key"])
        run.shell.run(["openssl", "req", "-new", "-key", self.local / "box.key", "-outform", "DER",
                       "-out", self.local / "box.csr", "-subj", "/CN=Unapproved box"])
        invitation = nexo.call({"operation": "invite", "site": site}, "/v1/link/admin", True)
        pending = nexo.call({"operation": "enrol", "code": invitation["code"], "log": self.name + "/raw",
                                 "valid_from": self.head() + 1, "request": list((self.local / "box.csr").read_bytes())})
        if pending.get("outcome") != "pending" or pending.get("site") != site:
            raise StepFailed(f"{self.name} was not enrolled: {pending}")
        nexo.call({"operation": "approve", "request": pending["request"]}, "/v1/link/admin", True)
        approved = nexo.call({"operation": "certificate", "request": pending["request"]})
        (self.local / "box.pem").write_text(ssl.DER_cert_to_PEM_cert(bytes(approved["certificate"])), encoding="ascii")
        return site


def quote(word: str) -> str:
    return "'" + str(word).replace("'", "'\"'\"'") + "'"


def orchestrate(steps: dict[str, Callable[[], None]], teardown: Callable[[], list[str]], keep: bool,
                say: Callable[[str], None] = print) -> bool:
    """Run the steps in order; tear down always unless kept. True when every step passed."""
    passed = False
    try:
        for name in STEPS:
            say(f"== {name}")
            steps[name]()
            say(f"== {name}: ok")
        passed = True
    except Exception as error:  # noqa: BLE001 - every failure is reported and still torn down
        say(f"== {name}: FAILED: {error}")
    finally:
        if keep:
            say("== teardown: skipped (--keep): the machines still run until their lifetime ends")
        else:
            say("== teardown")
            try:
                left = teardown()
            except Exception as error:  # noqa: BLE001
                say(f"== teardown: FAILED: {error}; delete everything tagged with the run id by hand")
                return False
            if left:
                say(f"== teardown: FAILED: still in the state: {', '.join(left)}")
                return False
            say("== teardown: ok, nothing left")
    return passed


def plan(args, config: dict, shell: Shell) -> int:
    """Everything that needs no cloud: tools, inputs, the layout's own tests, the chart."""
    tools = TOOLS + (RUN_TOOLS if args.command == "run" else ())
    problems = [f"{tool} is not on PATH" for tool in tools if shutil.which(tool) is None]
    for flag in ("central_image", "site_package", "packages"):
        value = getattr(args, flag, None)
        if value and not Path(value).exists():
            problems.append(f"--{flag.replace('_', '-')} {value} does not exist")
    if problems:
        for problem in problems:
            print("plan: " + problem, file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory(prefix="kyubi-harness-plan-") as work:
        layout = Path(work) / "aws"
        shutil.copytree(LAYOUT, layout, ignore=shutil.ignore_patterns(".terraform*", "*.tfstate*"))
        shell.run(["terraform", "fmt", "-check", "-recursive"], cwd=layout)
        shell.run(["terraform", "init", "-backend=false", "-input=false"], cwd=layout)
        shell.run(["terraform", "validate"], cwd=layout)
        shell.run(["terraform", "test"], cwd=layout)
        shell.run([sys.executable, ROOT / "tools/package_install.py", "chart", "--profile",
                   config["build"]["central_profile"], "--version", config["build"]["version"], "--out", Path(work) / "chart"])
        chart = next((Path(work) / "chart").iterdir())
        shell.run(["helm", "lint", "--strict", chart])
        shell.run(["helm", "template", "nexo", chart, "--set", "role=nexo", "--set-string", "settings=role = 'central'"])
    print("plan: the layout validates and passes its tests; the chart lints and renders Nexo")
    print("plan: run would do: " + ", ".join(STEPS) + ", teardown")
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("plan", "run"):
        command = sub.add_parser(name)
        command.add_argument("--central-image", help="Nexo's image (OCI archive from the release build)")
        command.add_argument("--site-package", help="the boxes' Linux package (.deb)")
        command.add_argument("--packages", help="folder with the built template-source and sealed-link programs")
        command.add_argument("--image-name", help="the image reference inside --central-image")
        command.add_argument("--region")
        if name == "run":
            command.add_argument("--operator-cidr", required=True, type=operator)
            command.add_argument("--keep", action="store_true", help="leave the machines for a person to look")
            command.add_argument("--evidence", default=str(ROOT / "target/cloud-harness"))
    args = parser.parse_args(argv)
    config = settings()
    shell = Shell(config["waits"]["command"])
    if args.command == "plan":
        return plan(args, config, shell)
    missing = missing_credentials(dict(os.environ), config["aws"]["credentials"])
    if missing:
        print(f"run: no AWS credentials ({' and '.join(missing)}); nothing was started", file=sys.stderr)
        return 2
    for flag in ("central_image", "site_package", "packages", "image_name"):
        if not getattr(args, flag):
            parser.error(f"run needs --{flag.replace('_', '-')}")
    if plan(args, config, shell) != 0:
        return 1
    evidence = Path(args.evidence) / f"run-{time.strftime('%Y%m%d-%H%M%S')}-{secrets.token_hex(2)}"
    evidence.mkdir(parents=True)
    shell.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", evidence.name, "-f", evidence / "ssh-key"])
    print(f"Evidence: {evidence}")
    run = Run(args, config, shell, evidence)
    passed = orchestrate(run.steps(), run.teardown, args.keep)
    print("PASS: Nexo and both sites end to end, torn down" if passed else f"FAILED: evidence kept in {evidence}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
