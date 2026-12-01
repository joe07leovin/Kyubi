"""One Windows/Linux preflight and command environment; no automatic downloads.

Run: python tools/build_setup.py [--require-java] [-- COMMAND ...]
The guide lists normal installations. .build-tools is an optional durable cache.
"""
import argparse
import contextlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import runpy
runpy.run_path(str(Path(__file__).with_name("python_runtime.py")))["ensure"]()
import tomllib

ROOT = Path(__file__).resolve().parents[1]
POLICY = tomllib.loads(Path(__file__).with_name("build-tools.toml").read_text())
BUDGET = runpy.run_path(str(Path(__file__).with_name("build_budget.py")))
STORAGE = Path(__file__).with_name("smoke") / "storage.py"
LINKER_THREADS = {"mold": "--thread-count={}", "lld": "--threads={}"}
LINKER_BINARY = {"mold": "mold", "lld": "ld.lld"}
SLOT_WAIT_SECONDS = 1800
SLOT_POLL_SECONDS = 2


def open_files(wanted=None):
    """Refuse to build with fewer than 8192 file descriptors (the linker and sccache hold many).

    macOS starts at 256 and a systemd or launchd job sets its own; a soft limit below the floor
    is raised toward the hard limit first, and only a hard limit that is too low refuses.
    """
    if os.name == "nt":
        return
    import resource
    floor = BUDGET["MIN_OPEN_FILES"]
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    target = max(floor, wanted or 0)
    if soft < target:
        ceiling = target if hard == resource.RLIM_INFINITY else min(hard, target)
        resource.setrlimit(resource.RLIMIT_NOFILE, (max(soft, ceiling), hard))
        soft = resource.getrlimit(resource.RLIMIT_NOFILE)[0]
    if soft < floor:
        raise RuntimeError(f"Open file limit {soft} is below {floor}: set LimitNOFILE (systemd) or "
                           "SoftResourceLimits (launchd), or raise `ulimit -n`")


def host_triple(env):
    result = subprocess.run(["rustc", "-vV"], env=env, text=True, capture_output=True)
    for line in result.stdout.splitlines():
        if line.startswith("host:"):
            return line.split(":", 1)[1].strip()
    raise RuntimeError("Cannot read the host triple from rustc -vV")


def find_tool(name, env, host):
    """A tool on PATH, else in the host's tool_dirs (tools/build-budget.toml); None when absent."""
    folders = [str(Path(folder).expanduser()) for folder in host.get("tool_dirs", [])]
    return shutil.which(name, path=os.pathsep.join([env.get("PATH") or "", *folders]))


def linker_shim(chosen, env, host):
    """gcc runs -fuse-ld=NAME as ld.NAME, found on PATH or in a -B folder. A linker that is only
    in tool_dirs (e.g. mold, which has no ld.mold) gets a folder with that name linked to it."""
    wanted = "ld." + chosen
    if shutil.which(wanted, path=env.get("PATH")):
        return None
    binary = find_tool(LINKER_BINARY[chosen], env, host)
    folder = Path(host["linker_shim_dir"]).expanduser() / chosen
    folder.mkdir(parents=True, exist_ok=True)
    link = folder / wanted
    if link.exists() and not link.is_symlink():
        raise RuntimeError(f"Missing build tool: {link} is a file, not the link to {chosen}: "
                           "remove it or set another linker_shim_dir in tools/build-budget.toml")
    if link.is_symlink() and os.readlink(link) != binary:
        link.unlink()
    if not link.is_symlink():
        link.symlink_to(binary)
    return folder


