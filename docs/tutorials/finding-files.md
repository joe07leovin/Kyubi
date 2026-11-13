# Find the files and ask for the missing labels

A named place is like a box of drawings handed to an engineer: Kyubi inventories
only that box, keeps the originals by hash, and asks what is missing. Nothing it
finds or receives as an answer approves a mapping.

## Try it

From the checkout root, with the pinned Rust toolchain and Python available:

```sh
cargo build --locked -p kyubi-bin -p template-names -p kyubi-cx-names -p kyubi-plcopen-names -p kyubi-l5x-names
```

Run this Python in that same directory (`python` on Windows, `python3` on Linux).
It creates disposable state outside the checkout and installs four locally built,
explicitly trusted readers. No controller, broker or credentials are required.

```python
from pathlib import Path
import hashlib, json, os, runpy, shutil, subprocess, tempfile
repo = Path.cwd()
demo = Path(tempfile.mkdtemp(prefix="finding-files-"))
config = demo / "channels.toml"
config.write_text(runpy.run_path("tools/configuration.py")["document"](
    "finding-demo", demo / "state"), encoding="utf-8")
suffix = ".exe" if os.name == "nt" else ""
cli = repo / "target/debug" / ("kyubi" + suffix)
def run(*args):
    result = subprocess.run([str(cli), "--config", str(config), *map(str, args)],
                            text=True, capture_output=True, check=True)
    print(result.stdout)
    return result.stdout
for name in ("template-names", "kyubi-cx-names", "kyubi-plcopen-names", "kyubi-l5x-names"):
    package = demo / name
    package.mkdir()
    binary = package / (name + suffix)
    shutil.copy2(repo / "target/debug" / binary.name, binary)
    data = binary.read_bytes()
    manifest = subprocess.check_output([str(binary), "--package-manifest",
        binary.name, hashlib.sha256(data).hexdigest(), str(len(data))], text=True)
    (package / "adapter.toml").write_text(manifest, encoding="utf-8")
    review = json.loads(run("adapters", "review", package, "--json"))
    run("adapters", "install", package, "--confirm", review["review"], "--trust-code")
folder = demo / "exports"
folder.mkdir()
for index, (name, example) in enumerate((("kyubi-l5x-names", "sample.xml"),
        ("kyubi-plcopen-names", "sample.xml"), ("kyubi-cx-names", "sample.tsv"))):
    shutil.copy2(repo / "connectors" / name / example, folder / f"renamed-{index}.export")
(folder / "unknown-a.bin").write_bytes(b"\x00\xff\x01")
(folder / "unknown-b.bin").write_bytes(b"unhandled format")
run("names", "add-place", "backup", folder)
run("names", "found")
run("names", "found")
missing = run("names", "missing")
line = next(row.split(" | ")[0] for row in missing.splitlines()
            if "A machine of no known kind" in row)
run("names", "answer", line, "--by", "Joe", "--text", "Maintenance holds the equipment document")
run("names", "answers")
print("Disposable evidence and proposals:", demo)
```

Expect five new file revisions, then zero. Recognition survives the renamed
extensions. The template and another reader can both claim a file; both are
shown. The source says `Fixture` for one device; the other exports say `device
not known`, without guessing from their filenames. Two unknown `.bin` revisions
produce `Most wanted reader: 2 files of type bin`. Missing lines explain what
would fill them and who usually holds it. The answer says `proposal only` and
shows Joe and the time. It does not change a mapping or start collection.

Change `Feed flow` inside `renamed-0.export` and repeat `names found`: one new
revision, with the previous evidence retained. An identical file under another
name or place is not counted twice. Installing another reader causes existing
content to be checked against the new declarations on the next scan.

`names add-place ID FOLDER --policy FILE` accepts a TOML policy with `files`,
`depth`, `bytes`, and `elapsed_ms`; the defaults are in
`crates/kyubi-names/finding-policy.toml`. `names missing --words FILE` and
`names answer ... --words FILE` use the same replacement wording pack (example:
`crates/kyubi-names/missing-words.toml`). Answers may use `--file PATH` or
`--does-not-exist` instead of `--text`. A file answer binds retained evidence by
hash; a folder answer is a proposal to scan that place explicitly. When confirmed
similar devices exist, `names answers` asks about one point at a time, with its
own answer ID and peer provenance. Those answers also remain proposals.

## When something goes wrong

A budget stop names the exhausted budget; links are skipped, never followed.
Unreadable places fail visibly. A reader extraction failure preserves the file
and its claim with the cause; an unknown file stays unknown. A stale missing ID
asks for a fresh list. A missing wording key fails rather than substituting words.
Source files are never opened for writing, and retained evidence is never pruned.
The existing `run` polling tick revisits registered places; on overlay storage,
`run` refuses its WAL before that tick. Use supported local disk to exercise live
polling; the inventory/answer commands above do not open the WAL.
