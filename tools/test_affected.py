"""The affected gate preserves its checks when Windows needs smaller argv."""
import pathlib
import unittest
from unittest.mock import patch

if __package__:
    from . import affected
else:
    import affected


class WorkspaceFormatting(unittest.TestCase):
    def test_every_package_keeps_the_same_formatter_check(self):
        packages = {name: pathlib.Path(name) for name in ("second", "first")}
        with patch.object(affected, "step", return_value=True) as check:
            self.assertTrue(affected.format_workspace(packages))
        self.assertEqual(check.call_args_list, [
            unittest.mock.call("fmt first", ["cargo", "fmt", "-p", "first", "--check"]),
            unittest.mock.call("fmt second", ["cargo", "fmt", "-p", "second", "--check"]),
        ])

    def test_one_failure_does_not_skip_the_remaining_packages(self):
        packages = {name: pathlib.Path(name) for name in ("first", "second")}
        with patch.object(affected, "step", side_effect=[False, True]) as check:
            self.assertFalse(affected.format_workspace(packages))
        self.assertEqual(check.call_count, len(packages))

    def test_no_packages_cannot_claim_a_formatting_pass(self):
        self.assertFalse(affected.format_workspace({}))


class InputOwnership(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = pathlib.Path(self.directory.name)
        self.dirs = {name: self.root / 'crates' / name for name in
                     ('kyubi-documents', 'kyubi-role-screen', 'kyubi-bin')}
        for name, directory in self.dirs.items():
            directory.mkdir(parents=True)
            (directory / 'lib.rs').write_text(
                'include_str!("../../../config/documents.toml")' if name == 'kyubi-documents'
                else 'include_str!("../../../config/screens.toml")' if name == 'kyubi-role-screen'
                else '', encoding='utf-8')
        self.rules = affected.policy(affected.ROOT)

    def select(self, files):
        return affected.select(files, self.root, self.dirs, self.rules)

    def test_configuration_selects_owners_and_every_transitive_consumer(self):
        docs = self.select(['config/documents.toml'])
        self.assertEqual(docs.crates, {'kyubi-documents', 'kyubi-role-screen'})
        graph = {'kyubi-documents': {'kyubi-role-screen'}, 'kyubi-role-screen': {'kyubi-bin'}}
        self.assertEqual(affected.with_dependents(docs.crates, graph), set(self.dirs))
        self.assertEqual(self.select(['config/screens.toml']).crates, {'kyubi-role-screen'})

    def test_installer_helm_cloud_and_workflow_inputs_have_real_checks(self):
        for path, required in [
            ('tools/package_install.py', 'packaging'),
            ('packaging/helm/templates/statefulset.yaml', 'packaging'),
            ('deploy/cloud/aws.toml', 'cloud'),
            ('.github/workflows/audit-fixes.yml', 'python'),
        ]:
            with self.subTest(path=path):
                selected = self.select([path])
                self.assertIn(required, selected.checks)
                self.assertTrue(self.rules['check'][required]['commands'])

    def test_unknown_behavior_input_and_unread_config_refuse_visibly(self):
        for path in ('new-runtime/worker.py', 'new-runtime/prompt.md',
                     'tools/unclassified-worker.py', 'config/no-reader.toml'):
            with self.subTest(path=path), self.assertRaises(affected.Unowned):
                self.select([path])

    def test_documentation_does_not_select_unrelated_runtime_checks(self):
        selected = self.select(['docs/tutorials/040-plant-documents.md', 'tasks/lanes/audit-fixes.md'])
        self.assertFalse(selected.crates)
        self.assertFalse(selected.checks)
        self.assertFalse(selected.web)

    def test_chart_changes_select_the_existing_full_helm_assertions(self):
        for path in ('packaging/helm/templates/statefulset.yaml', 'tools/package_install.py'):
            with self.subTest(path=path):
                self.assertIn('helm', self.select([path]).checks)
        for platform in ('win32', 'linux', 'darwin'):
            command = affected.commands(self.rules['check']['helm'], platform)[0]
            self.assertIn('packaging/tests/container_check.py', command)
            self.assertIn('--helm-only', command)

    def test_platform_commands_keep_common_coverage_and_refuse_missing_implementations(self):
        check = {'commands': [['common']], 'platform_commands': {'linux': [['unix']]}}
        self.assertEqual(affected.commands(check, 'win32'), [['common']])
        self.assertEqual(affected.commands(check, 'linux'), [['common'], ['unix']])
        with self.assertRaises(affected.Unowned):
            affected.commands({'platform_commands': {'linux': [['unix']]}}, 'win32')

    def test_a_company_schema_pack_has_its_owner_without_a_new_literal_reader(self):
        dirs = {**self.dirs, 'kyubi-context': self.root / 'crates/kyubi-context'}
        selected = affected.select(['context/schema/new-company.toml'], self.root, dirs, self.rules)
        self.assertEqual(selected.crates, {'kyubi-context'})

    def test_web_and_rust_are_both_kept_in_a_mixed_change(self):
        selected = self.select(['web/src/main.tsx', 'crates/kyubi-documents/lib.rs'])
        self.assertTrue(selected.web)
        self.assertEqual(selected.crates, {'kyubi-documents'})

    def test_bad_owner_declaration_never_becomes_a_documentation_pass(self):
        rules = {'input': [{'paths': ['x/**'], 'crates': ['misspelled-crate']}]}
        with self.assertRaises(affected.Unowned):
            affected.select(['x/file'], self.root, self.dirs, rules)

    def test_empty_check_commands_cannot_claim_coverage(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / '.github').mkdir()
            (root / '.github/affected.toml').write_text(
                'version=1\n[check.empty]\ncommands=[]\n'
                '[[input]]\npaths=["tools/**"]\nchecks=["empty"]\n', encoding='utf-8')
            with self.assertRaises(affected.Unowned):
                affected.policy(root)

    def test_changed_paths_retain_spaces_and_include_removed_files(self):
        with patch.object(affected, 'run', side_effect=[
                'base\n', 'docs/a file.md\0docs/日本語.md\0docs/carriage\rreturn.md\0', 'crates/removed file.rs\0', 'tools/new file.py\0']):
            self.assertEqual(affected.changed_files('main'),
                             ['crates/removed file.rs', 'docs/a file.md', 'docs/carriage\rreturn.md', 'docs/日本語.md', 'tools/new file.py'])

    def test_git_and_metadata_output_are_utf8_on_every_platform(self):
        from types import SimpleNamespace
        original = '日本語\r\n\0'
        with patch.object(affected.subprocess, 'run', return_value=SimpleNamespace(stdout=original.encode('utf-8'))) as execute:
            self.assertEqual(affected.run(['git', 'status']), original)
        self.assertFalse(execute.call_args.kwargs.get('text', False))

    def test_local_lock_edge_selects_owner_but_external_change_selects_everyone(self):
        from types import SimpleNamespace
        before = '''version = 4
[[package]]
name = "kyubi-bin"
version = "0.1.0"
dependencies = ["external"]
[[package]]
name = "external"
version = "1.0.0"
source = "registry+https://example.invalid/index"
checksum = "old"
'''
        local = before.replace('["external"]', '["external", "kyubi-documents"]')
        lock = self.root / 'Cargo.lock'
        helper = affected.select.__globals__['local_lock_owners']
        with patch.dict(helper.__globals__, subprocess=unittest.mock.Mock(
                run=unittest.mock.Mock(return_value=SimpleNamespace(stdout=before)))):
            lock.write_text(local, encoding='utf-8')
            self.assertEqual(helper(self.root, 'HEAD', self.dirs), {'kyubi-bin'})
            lock.write_text(local.replace('checksum = "old"', 'checksum = "new"'), encoding='utf-8')
            self.assertEqual(helper(self.root, 'HEAD', self.dirs), set(self.dirs))

    def test_documentation_only_main_invokes_no_formatter_or_architecture_gate(self):
        with patch.object(affected, 'changed_files', return_value=['docs/README.md']), \
             patch.object(affected, 'workspace', return_value=(self.dirs, {})), \
             patch.object(affected, 'run', side_effect=['', 'known-base', 'known-head']), \
             patch.object(affected, 'step') as check, \
             patch.object(affected, 'format_workspace') as formatter, \
             patch('builtins.print'), \
             patch('sys.argv', ['affected.py']):
            self.assertEqual(affected.main(), 0)
        check.assert_not_called()
        formatter.assert_not_called()

    def test_unowned_input_refuses_at_the_normal_entry_point_before_any_check(self):
        with patch.object(affected, 'changed_files', return_value=['new-runtime/worker.py']), \
             patch.object(affected, 'workspace', return_value=(self.dirs, {})), \
             patch.object(affected, 'run', side_effect=['', 'known-base']), \
             patch.object(affected, 'step') as check, \
             patch('builtins.print') as output, \
             patch('sys.argv', ['affected.py']):
            self.assertEqual(affected.main(), 2)
        check.assert_not_called()
        self.assertTrue(any('AFFECTED RUN REFUSED' in str(call) and
                            'new-runtime/worker.py' in str(call)
                            for call in output.call_args_list))


if __name__ == "__main__":
    unittest.main()
