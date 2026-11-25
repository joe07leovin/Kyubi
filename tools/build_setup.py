"""One Windows/Linux preflight and command environment; no automatic downloads.

Run: python tools/build_setup.py [--require-java] [-- COMMAND ...]
The guide lists normal installations. .build-tools is an optional durable cache.
"""
import argparse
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
    # sccache shares compiled dependencies between worktrees and runs when it is installed;
    # without it nothing changes and nothing is said (build diet).
    sccache = shutil.which("sccache", path=env.get("PATH"))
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
        if command:
            # Low disk: make room for the profile this command builds, keeping the cache
            # (tools/build-budget.toml).
            BUDGET["clean_if_low"](BUDGET["target_dir"](env), profile=BUDGET["profile_of"](command))
            # Windows CreateProcess does not search the supplied child's PATH.
            command[0] = (sys.executable if command[0] in ("python", "python3")
                          else shutil.which(command[0], path=env.get("PATH")) or command[0])
        return subprocess.call(command, cwd=ROOT, env=env) if command else 0
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
