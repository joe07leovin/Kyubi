"""Build Kyubi's install forms from a release archive (docs/designs/install-devops.md, 1 and 2).

Every form is made from the same archive tools/package-release.ps1 makes (the `kyubi` program
and its `adapters/` beside it) and from packaging/places.toml, which says where an installed
Kyubi lives. Nothing here names a folder, account or limit of its own.

    python3 tools/package_install.py linux   --archive kyubi-linux-x64.tar.gz --profile edge --version 0.1.0 --out dist
    python3 tools/package_install.py image   --archive kyubi-linux-x64.tar.gz --profile edge --context build/image
    python3 tools/package_install.py chart   --profile edge --version 0.1.0 --out dist
    python3 tools/package_install.py target  --arch x64     # the Rust target for the glibc baseline
    python3 tools/package_install.py windows --folder extracted-zip --profile edge --version 0.1.0 --out dist

`linux` makes a .deb and an .rpm (dpkg-deb, rpmbuild), `image` prepares the container build
context and its Podman Quadlet unit (packaging/container), `chart` the Helm chart
(packaging/helm), `windows` makes Kyubi-Setup.exe (makensis). Each output gets a
SHA-256 file beside it.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGING = ROOT / "packaging"
# The names the release uses for an architecture, and what each package format calls it.
ARCHITECTURES = {"x64": ("amd64", "x86_64"), "arm64": ("arm64", "aarch64")}
# Text that may become part of a package name, version or file name.
SAFE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9.+~-]{0,63}$")


def places() -> dict:
    return tomllib.loads((PACKAGING / "places.toml").read_text(encoding="utf-8"))


def profiles() -> dict:
    return tomllib.loads((ROOT / "crates/kyubi-bin/profiles.toml").read_text(encoding="utf-8"))["profiles"]


def checked(value: str, what: str) -> str:
    """A version, profile or architecture: plain text only, never a path or a command."""
    if not SAFE.match(value):
        raise SystemExit(f"package_install: refused {what} {value!r}: letters, digits and . + ~ - only")
    return value


def render(text: str, values: dict) -> str:
    """Fill `{name}` for the names given; every other brace stays as it is."""
    for name, value in values.items():
        text = text.replace("{" + name + "}", str(value))
    return text


def role_choices(profile: str) -> list[dict]:
    """The roles a box installed from this build can take: every install profile whose roles
    the build carries, in the profiles file's order."""
    known = profiles()
    if profile not in known:
        raise SystemExit(f"package_install: {profile!r} is not an install profile ({', '.join(known)})")
    carried = set(known[profile]["roles"])
    choices = []
    for key, entry in known.items():
        if set(entry["roles"]) <= carried:
            checked(key, "profile")
            for field in ("title", "about"):
                if any(c in entry.get(field, "") for c in "|\n\r'\"$`\\{}<>&"):
                    raise SystemExit(f"package_install: profile {key}: {field} holds a character installers cannot show")
            choices.append({"key": key, "title": entry["title"], "about": entry.get("about", ""),
                            "roles": list(entry["roles"])})
    return choices


def values_for(form: str, profile: str) -> dict:
    data = places()
    values = dict(data["package"])
    values.update(data[form])
    values["profile"] = profile
    values["profile_title"] = profiles()[profile]["title"]
    choices = role_choices(profile)
    keys = [c["key"] for c in choices]
    values["role_keys"] = " ".join(keys)
    values["role_choices"] = "\n".join(f"{c['key']}|{c['title']}|{c['about']}" for c in choices)
    # The defaults, when this build offers them; else its first role.
    for name in ("role_default", "role_unattended"):
        if values.get(name) not in keys:
            values[name] = keys[0]
    values["role_roles"] = "\n".join(f'        {c["key"]}) echo "{" ".join(c["roles"])}" ;;' for c in choices)
    values["adapter_choices"] = shell_adapters(adapter_choices(None, [c["key"] for c in choices]))
    values["choose_role"] = render((PACKAGING / "common/choose-role.sh").read_text(encoding="utf-8"), values)
    return values


def extract(archive: Path, into: Path) -> None:
    """Unpack the release archive; a member that would land outside `into` is refused."""
    into.mkdir(parents=True, exist_ok=True)
    with tarfile.open(archive) as tar:
        tar.extractall(into, filter="data")
    if not (into / "kyubi").is_file():
        raise SystemExit(f"package_install: {archive} has no `kyubi` program at its top")


