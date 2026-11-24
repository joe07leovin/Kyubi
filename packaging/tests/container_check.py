"""Build Kyubi's container image and prove it, its Podman Quadlet unit and its Helm chart.

    python3 packaging/tests/container_check.py --archive kyubi-linux-x64.tar.gz --profile edge

  image        tools/package_install.py image, then podman build; size and layers reported
  non-root     the image runs as its own account, never as root
  source       one smoke source set up inside the container (configure_source.py)
  run          read-only root, data and settings on volumes; readings are sealed
  stop         `podman stop` while readings arrive: the log verifies, nothing confirmed missing
  kill         ended hard (SIGKILL) and started again: the log verifies, nothing missing
  quadlet      Podman's own generator turns the unit into a service with the hardening asked for
  helm         `helm lint --strict`, `helm template` for the edge and nexo roles; values the schema forbids are refused

The data and settings volumes are folders on a disk the log accepts (`--disk`, ext4 or xfs): a
container's own overlay is refused by the log, as it should be.
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import PLACES, ROOT, nothing_missing, report, run, sealed_values, sealing, step, until  # noqa: E402

CONTAINER = PLACES["container"]
PACKAGE = PLACES["package"]
UID = CONTAINER["uid"]
ENTRY = f"{CONTAINER['program']}/entrypoint.sh"
# Helm itself, run from its official image pinned by digest; nothing is installed on the machine.
HELM = "docker.io/alpine/helm@sha256:1e607ea8160ba964267d864592a742489105976044e3e49e9615e11f05d44ba2"  # 3.16.4


class Container:
    """Kyubi commands against the container's volumes, as `kubectl exec` or `podman exec` would."""

    def __init__(self, image, volumes, name="kyubi-check"):
        self.image, self.volumes, self.name = image, volumes, name

    def running(self):
        return run(["podman", "container", "inspect", "-f", "{{.State.Running}}", self.name],
                   check=False).stdout.strip() == "true"

    def kyubi(self, *words, check=True):
        if self.running():
            return run(["podman", "exec", self.name, ENTRY, *words], check=check)
        # Stopped: a one-off container on the same volumes reads the log.
        return run(["podman", "run", "--rm", "--network", "host", "--read-only", *self.volumes,
                    self.image, *words], check=check)


@step("image")
def image(args, work):
    context = work / "context"
    run([sys.executable, str(ROOT / "tools/package_install.py"), "image", "--archive", args.archive,
         "--profile", args.profile, "--context", str(context), "--image", args.tag])
    run(["podman", "build", "-q", "-t", args.tag, str(context)], timeout=1200)
    size = int(run(["podman", "image", "inspect", "-f", "{{.Size}}", args.tag]).stdout.strip())
    print(f"    {args.tag}: {size / 1_000_000:.1f} MB")
    return context


@step("non-root")
def non_root(args):
    user = run(["podman", "run", "--rm", "--entrypoint", "id", args.tag, "-u"]).stdout.strip()
    assert user == str(UID), user


@step("source")
def source(container, work):
    (work / "source").mkdir()
    run(["podman", "run", "-d", "--name", "kyubi-check-setup", "--network", "host", "--read-only",
                 *container.volumes, "-v", f"{work / 'source'}:{work / 'source'}",
                 "--entrypoint", "sleep", container.image, "infinity"])
    producer = subprocess.Popen([sys.executable, str(ROOT / "connectors/native-http-in/simulate.py"), "0"],
                                stdout=subprocess.PIPE, text=True)
    endpoint = producer.stdout.readline().split()[1]
    try:
        run([sys.executable, str(ROOT / "packaging/tests/configure_source.py"), "--case", "native-http-in",
             "--endpoint", endpoint, "--kyubi", f"podman exec kyubi-check-setup {ENTRY}",
             "--owner", str(UID), "--work", str(work / "source"), "--state", CONTAINER["data"]])
    finally:
        run(["podman", "rm", "-f", "kyubi-check-setup"], check=False)
    return producer


def start(container):
    run(["podman", "run", "-d", "--name", container.name, "--network", "host", "--read-only",
         "--stop-timeout", str(PACKAGE["stop_seconds"]), *container.volumes, container.image])


@step("run: read-only root, readings sealed")
def first_run(container):
    start(container)
    until(container.running, "the container to run", 30)
    sealing(container, 20)


@step("stop while readings arrive")
def stop(container):
    run(["podman", "stop", "-t", str(PACKAGE["stop_seconds"]), container.name], timeout=PACKAGE["stop_seconds"] + 30)
    code = run(["podman", "container", "inspect", "-f", "{{.State.ExitCode}}", container.name]).stdout.strip()
    logs = run(["podman", "logs", container.name]).stdout + run(["podman", "logs", container.name]).stderr
    assert code == "0", f"exit {code}: {logs[-1500:]}"
    assert "Stopped:" in logs, logs[-1500:]
    print(f"    exit 0, sealed 1..{nothing_missing(container)}, no gap, log verifies")


@step("kill hard, started again")
def kill(container):
    before = len(sealed_values(container))
    run(["podman", "start", container.name])
    sealing(container, before + 10)
    run(["podman", "kill", "-s", "KILL", container.name])
    until(lambda: not container.running(), "the container to end", 30)
    run(["podman", "start", container.name])
    sealing(container, len(sealed_values(container)) + 10)
    run(["podman", "stop", "-t", str(PACKAGE["stop_seconds"]), container.name])
    print(f"    sealed 1..{nothing_missing(container)}, no gap, log verifies")


