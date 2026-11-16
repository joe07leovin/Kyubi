"""Verify the pinned upstream binary, then use its published HTTP API. No proxy code."""
import hashlib
import json
import os
import platform
from pathlib import Path
import urllib.request


def selection(policy):
    system = {"nt": "windows", "posix": platform.system().lower()}[os.name]
    machine = {"x86_64": "amd64", "amd64": "amd64", "aarch64": "arm64", "arm64": "arm64"}.get(platform.machine().lower())
    selected = policy.get(system + "-" + str(machine))
    if not selected:
        raise RuntimeError("No pinned fault-tool binary for this OS/architecture")
    return selected


def binary(root, policy):
    selected = selection(policy)
    path = root / selected["path"]
    if not path.is_file():
        raise RuntimeError(f"Missing Toxiproxy {policy['version']}; download {selected['url']} to {path}; expected SHA-256 {selected['sha256']}")
    with path.open("rb") as contents:
        digest = hashlib.file_digest(contents, "sha256").hexdigest()
    if digest != selected["sha256"]:
        raise RuntimeError("Toxiproxy checksum mismatch; refusing execution")
    return path


class Proxy:
    def __init__(self, smoke, root, policy, directory, owned):
        self.timeout = smoke["POLICY"]["command_seconds"]
        port = smoke["available_port"]()
        self.url = f"http://127.0.0.1:{port}"
        executable = binary(root, policy)
        child = smoke["Owned"]([str(executable), "-host", "127.0.0.1", "-port", str(port)], directory / "toxiproxy.log")
        owned.append(child)
        smoke["wait"](lambda: self.request("/version"), [child])
        self.smoke = smoke

    def request(self, path, body=None, method=None):
        data = json.dumps(body).encode() if body is not None else None
        request = urllib.request.Request(self.url + path, data=data, method=method,
                                         headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=self.timeout) as response:
            text = response.read()
            return json.loads(text) if text else True

    def create(self, upstream):
        port = self.smoke["available_port"]()
        endpoint = f"127.0.0.1:{port}"
        self.request("/proxies", dict(name="destination", listen=endpoint, upstream=upstream, enabled=True))
        return endpoint

    def available(self, enabled):
        self.request("/proxies/destination", dict(enabled=enabled))

    def toxic(self, definition):
        self.request("/proxies/destination/toxics", definition)


if __name__ == "__main__":
    import tomllib
    root = Path(__file__).resolve().parents[2]
    policy = tomllib.loads(Path(__file__).with_name("settings.toml").read_text(encoding="utf-8"))
    selected = selection(policy["toxiproxy"])
    print(json.dumps(dict(selected, path=str(root / selected["path"]))))