def needed_glibc(program: Path) -> str | None:
    """The newest C library version the program asks for, read from its own symbols, so a
    package refuses an older system instead of installing a service that cannot start."""
    try:
        symbols = subprocess.run(["objdump", "-T", str(program)], check=True,
                                 capture_output=True, text=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return None
    versions = {tuple(int(part) for part in found.split("."))
                for found in re.findall(r"GLIBC_([0-9]+(?:\.[0-9]+)+)", symbols)}
    return ".".join(map(str, max(versions))) if versions else None


def version_key(text: str) -> tuple:
    return tuple(int(part) for part in text.split("."))


def zig_target(arch: str) -> str:
    """The Rust target that links against the baseline C library, for cargo-zigbuild."""
    machine = {"x64": "x86_64", "arm64": "aarch64"}[arch]
    return f"{machine}-unknown-linux-gnu.{places()['linux']['glibc']}"


def target(args) -> None:
    print(zig_target(args.arch))


def digest(path: Path) -> None:
    sha = hashlib.sha256(path.read_bytes()).hexdigest()
    path.with_name(path.name + ".sha256").write_text(f"{sha}  {path.name}\n", encoding="ascii")


def brand(into: Path) -> Path:
    """Kyubi's mark, made from the logo now (tools/brand_images.py): icons and installer images."""
    subprocess.run([sys.executable, str(ROOT / "tools/brand_images.py"), str(into)], check=True,
                   stdout=subprocess.DEVNULL)
    for name in ("kyubi.ico", "kyubi.icns", "side.bmp", "header.bmp", "hicolor/scalable/apps/kyubi.svg"):
        if not (into / name).is_file():
            raise SystemExit(f"package_install: the mark was not made: {into / name} is missing")
    return into


def stage_linux(archive: Path, root: Path, values: dict) -> None:
    """The installed file tree, as it will be on the machine."""
    program = root / values["program"].lstrip("/")
    extract(archive, program)
    (program / "kyubi").chmod(0o755)
    (program / "kyubi.toml.template").write_text(
        render((PACKAGING / "linux/kyubi.toml").read_text(encoding="utf-8"), values), encoding="utf-8")
    command = root / values["command"].lstrip("/")
    command.parent.mkdir(parents=True, exist_ok=True)
    command.symlink_to(Path(values["program"]) / "kyubi")
    unit = root / values["unit"].lstrip("/") / f"{values['name']}.service"
    unit.parent.mkdir(parents=True, exist_ok=True)
    unit.write_text(render((PACKAGING / "linux/kyubi.service").read_text(encoding="utf-8"), values),
                    encoding="utf-8")
    socket = unit.with_name(f"{values['name']}-local.socket")
    socket.write_text(render((PACKAGING / "linux/kyubi-local.socket").read_text(encoding="utf-8"), values),
                      encoding="utf-8")
    docs = root / values["docs"].lstrip("/")
    docs.mkdir(parents=True, exist_ok=True)
    install = program / "install.md"
    shutil.copy2(install if install.exists() else ROOT / "docs/install.md", docs / "install.md")
    # Kyubi's mark in the icon theme, and a menu entry that opens Kyubi's page in the browser.
    marks = brand(Path(tempfile.mkdtemp(prefix="kyubi-brand-")))
    try:
        shutil.copytree(marks / "hicolor", root / "usr/share/icons/hicolor", dirs_exist_ok=True)
    finally:
        shutil.rmtree(marks)
    entry = root / "usr/share/applications" / f"{values['name']}.desktop"
    entry.parent.mkdir(parents=True, exist_ok=True)
    entry.write_text(
        "[Desktop Entry]\nType=Application\nName=Kyubi\n"
        f"Comment={values['summary']}\nExec=xdg-open {values['sign_in']}\n"
        "Icon=kyubi\nTerminal=false\nCategories=Utility;\n", encoding="utf-8")


def scripts(values: dict) -> dict:
    return {name: render((PACKAGING / "linux" / name).read_text(encoding="utf-8"), values)
            for name in ("preinst", "postinst", "prerm", "postrm")}


def build_deb(stage: Path, values: dict, version: str, arch: str, out: Path) -> Path:
    tree = Path(tempfile.mkdtemp(prefix="kyubi-deb-"))
    try:
        shutil.copytree(stage, tree, symlinks=True, dirs_exist_ok=True)
        # The package's top folder becomes `/` on the machine: never narrower than 0755.
        tree.chmod(0o755)
        control = tree / "DEBIAN"
        control.mkdir()
        size = sum(p.stat().st_size for p in tree.rglob("*") if p.is_file() and not p.is_symlink()) // 1024
        (control / "control").write_text(
            f"Package: {values['name']}\nVersion: {version}\nArchitecture: {arch}\n"
            f"Maintainer: Kyubi <kyubi@localhost>\nInstalled-Size: {size}\n"
            f"Depends: {', '.join(filter(None, ['adduser | passwd', 'systemd', values.get('deb_libc')]))}\n"
            f"Section: misc\nPriority: optional\n"
            f"Homepage: {values['homepage']}\n"
            f"Description: {values['summary']}\n {values['profile_title']} install profile.\n",
            encoding="utf-8")
        for name, text in scripts(values).items():
            (control / name).write_text(text, encoding="utf-8")
            (control / name).chmod(0o755)
        result = out / f"{values['name']}-{values['profile']}_{version}_{arch}.deb"
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", str(tree), str(result)],
                       check=True, stdout=subprocess.DEVNULL)
        return result
    finally:
        shutil.rmtree(tree)


