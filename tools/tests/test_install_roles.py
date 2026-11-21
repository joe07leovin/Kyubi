"""The box's role at install (tasks/lanes/install-wizard.md, step 1): the choices come from the
install profiles, the shared shell choice behaves the same on Linux and macOS, and a role that
is not offered is refused before anything changes."""

import os
import pty
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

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