def host_environment(env, host):
    """The build host's settings (tools/build-budget.toml [hosts.*]), only in the environment."""
    if not host:
        return
    linux = sys.platform.startswith("linux")
    if "jobs" in host:
        env["CARGO_BUILD_JOBS"] = str(host["jobs"])
    if linux and host.get("linker"):
        order = [host["linker"]] + [name for name in BUDGET["LINKERS"] if name != host["linker"]]
        chosen = next((name for name in order if find_tool(LINKER_BINARY[name], env, host)), None)
        if not chosen:
            raise RuntimeError(f"Missing build tool: the linker {host['linker']} (or lld) for host {host.get('name', '?')}: "
                               "install it, or list its folder in tool_dirs of tools/build-budget.toml")
        flags = [f"-Clink-arg=-fuse-ld={chosen}"]
        shim = linker_shim(chosen, env, host)
        if shim:
            flags.insert(0, f"-Clink-arg=-B{shim}")
        if "link_threads" in host:
            flags.append("-Clink-arg=-Wl," + LINKER_THREADS[chosen].format(host["link_threads"]))
        variable = "CARGO_TARGET_" + host_triple(env).upper().replace("-", "_") + "_RUSTFLAGS"
        env[variable] = " ".join(filter(None, [env.get(variable), *flags]))
        print(f"OK linker {chosen} ({variable})", flush=True)
    if linux and host.get("split_debuginfo"):
        env["CARGO_PROFILE_DEV_SPLIT_DEBUGINFO"] = host["split_debuginfo"]
    if host.get("sccache_dir"):
        env["SCCACHE_DIR"] = str(Path(host["sccache_dir"]).expanduser())
    if host.get("sccache_gb"):
        env["SCCACHE_CACHE_SIZE"] = f"{host['sccache_gb']}G"


@contextlib.contextmanager
def build_slot(host, env, wait_seconds=None, poll_seconds=None):
    """Lease one of the host's warm build folders for one build; a further build waits.

    The lease is the OS lock of tools/smoke/storage.py, released when the build ends or dies.
    A build that names its own CARGO_TARGET_DIR, or a host without slots, is left alone.
    """
    import time
    if not host.get("slots_dir") or env.get("CARGO_TARGET_DIR"):
        yield
        return
    base = Path(host["slots_dir"]).expanduser()
    base.mkdir(parents=True, exist_ok=True)
    lease = runpy.run_path(str(STORAGE))["lease"]
    deadline = time.monotonic() + (SLOT_WAIT_SECONDS if wait_seconds is None else wait_seconds)
    with contextlib.ExitStack() as stack:
        while True:
            for number in range(1, host.get("concurrent_builds", 1) + 1):
                try:
                    stack.enter_context(lease(base / f"slot-{number}.lock"))
                except OSError:
                    continue
                env["CARGO_TARGET_DIR"] = str(base / f"slot-{number}")
                print(f"OK build slot {number}: {env['CARGO_TARGET_DIR']}", flush=True)
                yield
                return
            if time.monotonic() > deadline:
                raise RuntimeError("Every build slot of this host stayed busy; none was free in time")
            time.sleep(SLOT_POLL_SECONDS if poll_seconds is None else poll_seconds)


def temporary_tool(path):
    resolved = Path(path).resolve()
    temporary = os.environ.get("TEMP") or os.environ.get("TMPDIR")
    return (temporary and resolved.is_relative_to(Path(temporary).resolve())) or any(
        parent == "target" and child.startswith("task-")
        for parent, child in zip(resolved.parts, resolved.parts[1:])
    )