def build_rpm(stage: Path, values: dict, version: str, arch: str, out: Path) -> Path:
    top = Path(tempfile.mkdtemp(prefix="kyubi-rpm-"))
    try:
        # The package owns its own folders (the program's, the docs') and every file; shared
        # system folders such as /usr/bin stay the system's.
        owned = [values["program"], values["docs"]]
        lines = []
        for path in sorted(stage.rglob("*")):
            relative = "/" + str(path.relative_to(stage))
            if path.is_dir() and not path.is_symlink():
                if any(relative == f or relative.startswith(f + "/") for f in owned):
                    lines.append(f"%dir {relative}")
            else:
                lines.append(relative)
        spec = top / "kyubi.spec"
        body = scripts(values)
        spec.write_text("\n".join([
            f"Name: {values['name']}",
            f"Version: {version.replace('-', '~')}",
            "Release: 1",
            f"Summary: {values['summary']}",
            f"License: {values['licence']}",
            f"URL: {values['homepage']}",
            "Requires: " + ", ".join(filter(None, ["systemd", "shadow-utils", values.get("rpm_libc")])),
            "AutoReqProv: no",
            "%description",
            f"{values['summary']}. {values['profile_title']} install profile.",
            "%install",
            f"cp -a {stage}/. %{{buildroot}}/",
            "%files",
            *lines,
            "%pre", body["preinst"],
            "%post", body["postinst"],
            "%preun", body["prerm"],
            "%postun", body["postrm"],
            "",
        ]), encoding="utf-8")
        subprocess.run(["rpmbuild", "-bb", "--quiet", "--target", arch,
                        "--define", f"_topdir {top}", "--define", "__strip /bin/true",
                        "--define", "_build_id_links none", "--define", "debug_package %{nil}",
                        str(spec)], check=True)
        built = next((top / "RPMS").rglob("*.rpm"))
        result = out / f"{values['name']}-{values['profile']}-{version}.{arch}.rpm"
        shutil.move(built, result)
        return result
    finally:
        shutil.rmtree(top)


def linux(args) -> None:
    values = values_for("linux", args.profile)
    deb_arch, rpm_arch = ARCHITECTURES[args.arch]
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix="kyubi-stage-"))
    try:
        stage_linux(Path(args.archive).resolve(), stage, values)
        glibc = needed_glibc(stage / values["program"].lstrip("/") / "kyubi")
        baseline = values["glibc"]
        if glibc and version_key(glibc) > version_key(baseline):
            raise SystemExit(
                f"package_install: the program needs glibc {glibc}, newer than the baseline {baseline} "
                f"in packaging/places.toml; build it with `cargo zigbuild --target "
                f"{zig_target(args.arch)}` (see `package_install.py target`)")
        if glibc:
            values["deb_libc"] = f"libc6 (>= {glibc})"
            values["rpm_libc"] = f"glibc >= {glibc}"
            print(f"needs glibc {glibc} or newer")
        for built in (build_deb(stage, values, args.version, deb_arch, out),
                      build_rpm(stage, values, args.version, rpm_arch, out)):
            digest(built)
            print(f"{built.name}  {built.stat().st_size} bytes")
    finally:
        shutil.rmtree(stage)


def image(args) -> None:
    """The container build context: the program, the settings, the Containerfile."""
    values = values_for("container", args.profile)
    context = Path(args.context).resolve()
    if context.exists():
        shutil.rmtree(context)
    extract(Path(args.archive).resolve(), context / "program")
    (context / "kyubi.toml").write_text(
        render((PACKAGING / "linux/kyubi.toml").read_text(encoding="utf-8"),
               dict(values, docs=values["program"], edge_id="{edge_id}")), encoding="utf-8")
    values["image"] = args.image or f"localhost/{values['name']}-{args.profile}:latest"
    # The service manager waits a little longer than the container's own stop timeout.
    values["stop_timeout_seconds"] = int(values["stop_seconds"]) + 30
    for name in ("Containerfile", "entrypoint.sh", "kyubi.container"):
        (context / name).write_text(
            render((PACKAGING / "container" / name).read_text(encoding="utf-8"), values),
            encoding="utf-8")
    (context / "entrypoint.sh").chmod(0o755)
    print(context)


