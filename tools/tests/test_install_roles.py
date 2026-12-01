"""The box's role at install (install-wizard (removed, in git history), step 1): the choices come from the
install profiles, the shared shell choice behaves the same on Linux and macOS, and a role that
is not offered is refused before anything changes."""

import os
import pty
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import package_install  # noqa: E402


def script(body: str, values: dict) -> str:
    return values["choose_role"] + "\n" + body


class Choices(unittest.TestCase):
    def test_choices_are_the_profiles_the_build_carries(self):
        everything = [c["key"] for c in package_install.role_choices("everything")]
        self.assertEqual(everything[:2], ["edge", "edge-screen"])
        self.assertIn("central", everything)
        self.assertEqual([c["key"] for c in package_install.role_choices("edge")], ["edge"])
        with self.assertRaises(SystemExit):
            package_install.role_choices("../edge")

    def test_defaults_fall_back_to_what_the_build_offers(self):
        values = package_install.values_for("linux", "edge")
        self.assertEqual(values["role_default"], "edge")
        self.assertEqual(values["role_unattended"], "edge")
        values = package_install.values_for("linux", "everything")
        self.assertEqual(values["role_default"], "edge-screen")
        self.assertEqual(values["role_unattended"], "edge")

    def test_a_title_that_would_break_an_installer_is_refused(self):
        real = package_install.profiles
        try:
            package_install.profiles = lambda: {"edge": {"title": "x'; rm -rf /", "roles": []}}
            with self.assertRaises(SystemExit):
                package_install.role_choices("edge")
        finally:
            package_install.profiles = real


class Choose(unittest.TestCase):
    def setUp(self):
        self.values = package_install.values_for("linux", "everything")
        self.dir = Path(tempfile.mkdtemp())
        self.file = self.dir / "install.toml"

    def run_choice(self, env: dict, tty_answers: str | None = None):
        body = f'kyubi_choose_role "{self.file}"\nkyubi_write_role "$KYUBI_CHOSEN" "{self.file}"\necho "chosen=$KYUBI_CHOSEN"\n'
        path = self.dir / "choose.sh"
        path.write_text(script(body, self.values))
        environment = {"PATH": os.environ["PATH"], **env}
        if tty_answers is None:
            # No controlling terminal: as under a script or a package manager without one.
            done = subprocess.run(["sh", str(path)], env=environment, capture_output=True,
                                  text=True, start_new_session=True, stdin=subprocess.DEVNULL)
            return done.returncode, done.stdout + done.stderr
        pid, fd = pty.fork()
        if pid == 0:
            os.execve("/bin/sh", ["sh", str(path)], environment)
        os.write(fd, tty_answers.encode())
        out = b""
        while True:
            try:
                chunk = os.read(fd, 4096)
            except OSError:
                break
            if not chunk:
                break
            out += chunk
        _, status = os.waitpid(pid, 0)
        return os.waitstatus_to_exitcode(status), out.decode(errors="replace")

    def written(self):
        return self.file.read_text() if self.file.exists() else None

    def test_kyubi_role_is_taken_without_questions(self):
        code, out = self.run_choice({"KYUBI_ROLE": "central"})
        self.assertEqual(code, 0, out)
        self.assertIn("chosen=central", out)
        self.assertIn('profile = "central"', self.written())

    def test_an_unknown_or_hostile_role_is_refused_and_nothing_is_written(self):
        for bad in ["huge", "edge;reboot", "../edge", "edge\nedge", ".*", "EDGE"]:
            code, out = self.run_choice({"KYUBI_ROLE": bad})
            self.assertEqual(code, 3, (bad, out))
            self.assertIn("is not a role of this package", out)
            self.assertIsNone(self.written(), bad)

    def test_nobody_to_ask_takes_the_unattended_role_and_says_so(self):
        code, out = self.run_choice({})
        self.assertEqual(code, 0, out)
        self.assertIn("installed as edge", out)
        self.assertIn('profile = "edge"', self.written())

    def test_an_upgrade_keeps_the_earlier_role(self):
        self.file.write_text('[install]\nprofile = "central"\n')
        code, out = self.run_choice({})
        self.assertIn("chosen=central", out)
        # Unless KYUBI_ROLE says otherwise.
        code, out = self.run_choice({"KYUBI_ROLE": "edge-screen"})
        self.assertIn("chosen=edge-screen", out)

    def test_a_terminal_is_asked_with_the_default_first_offered(self):
        code, out = self.run_choice({}, "\n")
        self.assertEqual(code, 0, out)
        self.assertIn("what will this box do?", out)
        self.assertIn("1  edge collector · reads the plant, keeps the sealed log", out)
        self.assertIn("Choose [2]", out)
        self.assertIn("chosen=edge-screen", out)
        self.file.unlink()
        code, out = self.run_choice({}, "3\n")
        self.assertIn("chosen=central", out)

    def test_a_terminal_answer_that_is_no_choice_is_asked_again_then_refused(self):
        code, out = self.run_choice({}, "9\n1\n")
        self.assertIn("Type a number from 1 to", out)
        self.assertIn("chosen=edge", out)
        self.file.unlink()
        code, out = self.run_choice({}, "x\n0\n-1\n$(reboot)\n99\n")
        self.assertEqual(code, 3, out)
        self.assertIsNone(self.written())