def environment(require_java=False, docker=False):
    env = dict(os.environ)
    cache = ROOT / ".build-tools"
    if os.name == "nt":
        compiler = next((item for item in POLICY["windows"]["compilers"]
                         if Path(os.path.expandvars(item["path"])).is_file()), None)
        if not compiler:
            raise RuntimeError("Missing build tool: MSVC C++ Build Tools and Windows SDK")
        batch = str(Path(os.path.expandvars(compiler["path"])))
        # This path comes only from the checked-in build policy, never adapter input.
        result = subprocess.run(f'call "{batch}" -arch=x64 -host_arch=x64 >nul && set',
                                shell=True, text=True, capture_output=True, check=True)
        # Windows names are case-insensitive. A plain dict containing both Path
        # and PATH can give children the stale entry despite our own checks.
        env.update((key.upper(), value) for line in result.stdout.splitlines()
                   if "=" in line and not line.startswith("=")
                   for key, value in [line.split("=", 1)])
        env["CMAKE_GENERATOR"] = compiler["generator"]
        paths = [str(cache / path) for path in POLICY["windows"]["paths"] if (cache / path).is_dir()]
        env["PATH"] = os.pathsep.join(paths + [env.get("PATH", "")])
        cmake = cache / "cmake/data/bin/cmake.exe"
        if cmake.is_file():
            env["CMAKE"] = str(cmake)
    else:
        paths = [str(cache / path) for path in POLICY["unix"].get("paths", []) if (cache / path).is_dir()]
        env["PATH"] = os.pathsep.join(paths + [env.get("PATH", "")])
        compiler = next((name for name in POLICY["unix"]["compilers"] if shutil.which(name)), None)
        if not compiler:
            raise RuntimeError("Missing build tool: C compiler (cc, clang or gcc)")
    modules = cache / "python-modules"
    if modules.is_dir():
        env["PYTHONPATH"] = str(modules) + os.pathsep + env.get("PYTHONPATH", "")
    if require_java:
        maven_user = cache / "maven-user"
        maven_user.mkdir(parents=True, exist_ok=True)
        env["MAVEN_USER_HOME"] = str(maven_user)
    env.update(POLICY["environment"])
    host = BUDGET["host_settings"](env)
    open_files(host.get("open_files"))
    host_environment(env, host)
    # sccache shares compiled dependencies between worktrees and runs when it is installed;
    # without it nothing changes and nothing is said (build diet).
    sccache = find_tool("sccache", env, host)
    if host.get("sccache_dir") and not sccache and not env.get("RUSTC_WRAPPER"):
        raise RuntimeError(f"Missing build tool: sccache for host {host.get('name', '?')}: install it, or list its "
                           "folder in tool_dirs of tools/build-budget.toml")
    if sccache and not env.get("RUSTC_WRAPPER"):
        env["RUSTC_WRAPPER"] = sccache
    if docker:
        env.update(POLICY["docker_environment"])
    env["KYUBI_TEST_PLUGIN_PYTHON"] = sys.executable
    # Optional already-built OpenSSL SDK. Without it openssl-sys uses its normal
    # vendored build with the checked Perl/compiler tools; no task cache paths.
    openssl = cache / "openssl"
    if openssl.is_dir():
        env.update(OPENSSL_DIR=str(openssl), OPENSSL_ROOT_DIR=str(openssl), OPENSSL_NO_VENDOR="1", OPENSSL_STATIC="1")
    for variable in ("CMAKE", "OPENSSL_DIR", "OPENSSL_ROOT_DIR"):
        if env.get(variable) and temporary_tool(env[variable]):
            raise RuntimeError(f"Build tool {variable} points into temporary/task storage; install it persistently")
    tools = dict(POLICY["tools"])
    if os.name != "nt":
        tools.update(POLICY["unix"].get("tools", {}))
    if require_java:
        java = shutil.which("javac", path=env.get("PATH"))
        if java:
            env["JAVA_HOME"] = str(Path(java).parent.parent)
        tools["java"] = ["-version"]
        tools["javac"] = ["-version"]
        tools["mvn"] = ["--version"]
    for name, args in tools.items():
        executable = shutil.which(name, path=env.get("PATH"))
        if not executable:
            raise RuntimeError("Missing build tool: " + name)
        if temporary_tool(executable):
            raise RuntimeError(f"Build tool {name} is temporary: install a persistent copy")
        result = subprocess.run([executable, *args], env=env, cwd=ROOT,
                                text=True, capture_output=True)
        if result.returncode:
            raise RuntimeError(f"Build tool {name} failed: install a working copy")
        if name == "node":
            major = result.stdout.strip().lstrip("v").split(".")[0]
            if major != str(POLICY["node"]["major"]):
                raise RuntimeError(f"Missing pinned Node.js {POLICY['node']['major']}: found {result.stdout.strip()}")
        if name == "rustc":
            pinned = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
            if pinned not in result.stdout.split():
                raise RuntimeError("Missing pinned Rust toolchain: " + pinned)
        print(f"OK {name}: {executable}", flush=True)
    print("OK C compiler", flush=True)
    return env


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-java", action="store_true")
    parser.add_argument("--docker", action="store_true", help="Enable the explicitly requested real-broker smoke tests")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    try:
        env = environment(args.require_java, args.docker)
        command = args.command[1:] if args.command[:1] == ["--"] else args.command
        with build_slot(BUDGET["host_settings"](env), env):
            return run_command(command, env)
    except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as error:
        print(str(error), file=sys.stderr)
        return 1


def run_command(command, env):
    if not command:
        return 0
    # Low disk: make room for the profile this command builds, keeping the cache
    # (tools/build-budget.toml).
    BUDGET["clean_if_low"](BUDGET["target_dir"](env), profile=BUDGET["profile_of"](command))
    # Windows CreateProcess does not search the supplied child's PATH.
    command[0] = (sys.executable if command[0] in ("python", "python3")
                  else shutil.which(command[0], path=env.get("PATH")) or command[0])
    return subprocess.call(command, cwd=ROOT, env=env)


if __name__ == "__main__":
    raise SystemExit(main())