def chart(args) -> None:
    """The Helm chart with the places filled in, ready for `helm package`."""
    values = values_for("container", args.profile)
    values["version"] = args.version
    out = Path(args.out).resolve() / values["name"]
    if out.exists():
        shutil.rmtree(out)
    source = PACKAGING / "helm"
    for path in sorted(source.rglob("*")):
        target = out / path.relative_to(source)
        if path.is_dir():
            target.mkdir(parents=True, exist_ok=True)
            continue
        text = path.read_text(encoding="utf-8")
        # Only the chart's data files carry places; templates are Helm's own and kept as they are.
        if path.name in ("Chart.yaml", "values.yaml"):
            text = render(text, values)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")
    print(out)


UNSHOWABLE = "|\n\r\"$`\\{}<>&"


def adapter_choices(catalogue: Path | None, profile_keys: list[str]) -> list[dict]:
    """The adapters a box can be installed with: one choice per connector card
    (connectors/*/card.toml, data) whose packages this build ships (its adapters/catalog.toml;
    every card's packages when no catalogue is given, for previews and tests). Each has its
    card key, title, one line, group (its card's direction: in, out, both or other), packages, and the
    roles it is ticked for: every role for "everything", else the card's suggested_for."""
    cards = [(card, tomllib.loads(card.read_text(encoding="utf-8")))
             for card in sorted((ROOT / "connectors").glob("*/card.toml"))]
    # One identity: a package is named by its own id (its manifest's, on its card), never by
    # the folder it is packed in; the folder name only finds the card's entry.
    ids = {}
    for card, data in cards:
        for entry in data.get("packages", []):
            if not entry.get("id"):
                raise SystemExit(f"package_install: {card}: package {entry['name']} has no id")
            ids[entry["name"]] = entry["id"]
    shipped = None
    if catalogue is not None:
        data = tomllib.loads(catalogue.read_text(encoding="utf-8")) if catalogue.is_file() else {"packages": []}
        shipped = set()
        for entry in data.get("packages", []):
            known = ids.get(entry["directory"])
            if known is None or entry.get("id", known) != known:
                raise SystemExit(f"package_install: {catalogue}: {entry['directory']} is not the package its card names")
            shipped.add(known)
    choices = []
    for card, data in cards:
        # A vendor profile card (openMAINT, SAP ...) ships inside the package it is a profile of.
        own = [p["id"] for p in data.get("packages", [])] or [ids.get(data.get("profile", {}).get("of", ""), "")]
        packages = [p for p in own if p and (shipped is None or p in shipped)]
        if not packages:
            continue
        key = card.parent.name
        # The card says which way its data moves; the group heading and tags never do.
        group = data.get("direction")
        if group not in DIRECTIONS:
            raise SystemExit(f"package_install: {card}: direction must be one of {', '.join(DIRECTIONS)}, not {group!r}")
        title = data.get("title", key)
        about = data.get("description", "")
        for name, text in (("title", title), ("description", about)):
            if any(c in text for c in UNSHOWABLE):
                raise SystemExit(f"package_install: {card}: {name} holds a character installers cannot show")
        for name in [key, *packages]:
            checked(name, "adapter")
        suggested = set(data.get("suggested_for", []))
        roles = [k for k in profile_keys if k == "everything" or k in suggested]
        choices.append({"key": key, "title": title, "about": about, "group": group,
                        "packages": packages, "roles": roles, "profile": not data.get("packages")})
    return choices


# The directions are listed once, in config/card-directions.toml (a Rust test checks the enum
# against it); only the headings are here.
DIRECTIONS = tuple(tomllib.loads((ROOT / "config" / "card-directions.toml").read_text(encoding="utf-8"))["directions"])
_HEADINGS = {"in": "Reads from the plant and business systems",
             "out": "Sends to other systems",
             "both": "Reads from and sends to other systems",
             "other": "Other"}
if set(_HEADINGS) != set(DIRECTIONS):
    raise SystemExit("package_install: config/card-directions.toml and the adapter headings disagree")
ADAPTER_GROUPS = [(direction, _HEADINGS[direction]) for direction in DIRECTIONS]


