"""Platform-neutral install-role choices, shared by every packaging gate."""
import sys
import unittest
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import package_install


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



class WindowsRendering(unittest.TestCase):
    def test_the_role_page_lists_exactly_the_build_s_roles(self):
        values = package_install.values_for("windows", "everything")
        text = package_install.nsis_roles(values)
        for choice in package_install.role_choices("everything"):
            self.assertIn(f'StrCpy $Role "{choice["key"]}"', text)
            self.assertIn(choice["about"], text)
        self.assertIn('!define ROLE_UNATTENDED "edge"', text)
        edge = package_install.nsis_roles(package_install.values_for("windows", "edge"))
        self.assertNotIn("central", edge)
        # Only roles that carry the screen open the browser set-up.
        opens = text.split("Function RoleOpensBrowser")[1].split("FunctionEnd")[0]
        self.assertIn('"edge-screen"', opens)
        self.assertNotIn('"edge"\n', opens)