class Packages(unittest.TestCase):
    def test_every_linux_script_renders_with_no_placeholder_left(self):
        values = package_install.values_for("linux", "everything")
        for name, text in package_install.scripts(values).items():
            leftover = [w for w in ("{choose_role}", "{role_choices}", "{program}", "{role_default}")
                        if w in text]
            self.assertEqual(leftover, [], name)
            done = subprocess.run(["sh", "-n"], input=text, text=True, capture_output=True)
            self.assertEqual(done.returncode, 0, (name, done.stderr))

    def test_the_preinst_refuses_an_unknown_role_before_unpacking(self):
        values = package_install.values_for("linux", "everything")
        text = package_install.scripts(values)["preinst"]
        env = {"PATH": os.environ["PATH"]}
        self.assertEqual(subprocess.run(["sh", "-c", text, "preinst", "install"], env=env,
                                        capture_output=True).returncode, 0)
        done = subprocess.run(["sh", "-c", text, "preinst", "install"],
                              env={**env, "KYUBI_ROLE": "nope"}, capture_output=True, text=True)
        self.assertEqual(done.returncode, 3, done.stderr)


    def test_purge_deletes_the_data_only_when_asked(self):
        values = dict(package_install.values_for("linux", "everything"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for key in ("data", "settings", "logs", "program"):
                values[key] = str(root / key)
            # A user that does not exist: the account part is skipped, the folders are what count.
            values["user"] = "kyubi-test-nobody"
            text = package_install.render(
                (package_install.PACKAGING / "linux" / "postrm").read_text(encoding="utf-8"), values)
            def make():
                for key in ("data", "settings", "logs", "program"):
                    (root / key / "secrets").mkdir(parents=True, exist_ok=True)
                    (root / key / "secrets" / "x").write_text("s")
            env = {"PATH": os.environ["PATH"]}
            make()
            kept = subprocess.run(["sh", "-c", text, "postrm", "purge"], env=env,
                                  capture_output=True, text=True)
            self.assertEqual(kept.returncode, 0, kept.stderr)
            self.assertTrue((root / "data" / "secrets" / "x").exists(), "purge without asking deleted data")
            gone = subprocess.run(["sh", "-c", text, "postrm", "purge"],
                                  env={**env, "KYUBI_DELETE_DATA": "1"}, capture_output=True, text=True)
            self.assertEqual(gone.returncode, 0, gone.stderr)
            self.assertEqual([k for k in ("data", "settings", "logs", "program") if (root / k).exists()], [])
            make()
            rpm = subprocess.run(["sh", "-c", text, "postun", "0"],
                                 env={**env, "KYUBI_DELETE_DATA": "1"}, capture_output=True, text=True)
            self.assertEqual(rpm.returncode, 0, rpm.stderr)
            self.assertFalse((root / "data").exists(), "rpm erase with KYUBI_DELETE_DATA kept the data")


class Windows(unittest.TestCase):
    def test_the_role_page_lists_exactly_the_build_s_roles(self):
        values = package_install.values_for("windows", "everything")
        text = package_install.nsis_roles(values)
        for choice in package_install.role_choices("everything"):
            self.assertIn(f'StrCpy $Role "{choice['key']}"', text)
            self.assertIn(choice["about"], text)
        self.assertIn('!define ROLE_UNATTENDED "edge"', text)
        edge = package_install.nsis_roles(package_install.values_for("windows", "edge"))
        self.assertNotIn("central", edge)
        # Only roles that carry the screen open the browser set-up.
        opens = text.split("Function RoleOpensBrowser")[1].split("FunctionEnd")[0]
        self.assertIn('"edge-screen"', opens)
        self.assertNotIn('"edge"\n', opens)

    @unittest.skipUnless(shutil.which("makensis"), "makensis is not installed here")
    def test_the_installer_compiles_with_warnings_as_errors(self):
        folder = Path(tempfile.mkdtemp())
        (folder / "kyubi.exe").write_text("stub")
        for profile in ("edge", "everything"):
            done = subprocess.run([sys.executable, str(ROOT / "tools/package_install.py"), "windows",
                                   "--folder", str(folder), "--profile", profile, "--version", "0.9.0",
                                   "--out", str(folder / "out")], capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)



class Mac(unittest.TestCase):
    def postinstall_choice(self, ticked: list[str]) -> str:
        """The rendered postinstall's role choice, run against markers in a test folder."""
        program = Path(tempfile.mkdtemp())
        values = package_install.values_for("macos", "everything")
        values["program"] = str(program)
        values["role_roles"] = "\n".join(f'        {c["key"]}) echo "{" ".join(c["roles"])}" ;;'
                                          for c in package_install.role_choices("everything"))
        values["choose_role"] = package_install.render(
            (ROOT / "packaging/common/choose-role.sh").read_text(), values)
        text = package_install.render((ROOT / "packaging/macos/postinstall").read_text(), values)
        head = text.split("\nif ! dscl")[0]
        for key in ticked:
            (program / "role-choice").mkdir(exist_ok=True)
            (program / "role-choice" / key).write_text("")
        done = subprocess.run(["sh", "-c", head + '\necho "chosen=$KYUBI_CHOSEN"'],
                              env={"PATH": os.environ["PATH"]}, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, start_new_session=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse((program / "role-choice").exists(), "the markers are left behind")
        return done.stdout.strip().splitlines()[-1]

    def test_one_ticked_role_is_the_role(self):
        self.assertEqual(self.postinstall_choice(["central"]), "chosen=central")

    def test_several_ticked_roles_become_the_first_that_carries_them_all(self):
        self.assertEqual(self.postinstall_choice(["edge", "edge-screen"]), "chosen=edge-screen")
        self.assertEqual(self.postinstall_choice(["edge-screen", "central"]), "chosen=central")

    def test_none_ticked_takes_the_unattended_role(self):
        self.assertEqual(self.postinstall_choice([]), "chosen=edge")

    def test_the_staged_pkg_has_one_choice_per_role_and_valid_scripts(self):
        work = Path(tempfile.mkdtemp())
        archive = work / "k.tar.gz"
        (work / "kyubi").write_text("#!/bin/sh\n")
        subprocess.run(["tar", "-czf", str(archive), "-C", str(work), "kyubi"], check=True)
        done = subprocess.run([sys.executable, str(ROOT / "tools/package_install.py"), "macos",
                               "--archive", str(archive), "--profile", "everything", "--version",
                               "0.9.0", "--out", str(work / "out"), "--stage-only"],
                              capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        stage = work / "out/stage"
        import xml.dom.minidom
        document = xml.dom.minidom.parse(str(stage / "distribution.xml"))
        ids = [c.getAttribute("id") for c in document.getElementsByTagName("choice")]
        self.assertEqual(ids, ["role-edge", "role-edge-screen", "role-central", "role-everything", "kyubi"])
        for script in [*(stage / "scripts").iterdir(), stage / "root/Library/Kyubi/uninstall.sh"]:
            self.assertEqual(subprocess.run(["sh", "-n", str(script)]).returncode, 0, script)
            self.assertNotIn("{program}", script.read_text())


if __name__ == "__main__":
    unittest.main()


class Adapters(unittest.TestCase):
    """The adapters a box is installed with (release 0.3: chosen in the installer)."""

    keys = [c["key"] for c in package_install.role_choices("everything")]

    def choices(self, shipped=None):
        if shipped is None:
            return package_install.adapter_choices(None, self.keys)
        folder = Path(tempfile.mkdtemp())
        catalogue = folder / "catalog.toml"
        catalogue.write_text("version = 1\n" + "".join(
            f'\n[[packages]]\ndirectory = "{p}"\ndigest = "x"\n' for p in shipped))
        return package_install.adapter_choices(catalogue, self.keys)

    def test_everything_ticks_every_adapter_and_other_roles_their_cards(self):
        choices = self.choices()
        self.assertTrue(all("everything" in c["roles"] for c in choices))
        ticked = {c["key"] for c in choices if "edge-screen" in c["roles"]}
        self.assertEqual(ticked, {"native-mqtt", "native-mqtt-in", "native-mqtt-sparkplug", "native-opcua"})
        self.assertFalse([c for c in choices if "edge" in c["roles"]])
        groups = {c["key"]: c["group"] for c in choices}
        self.assertEqual(groups["native-opcua"], "in")
        self.assertEqual(groups["native-postgres"], "out")
        self.assertEqual(groups["native-openmaint"], "in")
        # The card's own direction, not its group heading or tags: a database reader is "in".
        self.assertEqual(groups["native-sql-in"], "in")
        self.assertEqual(groups["native-clamav-scan"], "other")

    def test_every_card_names_its_direction_and_the_installer_files_it_there(self):
        said = {card.parent.name: tomllib.loads(card.read_text(encoding="utf-8")).get("direction")
                for card in sorted((ROOT / "connectors").glob("*/card.toml"))}
        self.assertTrue(said)
        for key, direction in said.items():
            self.assertIn(direction, package_install.DIRECTIONS, key)
        self.assertEqual({c["key"]: c["group"] for c in self.choices()}, said)

    def test_the_installers_directions_are_the_one_shared_list(self):
        listed = tomllib.loads((ROOT / "config" / "card-directions.toml").read_text(encoding="utf-8"))["directions"]
        self.assertEqual(list(package_install.DIRECTIONS), listed)
        self.assertEqual([group for group, _ in package_install.ADAPTER_GROUPS], listed)

    def test_a_card_without_a_valid_direction_is_refused_by_the_installer(self):
        for line, said in (("", "None"), ('direction = "sideways"\n', "'sideways'"), ("direction = 1\n", "1")):
            with self.assertRaises(SystemExit) as refused:
                self.adapter_choices_from_card(line)
            message = str(refused.exception)
            self.assertIn("direction must be one of " + ", ".join(package_install.DIRECTIONS), message)
            self.assertTrue(message.endswith(f", not {said}"), message)

    def test_a_card_with_a_valid_direction_is_accepted_and_filed_there(self):
        for direction in package_install.DIRECTIONS:
            choices = self.adapter_choices_from_card(f'direction = "{direction}"\n')
            self.assertEqual([(c["key"], c["group"]) for c in choices], [("native-x", direction)])

    def adapter_choices_from_card(self, line):
        root = Path(tempfile.mkdtemp())
        (root / "connectors" / "native-x").mkdir(parents=True)
        (root / "connectors" / "native-x" / "card.toml").write_text(
            'title = "X"\ntags = ["Plant"]\n' + line
            + '[[packages]]\nname = "native-x"\nid = "kyubi-x"\n', encoding="utf-8")
        with mock.patch.object(package_install, "ROOT", root):
            return package_install.adapter_choices(None, self.keys)

    def test_only_what_the_build_ships_is_offered(self):
        choices = self.choices(["native-opcua", "native-mqtt-json"])
        # Named by the packages' own ids, never the folders they are packed in.
        self.assertEqual([(c["key"], c["packages"]) for c in choices],
                         [("native-mqtt", ["kyubi-mqtt-json"]), ("native-opcua", ["kyubi-opcua-native"])])

    def test_a_catalogue_whose_id_is_not_its_card_s_is_refused(self):
        folder = Path(tempfile.mkdtemp())
        catalogue = folder / "catalog.toml"
        catalogue.write_text('version = 1\n\n[[packages]]\ndirectory = "native-opcua"\n'
                             'id = "native-opcua"\ndigest = "x"\n')
        with self.assertRaises(SystemExit):
            package_install.adapter_choices(catalogue, self.keys)
        catalogue.write_text('version = 1\n\n[[packages]]\ndirectory = "native-opcua"\n'
                             'id = "kyubi-opcua-native"\ndigest = "x"\n')
        self.assertEqual(package_install.adapter_choices(catalogue, self.keys)[0]["packages"], ["kyubi-opcua-native"])

    def test_every_card_package_has_its_own_id(self):
        for card in sorted((ROOT / "connectors").glob("*/card.toml")):
            for entry in tomllib.loads(card.read_text())["packages"] if "packages" in tomllib.loads(card.read_text()) else []:
                self.assertTrue(entry.get("id"), f"{card}: {entry['name']}")

    def test_the_adapters_page_has_one_section_per_adapter_with_its_title_and_line(self):
        choices = self.choices()
        text = package_install.nsis_adapters(choices, self.keys)
        for c in choices:
            self.assertIn(f'"{c["title"]}"', text)
            self.assertIn(c["about"], text)
            for p in c["packages"]:
                self.assertIn(f'StrCpy $Adapters "$Adapters{p},"', text)
        defaults = text.split("Function AdapterDefaults")[1].split("FunctionEnd")[0]
        self.assertEqual(defaults.count('$Role == "everything"'), len(choices))
        self.assertIn('SectionGroup /e "Sends to other systems"', text)

    @unittest.skipUnless(shutil.which("makensis"), "makensis is not installed here")
    def test_the_installer_with_adapters_compiles_with_warnings_as_errors(self):
        folder = Path(tempfile.mkdtemp())
        (folder / "kyubi.exe").write_text("stub")
        (folder / "adapters").mkdir()
        (folder / "adapters/catalog.toml").write_text(
            'version = 1\n\n[[packages]]\ndirectory = "native-opcua"\ndigest = "x"\n'
            '\n[[packages]]\ndirectory = "native-postgres"\ndigest = "y"\n')
        done = subprocess.run([sys.executable, str(ROOT / "tools/package_install.py"), "windows",
                               "--folder", str(folder), "--profile", "everything", "--version", "0.9.0",
                               "--out", str(folder / "out")], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)

    def shell(self, env: dict, kept: str | None = None):
        values = package_install.values_for("linux", "everything")
        folder = Path(tempfile.mkdtemp())
        kept_file = folder / "adapters.list"
        if kept is not None:
            kept_file.write_text(kept)
        body = (f'kyubi_choose_adapters "${{ROLE}}" "{kept_file}"\n'
                'echo "chosen=$KYUBI_ADAPTERS_CHOSEN"\n')
        path = folder / "choose.sh"
        path.write_text(script(body, values))
        done = subprocess.run(["sh", str(path)], env={"PATH": os.environ["PATH"], "KYUBI_NO_TTY": "1", **env},
                              capture_output=True, text=True, stdin=subprocess.DEVNULL, start_new_session=True)
        return done.returncode, done.stdout + done.stderr

    def test_linux_and_macos_take_the_role_s_adapters_kyubi_adapters_or_the_kept_list(self):
        code, out = self.shell({"ROLE": "edge-screen"})
        self.assertEqual(code, 0, out)
        self.assertIn("kyubi-mqtt-json", out)
        self.assertIn("kyubi-opcua-native", out)
        code, out = self.shell({"ROLE": "everything"})
        self.assertIn("native-http-json", out)
        self.assertIn("native-timescaledb", out)
        # openMAINT is a profile of the HTTP JSON package: ticking it installs that package.
        code, out = self.shell({"ROLE": "edge", "KYUBI_ADAPTERS": "native-openmaint"})
        self.assertEqual(out.strip().split("chosen=")[1].split(), ["native-http-json"])
        code, out = self.shell({"ROLE": "everything", "KYUBI_ADAPTERS": "native-postgres,native-bacnet"})
        self.assertEqual(code, 0, out)
        self.assertEqual(out.strip().split("chosen=")[1].split(), ["native-postgres", "native-bacnet"])
        code, out = self.shell({"ROLE": "everything"}, kept="native-kafka\n")
        self.assertEqual(out.strip().split("chosen=")[1].split(), ["kyubi-kafka-native"])
        # A package id names that package; a card key all the card's.
        code, out = self.shell({"ROLE": "edge", "KYUBI_ADAPTERS": "kyubi-mqtt-sparkplug"})
        self.assertEqual(out.strip().split("chosen=")[1].split(), ["kyubi-mqtt-sparkplug"])

    def test_an_unknown_or_hostile_adapter_is_refused_before_anything_changes(self):
        for name in ("nope", "a;rm", "../x"):
            code, out = self.shell({"ROLE": "everything", "KYUBI_ADAPTERS": name})
            self.assertEqual(code, 3, out)
