"""Pack a connector's card (connectors/<folder>/card.toml: its picture and tags) into a built
package, as one more reviewed document: the file beside adapter.toml, listed in the manifest's
inventory and named `card` in its data map. The screens read it from the installed package and
check it; a package without one shows the neutral picture.

    python3 tools/package_card.py <package-folder> <card.toml>
"""
import hashlib
import sys
import tomllib
from pathlib import Path

KEY = "card"
FILE = "card.toml"


def add_document(package, key, path, raw):
    """Write `raw` at `path` in `package` and record it in adapter.toml's inventory, named `key`
    in its data map. Refuses a key or path the package already has."""
    package = Path(package)
    manifest_path = package / "adapter.toml"
    text = manifest_path.read_text(encoding="utf-8")
    manifest = tomllib.loads(text)
    if key in manifest.get("data", {}) or (package / path).exists():
        raise RuntimeError(f"{package} already carries {key} or {path}")
    (package / path).parent.mkdir(parents=True, exist_ok=True)
    (package / path).write_bytes(raw)
    entry = (f'\n[[files]]\npath = "{path}"\nsha256 = "{hashlib.sha256(raw).hexdigest()}"\n'
             f"bytes = {len(raw)}\n")
    binding = f'"{key}" = "{path}"'
    if "data" in manifest:
        lines = text.splitlines(keepends=True)
        at = next(i for i, line in enumerate(lines) if line.strip() == "[data]")
        lines.insert(at + 1, binding + "\n")
        text = "".join(lines) + entry
    else:
        text = text + entry + "\n[data]\n" + binding + "\n"
    updated = tomllib.loads(text)
    assert updated["data"][key] == path and any(f["path"] == path for f in updated["files"])
    manifest_path.write_text(text, encoding="utf-8")


def add(package, card):
    """Copy `card` into `package` and record it in adapter.toml. Refuses a package that already
    names a card or holds a card file, so a package is never changed twice."""
    raw = Path(card).read_bytes()
    tomllib.loads(raw.decode("utf-8"))
    add_document(package, KEY, FILE, raw)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    add(sys.argv[1], sys.argv[2])
    print(f"CARD packed into {sys.argv[1]}")