def nsis_adapters(choices: list[dict], role_keys: list[str]) -> str:
    """The installer's Adapters page (an NSIS components page) and its helpers: one section per
    adapter, grouped In / Out, its one line as the description; defaults by role; /ADAPTERS."""
    lines = ["; The adapters, generated by tools/package_install.py from connectors/*/card.toml and",
             "; the packages this build ships. Each section only records a choice; the main section",
             "; installs the ticked packages with kyubi adapters bundled --set.", ""]
    if not choices:
        # A build that ships no adapters: nothing to tick, and any /ADAPTERS name is unknown.
        return "\n".join(lines + [
            "Function AdapterDefaults", "FunctionEnd", "",
            "Function AdapterPick", "  StrCpy $1 0", '  ${If} $0 != ",,"', "    StrCpy $1 1",
            "  ${EndIf}", "FunctionEnd", "",
            'Function AdapterList', '  StrCpy $Adapters ""', '  StrCpy $AdapterCards ""', "FunctionEnd", ""]) + "\n"
    lines += ["${StrStr}", ""]
    index = {}
    for group, heading in ADAPTER_GROUPS:
        members = [c for c in choices if c["group"] == group]
        if not members:
            continue
        lines.append(f'SectionGroup /e "{heading}"')
        for c in members:
            at = len(index)
            index[c["key"]] = at
            lines += [f'  Section /o "{c["title"]}" SecAdapter{at}', "  SectionEnd"]
        lines.append("SectionGroupEnd")
    lines += ["", "!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN"]
    for c in choices:
        lines.append(f'  !insertmacro MUI_DESCRIPTION_TEXT ${{SecAdapter{index[c["key"]]}}} "{c["about"]}"')
    lines += ["!insertmacro MUI_FUNCTION_DESCRIPTION_END", ""]

    def tick(at: int, on: bool) -> list[str]:
        if on:
            return [f"  SectionGetFlags ${{SecAdapter{at}}} $1", "  IntOp $1 $1 | ${SF_SELECTED}",
                    f"  SectionSetFlags ${{SecAdapter{at}}} $1"]
        return [f"  SectionGetFlags ${{SecAdapter{at}}} $1", "  IntOp $1 $1 & ${SECTION_OFF}",
                f"  SectionSetFlags ${{SecAdapter{at}}} $1"]

    lines += ["; $Role: tick the adapters of that role, untick the others.", "Function AdapterDefaults"]
    for c in choices:
        at = index[c["key"]]
        lines += tick(at, False)
        for role in c["roles"]:
            lines.append(f'  ${{If}} $Role == "{role}"')
            lines += ["  " + l for l in tick(at, True)]
            lines.append("  ${EndIf}")
    lines += ["FunctionEnd", "",
              '; $0: ",a,b," card keys or package ids. Ticks exactly those; $1 is the number of',
              "; names in $0 that are no adapter of this installer (then nothing is ticked).",
              "Function AdapterPick", "  Push $0", "  StrCpy $2 0", "  StrCpy $3 1", "  ${Do}",
              '    ${WordFind} $0 "," "E+$3" $4', "    ${If} ${Errors}", "      ${Break}", "    ${EndIf}",
              "    IntOp $3 $3 + 1", '    ${If} $4 == ""', "      ${Continue}", "    ${EndIf}",
              "    StrCpy $5 0"]
    for c in choices:
        for name in [c["key"], *c["packages"]]:
            lines += [f'    ${{If}} $4 == "{name}"', "      StrCpy $5 1", "    ${EndIf}"]
    lines += ["    ${If} $5 == 0", "      IntOp $2 $2 + 1", "    ${EndIf}",
              "  ${Loop}", "  Pop $0", "  StrCpy $1 $2", "  ${If} $1 != 0", "    Return", "  ${EndIf}"]
    for c in choices:
        at = index[c["key"]]
        lines += tick(at, False)
        # A package id ticks the card that ships it, not the vendor profiles inside it.
        for name in [c["key"], *([] if c["profile"] else c["packages"])]:
            lines.append(f'  ${{StrStr}} $6 $0 ",{name},"')
            lines.append('  ${If} $6 != ""')
            lines += ["  " + l for l in tick(at, True)]
            lines.append("  ${EndIf}")
    lines += ["  StrCpy $1 0", "FunctionEnd", "",
              "; The ticked adapters: $Adapters (package ids) and $AdapterCards (card keys), comma-separated.",
              "Function AdapterList", '  StrCpy $Adapters ""', '  StrCpy $AdapterCards ""']
    for c in choices:
        at = index[c["key"]]
        lines += [f"  SectionGetFlags ${{SecAdapter{at}}} $1", "  IntOp $1 $1 & ${SF_SELECTED}",
                  "  ${If} $1 != 0", f'    StrCpy $AdapterCards "$AdapterCards{c["key"]},"']
        lines += [f'    StrCpy $Adapters "$Adapters{p},"' for p in c["packages"]]
        lines.append("  ${EndIf}")
    lines += ["FunctionEnd", ""]
    return "\n".join(lines) + "\n"


