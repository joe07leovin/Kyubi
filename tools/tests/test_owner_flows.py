"""The real-flow runner reuses packaging and never stubs partners or swallows failure."""
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock
from tools import owner_flows


class OwnerFlows(unittest.TestCase):
    def test_site_reuses_packaging_existing_target_and_cypress_real_walk(self):
        with tempfile.TemporaryDirectory() as name:
            # Exercise canonicalization on every OS, including macOS /var -> /private/var.
            alias = Path(name) / "alias"
            alias.mkdir()
            fixture = alias / ".." / "kyubi-owner-site-fixture"
            fixture.mkdir()
            with mock.patch.object(owner_flows.tempfile, "mkdtemp", return_value=str(fixture)), \
                 mock.patch.object(owner_flows.tempfile, "gettempdir", return_value=name), \
                 mock.patch.object(owner_flows.subprocess, "run") as run, \
                 mock.patch.object(owner_flows.shutil, "rmtree") as cleanup:
                owner_flows.site(Path(name))
            self.assertEqual(run.call_count, 2)
            prepare, walk = run.call_args_list
            self.assertNotIn("--no-build", prepare.args[0])
            self.assertIn("--target-dir", prepare.args[0])
            self.assertIn("cypress/e2e/real-flow.real.cy.ts", walk.args[0])
            self.assertEqual(walk.kwargs["env"]["KYUBI_E2E_PROGRAM"], str((fixture / "program").resolve()))
            self.assertTrue(all(call.kwargs["check"] for call in run.call_args_list))
            cleanup.assert_called_once_with(fixture.resolve())

    def test_failed_step_is_not_retried_or_cleaned_away(self):
        with tempfile.TemporaryDirectory() as name:
            fixture = Path(name)
            with mock.patch.object(owner_flows.tempfile, "mkdtemp", return_value=name), \
                 mock.patch.object(owner_flows.subprocess, "run", side_effect=subprocess.CalledProcessError(1, "fixture")) as run, \
                 mock.patch.object(owner_flows.shutil, "rmtree") as cleanup:
                with self.assertRaises(subprocess.CalledProcessError):
                    owner_flows.site(fixture)
                self.assertEqual(run.call_count, 1)
                cleanup.assert_not_called()
