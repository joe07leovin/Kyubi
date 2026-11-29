"""Scoped gate selection, with actual pre-fix source as a negative control. No compilers."""
from __future__ import annotations

import contextlib
import copy
from functools import partial
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import affected
from affected_inputs import Selection, SelectionError, load, select

# Frozen pre-fix input, read from Git rather than copying an obsolete selector into a fixture.
BEFORE = "fc3086eaafff0b04c1128506dfa94bc1d6d0e9e1"
REGRESSIONS = {
    "config/documents.toml": "kyubi-documents",
    "config/screens.toml": "kyubi-role-screen",
    "tools/package_install.py": "kyubi-host",
    "packaging/helm/templates/statefulset.yaml": "kyubi-host",
}


def selector_at(revision):
    result = subprocess.run(["git", "show", f"{revision}:tools/affected.py"], cwd=ROOT,
                            capture_output=True, text=True)
    if result.returncode:
        raise AssertionError(f"cannot read selector at {revision}: {result.stderr.strip()}")
    before = result.stdout
    namespace = {"__file__": str(ROOT / "tools/affected.py"),
                 "__name__": "affected_before", "__package__": ""}
    exec(compile(before, namespace["__file__"], "exec"), namespace)
    return namespace


class Owners(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dirs = {tomllib.loads(p.read_text(encoding="utf-8"))["package"]["name"]:
                    p.parent.resolve() for p in (ROOT / "crates").glob("*/Cargo.toml")}
        cls.policy = load(ROOT / ".github/affected.toml", set(cls.dirs))

    def picked(self, names):
        return select(names, self.dirs, ROOT, self.policy)

    def test_owner_flow_parts_select_their_real_consumers_and_version_guard(self):
        self.assertIn("dependency-versions", self.policy["always"]["checks"])
        for path in ["crates/kyubi-documents/src/lib.rs", "crates/kyubi-role-generate/src/lib.rs",
                     "generate/packs/fuxa-process/area.svg"]:
            with self.subTest(path=path):
                self.assertIn("kyubi-role-screen", self.picked([path]).crates)
        for path in ["crates/kyubi-broker/src/server.rs", "crates/template-source/src/lib.rs",
                     "testdata/owner-live-flow.toml"]:
            with self.subTest(path=path):
                self.assertIn("kyubi-mqtt", self.picked([path]).crates)
        for path in ["crates/kyubi-role-screen/src/front_door.rs", "web/src/App.tsx",
                     "crates/native-mqtt-in/src/lib.rs", "tools/owner_flows.py"]:
            with self.subTest(path=path):
                selected = self.picked([path])
                self.assertIn("owner-site-flow", selected.checks)
                self.assertTrue({"kyubi-bin", "native-mqtt-in", "kyubi-mqtt", "native-webhook"} <= selected.crates)

    def test_idle_target_cache_inputs_select_their_real_checks_without_rust(self):
        for path in ["tools/trim_target.py", "tools/trim_build.py", "tools/tests/test_trim_target.py",
                     "tools/build-budget.toml", "tools/smoke/storage.py"]:
            with self.subTest(path=path):
                selected = self.picked([path])
                self.assertIn("target-cache", selected.checks)
                self.assertEqual(selected.crates, set())
                self.assertFalse(selected.web)
        self.assertIn("tools.tests.test_trim_target", self.policy["checks"]["target-cache"]["command"])

    def test_four_audit_inputs_select_their_actual_consumers(self):
        for path, owner in REGRESSIONS.items():
            with self.subTest(path=path):
                self.assertIn(owner, self.picked([path]).crates)
        self.assertIn("package", self.picked(["tools/package_install.py"]).checks)
        self.assertIn("cloud", self.picked(["packaging/helm/templates/statefulset.yaml"]).checks)

    def test_the_same_four_assertions_reject_the_actual_previous_selector(self):
        namespace = selector_at(BEFORE)
        for path, owner in REGRESSIONS.items():
            with self.subTest(path=path), self.assertRaises(AssertionError):
                selected, _ = namespace["touched_crates"]([path], self.dirs)
                self.assertIn(owner, selected)
        print("NEGATIVE CONTROL: four ownership assertions fail on actual pre-fix source")

    def test_real_staged_and_committed_renames_keep_both_input_owners(self):
        previous = selector_at("8ed03607")
        # Real Git, isolated from the caller's repository, index, hooks and signing settings.
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        # Pass env to children: restoring os.environ can remove empty Git values on Windows.
        with tempfile.TemporaryDirectory(prefix="affected-rename-") as temp:
            root = Path(temp)

            def git(*args):
                return subprocess.run(["git", *args], cwd=root, env=env, check=True,
                                      capture_output=True, text=True).stdout.strip()

            git("init", "-q", "--initial-branch=main")
            for key, value in {"user.name": "Fixture", "user.email": "fixture@example.invalid",
                               "commit.gpgsign": "false", "core.autocrlf": "false",
                               "core.hooksPath": str(root / "no-hooks"), "diff.renames": "true"}.items():
                git("config", "--local", key, value)
            (root / "config").mkdir()
            (root / "docs").mkdir()
            (root / "config/documents.toml").write_text("fixture = true\n", encoding="utf-8")
            git("add", "config/documents.toml")
            git("commit", "-qm", "before")
            base = git("rev-parse", "HEAD")
            git("mv", "config/documents.toml", "docs/moved.md")
            self.assertIn("R100", git("diff", "--cached", "--name-status", "HEAD"))
            for stage in ["staged", "committed"]:
                if stage == "committed":
                    git("commit", "-qm", "after")
                with self.subTest(stage=stage):
                    with mock.patch.object(affected, "ROOT", root), \
                         mock.patch.object(affected, "run", partial(affected.run, env=env)):
                        names = affected.changed_files(base)
                    self.assertEqual(names, ["config/documents.toml", "docs/moved.md"])
                    self.assertTrue({"kyubi-documents", "kyubi-role-screen"} <= self.picked(names).crates)
                    with mock.patch.dict(previous, ROOT=root, run=partial(previous["run"], env=env)):
                        missed = previous["changed_files"](base)
                    self.assertEqual(missed, ["docs/moved.md"], "negative control must reproduce the omission")
                    self.assertFalse(self.picked(missed).crates)
        print("NEGATIVE CONTROL: actual 8ed03607 loses the old owner for staged and committed Git renames")

    def test_generator_and_fixture_folders_keep_their_consumers(self):
        generators = {"kyubi-generator", "kyubi-role-generate"}
        for name in ["generate/limits.toml", "generate/packs/new-format/deep/template.json",
                     "generate/packs/another-format/new-file.bin"]:
            with self.subTest(name=name):
                self.assertEqual(self.picked([name]).crates, generators | {"kyubi-role-screen"})
        fixtures = generators | {"kyubi-ingest-json", "kyubi-collector", "kyubi-rules-contract"}
        for name in ["fixtures/perspective-process/context-links.json",
                     "fixtures/new-family/deep/new-file.bin"]:
            with self.subTest(name=name):
                self.assertEqual(self.picked([name]).crates, fixtures)
        # Reviewed folder owners remain additive with literal include readers.
        self.assertIn("kyubi-ingest-json", self.picked(["fixtures/business/submission-v1.json"]).crates)
        self.assertIn("kyubi-rules-contract", self.picked(["fixtures/rules/Tick.hex"]).crates)

    def test_lane_proof_folders_are_documentation(self):
        for name in ["tasks/lanes/new-proof/deep/capture.png",
                     "tasks/lanes/another-proof/trace.json"]:
            with self.subTest(name=name):
                picked = self.picked([name])
                self.assertFalse(picked.crates)
                self.assertFalse(picked.web)
                self.assertEqual(picked.checks, {"affected", "dependency-versions"})
        with self.assertRaisesRegex(SelectionError, "unclassified"):
            self.picked(["tasks/lanes/new-behavior/hidden.py"])

    def test_top_level_folders_on_main_have_owners(self):
        # Track main's real directory inventory, not this checkout's caches or a frozen list.
        result = subprocess.run(["git", "ls-tree", "-d", "--name-only", "-z", "origin/main"],
                                cwd=ROOT, check=True, capture_output=True, text=True)
        folders = set(result.stdout.split("\0")) - {""}
        self.assertTrue(folders)
        # Cargo homes, referenced connector packages, web and Cargo config have structural owners.
        automatic = {folder.relative_to(ROOT).parts[0] for folder in self.dirs.values()}
        automatic.update({"connectors", "web", ".cargo"})
        declared = {pattern.split("/", 1)[0] for entry in self.policy["inputs"]
                    for pattern in entry["paths"] if "/" in pattern}
        # load() already requires every rule to name valid consumers/checks or documentation.
        self.assertFalse(folders - automatic - declared,
                         f"main folders without a reviewed owner: {sorted(folders - automatic - declared)}")

    def test_shared_data_folder_owners_are_not_a_workspace_fallback(self):
        expected = {
            "syntax/new-family/new.toml": {"kyubi-syntax", "kyubi-front-door", "kyubi-role-screen"},
            "rules-packs/new-family/new.json": {"kyubi-formula", "kyubi-rules-lang",
                                                "kyubi-role-rules", "kyubi-role-screen"},
            "testdata/new-family/new.bin": {"kyubi-base", "kyubi-bin", "kyubi-collector",
                                             "kyubi-config", "kyubi-connectors", "kyubi-context",
                                             "kyubi-documents", "kyubi-gateway", "kyubi-mqtt",
                                             "kyubi-role-rules", "kyubi-role-screen",
                                             "kyubi-sink-process", "kyubi-source-process"},
        }
        for name, owners in expected.items():
            with self.subTest(name=name):
                picked = self.picked([name])
                self.assertEqual(picked.crates, owners)
                self.assertLess(picked.crates, set(self.dirs))
        with self.assertRaisesRegex(SelectionError, "unclassified"):
            self.picked(["new-unowned-folder/new.bin"])

    def test_storage_workflow_selects_its_executable_contract_owners(self):
        picked = self.picked([".github/workflows/storage-contract.yml"])
        self.assertEqual(picked.crates, {
            "kyubi-observation-contract", "kyubi-wal", "kyubi-collector", "kyubi-gateway",
            "kyubi-sql-sink", "kyubi-mqtt", "kyubi-rules-engine", "kyubi-screen-reads",
            "kyubi-role-screen", "kyubi-role-rules", "kyubi-bin",
        })
        self.assertTrue(picked.web)
        self.assertTrue({"affected", "dependency-versions", "build-tools", "check-accounting", "checkout-bytes",
                         "smoke-reporting"}.issubset(picked.checks))
        self.assertLess(picked.crates, set(self.dirs))

    def test_storage_reporting_fixture_runs_its_own_check_without_rust(self):
        picked = self.picked(["tools/tests/test_smoke_reporting.py"])
        self.assertEqual(picked.crates, set())
        self.assertFalse(picked.web)
        self.assertEqual(picked.checks, {"affected", "dependency-versions", "smoke-reporting"})
        self.assertEqual(self.policy["checks"]["smoke-reporting"]["command"],
                         ["{python}", "-m", "unittest", "tools.tests.test_smoke_reporting"])

    def test_workflow_and_deployment_have_scoped_executable_checks(self):
        workflow = self.picked([".github/workflows/check.yml"])
        self.assertIn("build-tools", workflow.checks)
        self.assertIn("check-accounting", workflow.checks)
        self.assertFalse(workflow.crates)
        deploy = self.picked(["deploy/packs/kyubi-standard/compose.yaml"])
        self.assertIn("kyubi-role-deploy", deploy.crates)
        self.assertNotEqual(deploy.crates, set(self.dirs))
        cloud = self.picked(["deploy/cloud/aws/main.tf"])
        self.assertIn("cloud", cloud.checks)
        self.assertIn("kyubi-role-central", cloud.crates)

    def test_unknown_behavior_is_refused_including_under_documentation(self):
        for name in ["config/unknown.toml", "tools/new-tool.py", ".github/workflows/new.yml",
                     "docs/tutorials/hidden.py", "unknown with spaces.txt"]:
            with self.subTest(name=name), self.assertRaisesRegex(SelectionError, "unclassified"):
                self.picked([name])

    def test_documentation_does_not_select_the_workspace_or_web(self):
        picked = self.picked(["README.md", "tasks/lanes/audit-p2.md", "docs/reviews/audit.md"])
        self.assertFalse(picked.crates)
        self.assertFalse(picked.web)
        self.assertEqual(picked.checks, {"affected", "dependency-versions"})

    def test_cargo_and_web_selection_accumulate_in_any_order(self):
        for names in [["Cargo.toml", "web/src/App.tsx"], ["web/src/App.tsx", "Cargo.lock"]]:
            picked = self.picked(names)
            self.assertEqual(picked.crates, set(self.dirs))
            self.assertTrue(picked.web)

    def test_bad_paths_are_refused_before_source_reads(self):
        for name in ["../config/documents.toml", "/absolute", "C:/windows", "a\\b", "a/./b", ""]:
            with self.subTest(name=name), self.assertRaises(SelectionError):
                self.picked([name])

    def test_combined_load_deduplicates_checks_and_keeps_every_owner(self):
        names = list(REGRESSIONS) * 200
        picked = self.picked(names)
        self.assertTrue(set(REGRESSIONS.values()) <= picked.crates)
        self.assertEqual(picked.checks, {"affected", "dependency-versions", "package", "cloud"})

    def test_literal_external_includes_select_the_reader_even_when_documentation(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            source = root / "reader/src/lib.rs"
            source.parent.mkdir(parents=True)
            source.write_text('const HELP: &str = include_str!("../../help.md");', encoding="utf-8")
            policy = {"always": {"checks": []}, "inputs": [
                {"paths": ["*.md"], "documentation": True, "reason": "help"}]}
            picked = select(["help.md"], {"reader": source.parent.parent}, root, policy)
            self.assertEqual(picked.crates, {"reader"})
            # A new connector not mentioned by any reader is never silently omitted.
            with self.assertRaises(SelectionError):
                select(["connectors/new/adapter.toml"], {"reader": source.parent.parent}, root, policy)

    def test_main_seed_and_sector_inputs_keep_their_checks_and_consumers(self):
        seed = self.picked(["tools/seed_ontology/import_seed.py"])
        self.assertEqual(seed.checks, {"affected", "dependency-versions", "seed-ontology"})
        self.assertFalse(seed.crates)
        self.assertEqual(self.policy["checks"]["seed-ontology"]["command"],
                         ["{python}", "tools/seed_ontology/check.py"])
        for path in ["ontology/ont-001.json", "ontology/site_packs.py",
                     "ontology/packs/manufacturing/pack.json"]:
            with self.subTest(path=path):
                picked = self.picked([path])
                expected = {"affected", "dependency-versions", "seed-ontology", "sector-packs"}
                if path == "ontology/ont-001.json":
                    expected.add("language-survey")
                self.assertEqual(picked.checks, expected)
                self.assertTrue({"kyubi-context", "kyubi-collector"} <= picked.crates)
        dictionary = self.picked(["context/dictionary/ont-001.toml"])
        self.assertIn("seed-ontology", dictionary.checks)
        self.assertIn("kyubi-context", dictionary.crates)
        sectors = self.picked(["tools/tests/test_sector_packs.py"])
        self.assertEqual(sectors.checks, {"affected", "dependency-versions", "sector-packs"})
        self.assertEqual(sectors.crates, {"kyubi-context", "kyubi-collector"})

    def test_additional_map_owner_and_check_need_no_selector_edit(self):
        policy = copy.deepcopy(self.policy)
        policy["inputs"].append({"paths": ["company/custom.json"], "crates": ["kyubi-documents"],
                                 "checks": ["package"], "reason": "company parser fixtures"})
        picked = select(["company/custom.json"], self.dirs, ROOT, policy)
        self.assertEqual(picked.crates, {"kyubi-documents"})
        self.assertEqual(picked.checks, {"affected", "dependency-versions", "package"})

    def test_unknown_owner_check_and_silent_rules_are_refused(self):
        for entry in [dict(crates=["not-a-crate"]), dict(checks=["not-a-check"]), {},
                      dict(crates=["kyubi-host"], documentation=True)]:
            with tempfile.TemporaryDirectory() as temp:
                file = Path(temp) / "policy.toml"
                text = 'version=1\n[always]\nchecks=[]\n[checks]\n[[inputs]]\npaths=["fixture"]\nreason="fixture"\n'
                for key, value in entry.items():
                    text += f"{key} = " + json.dumps(value) + "\n"
                file.write_text(text, encoding="utf-8")
                with self.assertRaises(SelectionError):
                    load(file, set(self.dirs))

    def test_workspace_graph_uses_local_normal_dev_and_build_dependencies(self):
        metadata = {"packages": [
            dict(name="leaf", manifest_path=str(ROOT / "crates/leaf/Cargo.toml"), dependencies=[]),
            *[dict(name=kind, manifest_path=str(ROOT / f"crates/{kind}/Cargo.toml"), dependencies=[
                dict(name="leaf", path=str(ROOT / "crates/leaf"), kind=kind)])
              for kind in ["normal", "dev", "build"]],
            dict(name="unrelated", manifest_path=str(ROOT / "crates/unrelated/Cargo.toml"), dependencies=[])]}
        with mock.patch.object(affected, "run", return_value=json.dumps(metadata)):
            _, graph = affected.workspace()
        self.assertEqual(affected.with_dependents({"leaf"}, graph), {"leaf", "normal", "dev", "build"})


class Driver(unittest.TestCase):
    def test_git_nul_paths_keep_spaces_and_newlines(self):
        with mock.patch.object(affected, "run", side_effect=["base", "space name.py\0", "line\nname.py\0", ""]):
            self.assertEqual(affected.changed_files("base"), ["line\nname.py", "space name.py"])

    def test_external_failure_fails_the_gate_without_a_cargo_fallback(self):
        policy = {"checks": {"fixture": {"command": ["{python}", "-c", "raise SystemExit(1)"]}}}
        calls = []
        def fake_step(title, command):
            calls.append((title, command))
            return title != "fixture"
        with mock.patch.object(sys, "argv", ["affected"]), \
             mock.patch.object(affected, "run", side_effect=["", "fixture-head"]), \
             mock.patch.object(affected, "changed_files", return_value=["fixture"]), \
             mock.patch.object(affected, "workspace", return_value=({}, {})), \
             mock.patch.object(affected, "selection", return_value=(Selection(checks={"fixture"}), policy)), \
             mock.patch.dict(affected.BUDGET, clean_if_low=lambda **_: None), \
             mock.patch.object(affected, "step", side_effect=fake_step), \
             contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(affected.main(), 1)
        self.assertIn("AFFECTED RUN FAILED", output.getvalue())
        self.assertIn(("fixture", [sys.executable, "-c", "raise SystemExit(1)"]), calls)
        self.assertFalse(any(title in ("tests", "clippy") for title, _ in calls))

    def test_unclassified_input_refuses_before_any_build_or_cleanup(self):
        with mock.patch.object(sys, "argv", ["affected"]), \
             mock.patch.object(affected, "run", return_value=""), \
             mock.patch.object(affected, "changed_files", return_value=["new-tool.py"]), \
             mock.patch.object(affected, "workspace", return_value=({}, {})), \
             mock.patch.object(affected, "selection", side_effect=SelectionError("unclassified new-tool.py")), \
             mock.patch.object(affected, "step") as step, \
             mock.patch.dict(affected.BUDGET, clean_if_low=mock.Mock()) as budget, \
             contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(affected.main(), 2)
            step.assert_not_called()
            budget["clean_if_low"].assert_not_called()
        self.assertIn("AFFECTED RUN REFUSED", output.getvalue())

    def test_preview_paths_cannot_override_a_real_gate(self):
        with mock.patch.object(sys, "argv", ["affected", "--path", "README.md"]), \
             contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as result:
            affected.main()
        self.assertEqual(result.exception.code, 2)