def shell_adapters(choices: list[dict]) -> str:
    """One "card|group|packages(space)|roles(space)" line per adapter, for the Linux and macOS
    install scripts."""
    return "\n".join(f"{c['key']}|{c['group']}|{' '.join(c['packages'])}|{' '.join(c['roles'])}"
                     for c in choices)


def nsis_roles(values: dict) -> str:
    """The installer's role page and checks for this build's choices (an NSIS include)."""
    choices = role_choices(values["profile"])
    lines = [
        "; The box's role, generated by tools/package_install.py from crates/kyubi-bin/profiles.toml.",
        f'!define ROLE_DEFAULT "{values["role_default"]}"',
        f'!define ROLE_UNATTENDED "{values["role_unattended"]}"',
        "",
        "; $0: a role key. Sets $1 to 1 when it is one of this build's roles, else 0.",
        "Function KnownRole",
        "  StrCpy $1 0",
    ]
    lines += [f'  ${{If}} $0 == "{c["key"]}"\n    StrCpy $1 1\n  ${{EndIf}}' for c in choices]
    lines += [
        "FunctionEnd",
        "",
        "; $0: a role key. Sets $1 to 1 when that role serves the browser set-up.",
        "Function RoleOpensBrowser",
        "  StrCpy $1 0",
    ]
    lines += [f'  ${{If}} $0 == "{c["key"]}"\n    StrCpy $1 1\n  ${{EndIf}}'
              for c in choices if values["first_run_role"] in c["roles"]]
    lines += [
        "FunctionEnd",
        "",
        "Function RolePage",
        '  !insertmacro MUI_HEADER_TEXT "Role of this box" "The one question"',
        "  nsDialogs::Create 1018",
        "  Pop $0",
        '  ${NSD_CreateLabel} 0 0 100% 12u "What will this box do?"',
        "  Pop $0",
    ]
    for at, c in enumerate(choices):
        flag = "|${WS_GROUP}" if at == 0 else ""
        lines += [
            f'  ${{NSD_CreateRadioButton}} 0 {18 + at * 24}u 100% 10u "{c["title"][:1].upper() + c["title"][1:]}"',
            f"  Pop $RoleButton{at}",
            f'  ${{NSD_CreateLabel}} 12u {29 + at * 24}u 100% 10u "{c["about"]}"',
            "  Pop $0",
            f'  ${{If}} $Role == "{c["key"]}"\n    ${{NSD_Check}} $RoleButton{at}\n  ${{EndIf}}',
        ]
        if flag:
            lines.append(f"  ${{NSD_AddStyle}} $RoleButton{at} ${{WS_GROUP}}")
    lines += ["  nsDialogs::Show", "FunctionEnd", "", "Function RolePageLeave"]
    lines += [f'  ${{NSD_GetState}} $RoleButton{at} $0\n  ${{If}} $0 == ${{BST_CHECKED}}\n    StrCpy $Role "{c["key"]}"\n  ${{EndIf}}'
              for at, c in enumerate(choices)]
    lines += ["FunctionEnd", ""]
    variables = [f"Var RoleButton{at}" for at in range(len(choices))]
    return "\n".join(variables + lines) + "\n"


def sector_choices(program: Path) -> list[str]:
    """Only folders carried by this release become installer choices."""
    directory = program / "ontology" / "packs"
    choices = []
    for file in sorted(directory.glob("*/pack.json")):
        name = file.parent.name
        if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,127}", name):
            raise ValueError(f"invalid sector pack folder: {name!r}")
        choices.append(name)
    return choices


def nsis_sectors(choices: list[str]) -> str:
    lines = ['SectionGroup "Site vocabulary"'] if choices else []
    for index, key in enumerate(choices):
        lines.extend([f'  Section /o "{key}" SecVocab{index}', '  SectionEnd'])
    if choices:
        lines.append('SectionGroupEnd')
    lines.extend(['Function SectorList', '  StrCpy $Sectors ""'])
    for index, key in enumerate(choices):
        lines.extend([f'  SectionGetFlags ${{SecVocab{index}}} $1',
                      '  IntOp $1 $1 & ${SF_SELECTED}', '  ${If} $1 != 0',
                      f'    StrCpy $Sectors "$Sectors {key}"', '  ${EndIf}'])
    return "\n".join(lines + ['FunctionEnd', ''])


