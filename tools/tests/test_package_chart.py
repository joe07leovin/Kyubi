"""Portable checks of the real install-form renderer; no service or system install."""
import contextlib
import io
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest

from tools import package_install


class Chart(unittest.TestCase):
    def test_release_chart_carries_every_template_and_resolves_only_package_placeholders(self):
        with tempfile.TemporaryDirectory() as temp:
            args = SimpleNamespace(profile="edge", version="9.0.0", out=temp)
            with contextlib.redirect_stdout(io.StringIO()):
                package_install.chart(args)
            name = package_install.values_for("container", "edge")["name"]
            chart = Path(temp) / name
            source = package_install.PACKAGING / "helm"
            expected = {p.relative_to(source) for p in source.rglob("*") if p.is_file()}
            self.assertEqual({p.relative_to(chart) for p in chart.rglob("*") if p.is_file()}, expected)
            for path in expected:
                text = (chart / path).read_text(encoding="utf-8")
                if path.name in ("Chart.yaml", "values.yaml"):
                    for key in package_install.values_for("container", "edge"):
                        self.assertNotIn("{" + key + "}", text)
                else:
                    self.assertEqual(text, (source / path).read_text(encoding="utf-8"))
            schema = json.loads((chart / "values.schema.json").read_text(encoding="utf-8"))
            self.assertFalse(schema["additionalProperties"])
            self.assertEqual(schema["properties"]["replicas"]["const"], 1)
            self.assertIn("9.0.0", (chart / "Chart.yaml").read_text(encoding="utf-8"))

    def test_installer_inputs_refuse_unknown_profiles_and_unsafe_metadata(self):
        with self.assertRaises(SystemExit):
            package_install.role_choices("../not-a-profile")
        for value in ["../escape", "x; touch injected", "x\nsecond-command"]:
            with self.assertRaises(SystemExit):
                package_install.checked(value, "fixture")