@step("quadlet")
def quadlet(context, work):
    units = work / "quadlet"
    units.mkdir()
    shutil.copy(context / "kyubi.container", units)
    generator = "/usr/libexec/podman/quadlet"
    generated = run([generator, "-dryrun"], env=dict(os.environ, QUADLET_UNIT_DIRS=str(units))).stdout
    for expected in ("--read-only", "--security-opt=no-new-privileges", "--cap-drop=all", f"--stop-timeout={PACKAGE['stop_seconds']}",
                     f"-v {PACKAGE['name']}-data:{CONTAINER['data']}", "Restart=on-failure"):
        assert expected in generated, f"{expected} not in:\n{generated}"


@step("helm")
def helm(args, work):
    charts = work / "charts"
    run([sys.executable, str(ROOT / "tools/package_install.py"), "chart", "--profile", args.profile,
         "--version", args.version, "--out", str(charts)])
    name = PACKAGE["name"]
    chart = str(charts / name) if args.helm_program else f"/charts/{name}"

    def helm_run(*words, check=True):
        if args.helm_program:
            return run([args.helm_program, *words], check=check)
        return run([args.container_runtime, *args.container_arg, "run", "--rm", "-v", f"{charts}:/charts:ro", HELM, *words], check=check)
    helm_run("lint", "--strict", chart)
    rendered = helm_run("template", "site", chart).stdout
    for expected in ("kind: StatefulSet", "readOnlyRootFilesystem: true", "runAsNonRoot: true",
                     f"mountPath: {CONTAINER['data']}", "terminationGracePeriodSeconds"):
        assert expected in rendered, expected
    # The edge role has no Service: a site only calls out.
    assert "kind: Service\n" not in rendered
    nexo = ["--set", "role=nexo", "--set-string", "settings=role = 'central'",
            "--set-string", "settingsFiles.ca\\.pem=PUBLIC"]
    central = helm_run("template", "central", chart, *nexo).stdout
    for expected in ("kind: Service", "type: LoadBalancer", "port: 443", "targetPort: link",
                     "containerPort: 8443", '"nexo"', "ca.pem: |"):
        assert expected in central, expected
    for output in (rendered, central):
        assert "tcpSocket:" not in output
        assert "- status" not in output
        for mode in ("startup", "liveness", "readiness"):
            assert f'{mode}Probe:' in output
            assert f'"service", "probe", "{mode}"' in output
        assert "KYUBI_PROBE_SETTINGS_BYTES" in output
        assert "runtime-probes.toml: |" in output
        assert 'bind = "127.0.0.1:9473"' in output
        assert 'recovery_ms = 600000' in output
    for hostile in (["--set", "replicas=2"], ["--set", "image.digest=latest; rm -rf /"],
                    ["--set", "places.data=relative/path"], ["--set", "unknown=1"],
                    ["--set", "role=other"], ["--set", "role=nexo"],
                    ["--set", "role=nexo", "--set-string", "settings=x", "--set", "nexo.port=443"],
                    ["--set-string", "settingsFiles.../key=x"],
                    ["--set", "probes.connections=0"], ["--set", "probes.port=65536"],
                    ["--set", "probes.startupFailureThreshold=0"],
                    ["--set-string", "settingsFiles.runtime-probes\\.toml=x"]):
        refused = helm_run("template", "site", chart, *hostile, check=False)
        assert refused.returncode != 0, f"helm accepted {hostile}"
    print("    chart lints, renders both roles, and refuses 12 forbidden values")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--archive")
    parser.add_argument("--helm-only", action="store_true", help="Run the existing chart assertions without installing or starting Kyubi")
    parser.add_argument("--helm-program", help="Explicit native Helm executable instead of the pinned container renderer")
    parser.add_argument("--container-runtime", default="podman", help="OCI command used only by the pinned Helm renderer")
    parser.add_argument("--container-arg", action="append", default=[], help="One explicit argument before the renderer's run command")
    parser.add_argument("--profile", default="edge")
    parser.add_argument("--version", default="0.1.0")
    parser.add_argument("--tag", default="localhost/kyubi-edge:check")
    parser.add_argument("--disk", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "target")),
                        help="a folder on a disk the log accepts (ext4, xfs, ...) for the volumes")
    args = parser.parse_args()
    if not args.helm_only and not args.archive:
        parser.error("--archive is required for the complete container check")
    if args.helm_only:
        # One managed temporary directory; no application image, source, service or volume.
        with tempfile.TemporaryDirectory(prefix="kyubi-helm-check-") as temporary:
            helm(args, Path(temporary))
        report()
        print("HELM CHECK PASSED")
        return
    work = Path(tempfile.mkdtemp(prefix="kyubi-container-check-", dir=args.disk))
    producer = None
    container = None
    try:
        volumes = []
        for folder, target in (("data", CONTAINER["data"]), ("settings", CONTAINER["settings"])):
            path = work / folder
            path.mkdir()
            os.chown(path, UID, UID)
            path.chmod(0o750)
            volumes += ["-v", f"{path}:{target}"]
        context = image(args, work)
        non_root(args)
        container = Container(args.tag, volumes)
        run(["podman", "rm", "-f", container.name], check=False)
        producer = source(container, work)
        first_run(container)
        stop(container)
        kill(container)
        quadlet(context, work)
        helm(args, work)
    finally:
        if producer:
            producer.kill()
        if container and os.environ.get("KYUBI_CHECK_KEEP") != "1":
            run(["podman", "rm", "-f", container.name], check=False)
            shutil.rmtree(work, ignore_errors=True)
    report()
    print("CONTAINER CHECK PASSED")


if __name__ == "__main__":
    main()