def windows(args) -> None:
    values = values_for("windows", args.profile)
    folder = Path(args.folder).resolve()
    if not (folder / "kyubi.exe").is_file():
        raise SystemExit(f"package_install: {folder} has no kyubi.exe")
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    result = out / f"Kyubi-Setup-{args.profile}-{args.version}.exe"
    roles = Path(tempfile.mkdtemp(prefix="kyubi-nsis-")) / "roles.nsh"
    roles.write_text(nsis_roles(values), encoding="utf-8")
    keys = [c["key"] for c in role_choices(values["profile"])]
    choices = adapter_choices(folder / "adapters/catalog.toml", keys)
    adapters = roles.parent / "adapters.nsh"
    adapters.write_text(nsis_adapters(choices, keys) + "\n" + nsis_sectors(sector_choices(folder)), encoding="utf-8")
    marks = brand(roles.parent / "brand")
    defines = {
        "SOURCE": folder, "OUTFILE": result, "VERSION": args.version, "PROFILE": args.profile,
        "PROFILE_TITLE": values["profile_title"], "NAME": values["name"],
        "SUMMARY": values["summary"], "PROGRAM": values["program"], "DATA": values["data"],
        "SETTINGS": values["settings"], "LOGS": values["logs"],
        "TEMPLATE": PACKAGING / "windows/kyubi.toml", "ROLES": roles, "ADAPTERS": adapters,
        "FIRST_RUN": values["first_run"],
        "LOGIN": values["sign_in"],
        "START_WAIT": values["start_wait_seconds"], "CODE_WAIT": values["code_wait_seconds"],
        "BRAND": marks,
    }
    command = [args.makensis, "-V2", "-WX", "-INPUTCHARSET", "UTF8"]
    command += [f"-D{name}={value}" for name, value in defines.items()]
    command.append(str(PACKAGING / "windows/kyubi.nsi"))
    try:
        subprocess.run(command, check=True)
    finally:
        shutil.rmtree(roles.parent)
    digest(result)
    print(f"{result.name}  {result.stat().st_size} bytes")


def macos_distribution(values: dict, version: str) -> str:
    """The pkg's distribution: one choice per role (the default ticked), then Kyubi itself."""
    choices = role_choices(values["profile"])
    ident = values["identifier"]
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '<installer-gui-script minSpecVersion="2">',
        f'    <title>Kyubi ({values["profile_title"]})</title>',
        '    <options customize="always" require-scripts="true" rootVolumeOnly="true" hostArchitectures="arm64,x86_64"/>',
        '    <domains enable_localSystem="true"/>',
        '    <choices-outline>',
    ]
    lines += [f'        <line choice="role-{c["key"]}"/>' for c in choices]
    sectors = values.get("sectors", [])
    lines += [f'        <line choice="sector-{key}"/>' for key in sectors]
    lines += ['        <line choice="kyubi"/>', '    </choices-outline>']
    for c in choices:
        ticked = "true" if c["key"] == values["role_default"] else "false"
        title = c["title"][:1].upper() + c["title"][1:]
        lines += [
            f'    <choice id="role-{c["key"]}" title="{title}" description="{c["about"]}" start_selected="{ticked}">',
            f'        <pkg-ref id="{ident}.role.{c["key"]}"/>',
            '    </choice>',
        ]
    lines += [
        '    <choice id="kyubi" title="Kyubi" visible="false" enabled="false" start_selected="true">',
        f'        <pkg-ref id="{ident}"/>',
        '    </choice>',
        f'    <pkg-ref id="{ident}" version="{version}">kyubi.pkg</pkg-ref>',
    ]
    lines += [f'    <pkg-ref id="{ident}.role.{c["key"]}" version="{version}">role-{c["key"]}.pkg</pkg-ref>'
              for c in choices]
    for key in sectors:
        lines.extend([f'    <choice id="sector-{key}" title="Vocabulary: {key}" start_selected="false">',
                      f'        <pkg-ref id="{ident}.sector.{key}"/>', '    </choice>',
                      f'    <pkg-ref id="{ident}.sector.{key}" version="{version}">sector-{key}.pkg</pkg-ref>'])
    lines.append('</installer-gui-script>')
    return "\n".join(lines) + "\n"


def macos(args) -> None:
    """Kyubi.pkg inside Kyubi.dmg: the program, the role choices and the install scripts. With
    --stage-only (any system) the folder pkgbuild and productbuild read is written and kept."""
    values = values_for("macos", args.profile)
    # install.md comes in the release archive, beside the program.
    values["docs"] = values["program"]
    checked(args.version, "version")
    choices = role_choices(args.profile)
    out = Path(args.out).resolve()
    stage = out / "stage"
    if stage.exists():
        shutil.rmtree(stage)
    root = stage / "root"
    program = root / values["program"].lstrip("/")
    extract(Path(args.archive).resolve(), program)
    (program / "kyubi").chmod(0o755)
    (program / "kyubi.toml.template").write_text(
        render((PACKAGING / "linux/kyubi.toml").read_text(encoding="utf-8"), values), encoding="utf-8")
    uninstall = program / "uninstall.sh"
    uninstall.write_text(render((PACKAGING / "macos/uninstall.sh").read_text(encoding="utf-8"), values),
                         encoding="utf-8")
    uninstall.chmod(0o755)
    marks = brand(stage / "brand")
    shutil.copy2(marks / "kyubi.icns", program / "kyubi.icns")
    shutil.rmtree(marks)
    scripts_folder = stage / "scripts"
    scripts_folder.mkdir(parents=True)
    for name in ("preinstall", "postinstall"):
        script = scripts_folder / name
        script.write_text(render((PACKAGING / "macos" / name).read_text(encoding="utf-8"), values),
                          encoding="utf-8")
        script.chmod(0o755)
    for c in choices:
        marker = stage / f"role-{c['key']}" / values["program"].lstrip("/") / "role-choice" / c["key"]
        marker.parent.mkdir(parents=True)
        marker.write_text("", encoding="utf-8")
    values["sectors"] = sector_choices(program)
    for key in values["sectors"]:
        marker = stage / f"sector-{key}" / values["program"].lstrip("/") / "sector-choice" / key
        marker.parent.mkdir(parents=True)
        marker.touch()
    (stage / "distribution.xml").write_text(macos_distribution(values, args.version), encoding="utf-8")
    if args.stage_only:
        print(stage)
        return
    pkgs = stage / "pkgs"
    pkgs.mkdir()
    ident = values["identifier"]
    subprocess.run(["pkgbuild", "--root", str(root), "--scripts", str(scripts_folder), "--identifier", ident,
                    "--version", args.version, "--install-location", "/", str(pkgs / "kyubi.pkg")], check=True)
    for c in choices:
        subprocess.run(["pkgbuild", "--root", str(stage / f"role-{c['key']}"), "--identifier",
                        f"{ident}.role.{c['key']}", "--version", args.version, "--install-location", "/",
                        str(pkgs / f"role-{c['key']}.pkg")], check=True)
    for key in values["sectors"]:
        subprocess.run(["pkgbuild", "--root", str(stage / f"sector-{key}"), "--identifier",
                        f"{ident}.sector.{key}", "--version", args.version, "--install-location", "/",
                        str(pkgs / f"sector-{key}.pkg")], check=True)
    product = out / f"Kyubi-{args.profile}-{args.version}.pkg"
    command = ["productbuild", "--distribution", str(stage / "distribution.xml"), "--package-path", str(pkgs)]
    if args.sign:
        command += ["--sign", args.sign]
    subprocess.run(command + [str(product)], check=True)
    dmg_folder = stage / "dmg"
    dmg_folder.mkdir()
    shutil.copy2(product, dmg_folder / "Kyubi.pkg")
    dmg = out / f"Kyubi-{args.profile}-{args.version}.dmg"
    subprocess.run(["hdiutil", "create", "-volname", "Kyubi", "-srcfolder", str(dmg_folder), "-ov",
                    "-format", "UDZO", str(dmg)], check=True)
    for built in (product, dmg):
        digest(built)
        print(f"{built.name}  {built.stat().st_size} bytes{'' if args.sign else ' (unsigned)'}")
    shutil.rmtree(stage)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    forms = parser.add_subparsers(dest="form", required=True)
    baseline = forms.add_parser("target", help="the Rust target for the Linux C library baseline")
    baseline.add_argument("--arch", choices=sorted(ARCHITECTURES), default="x64")
    for name in ("linux", "image", "chart", "windows", "macos"):
        form = forms.add_parser(name)
        form.add_argument("--profile", required=True)
        if name == "windows":
            form.add_argument("--folder", required=True, help="the extracted release zip")
            form.add_argument("--makensis", default="makensis")
        elif name != "chart":
            form.add_argument("--archive", required=True)
        if name == "image":
            form.add_argument("--context", required=True)
            form.add_argument("--image", help="the image reference the Quadlet unit runs")
        else:
            form.add_argument("--version", required=True)
            form.add_argument("--out", required=True)
        if name == "linux":
            form.add_argument("--arch", choices=sorted(ARCHITECTURES), default="x64")
        if name == "macos":
            form.add_argument("--stage-only", action="store_true",
                              help="write the folder pkgbuild reads and stop (any system)")
            form.add_argument("--sign", help="a Developer ID Installer identity; unsigned when not given")
    args = parser.parse_args()
    if args.form == "target":
        target(args)
        return 0
    checked(args.profile, "profile")
    if args.profile not in profiles():
        raise SystemExit(f"package_install: unknown profile {args.profile!r}; known: {sorted(profiles())}")
    if hasattr(args, "version"):
        checked(args.version, "version")
    {"linux": linux, "image": image, "chart": chart, "windows": windows, "macos": macos}[args.form](args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
