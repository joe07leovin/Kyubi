"""Regression cases for fail-closed check accounting; no services needed."""
import datetime
import collections
import contextlib
import io
import importlib.util
from pathlib import Path
import unittest
import tempfile
import json
import tomllib

spec = importlib.util.spec_from_file_location('checks', Path(__file__).parents[1] / 'checks.py')
checks = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checks)


class Accounting(unittest.TestCase):
    def test_portable_installer_cases_keep_their_strict_nightly_accounting(self):
        plan = tomllib.loads((Path(__file__).parents[2] / '.github/checks.toml').read_text(encoding='utf-8'))
        module = 'tools.tests.test_install_choices'
        suite = unittest.defaultTestLoader.loadTestsFromName(module)
        names = {test.id() for group in suite for test in group}
        self.assertEqual(len(names), 4)
        for name in names:
            expected = [entry for entry in plan['expected_python'] if entry['name'] == name]
            self.assertEqual(len(expected), 1, name)
            self.assertEqual(expected[0]['status'], 'ok')
            self.assertEqual(set(expected[0]['suites']), {'tools', 'tools-local'})
        for key in ('tools', 'tools-local'):
            self.assertIn(module, plan['suites'][key]['python_modules'])
        self.assertFalse(any(entry['name'].startswith('tools.tests.test_install_roles.Choices.')
                             or entry['name'] == 'tools.tests.test_install_roles.Windows.test_the_role_page_lists_exactly_the_build_s_roles'
                             for entry in plan['expected_python']))

    def test_legacy_npm_licences_are_declared_version_matched_and_fail_closed(self):
        lock = {'packages': {'node_modules/fixture': {'version': '1.0.0'}}}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package = root / 'node_modules/fixture/package.json'
            package.parent.mkdir(parents=True)
            metadata = dict(name='fixture', version='1.0.0', licenses=[{'type': 'MIT'}])
            package.write_text(json.dumps(metadata), encoding='utf-8')
            self.assertEqual(checks.web_licences(lock, {'MIT'}, {}, root), [])
            for change in [dict(version='2.0.0'), dict(name='other'), dict(licenses=[]),
                           dict(licenses=[{'type': 'MIT'}, {'type': 'GPL-3.0-only'}]),
                           dict(licenses=[{'url': 'no licence type'}])]:
                package.write_text(json.dumps(dict(metadata, **change)), encoding='utf-8')
                self.assertTrue(checks.web_licences(lock, {'MIT'}, {}, root))
        self.assertTrue(checks.web_licences(lock, {'MIT'}, {}))

    def test_records_executed_and_ignored_reasons(self):
        actual = checks.outcomes('test reading ... ok\ntest broker ... ignored, needs broker\n')
        checks.verify(['reading', 'broker'], actual, {'reading': 'ok', 'broker': 'ignored'})
        self.assertEqual(actual['broker'][1], 'needs broker')
        captured = io.StringIO()
        with contextlib.redirect_stdout(captured):
            checks.report_counts(collections.Counter(ok=0, FAILED=4, ignored=2))
        self.assertEqual(captured.getvalue(), 'CHECKED: 4 tests run; 2 ignored with reason; 4 failed\n')


    def test_renamed_deleted_filtered_or_unexecuted_expected_tests_fail(self):
        for actual in [{}, {'renamed': ('ok', '')}, {'reading': ('ignored', 'missing runtime')}]:
            with self.assertRaises(RuntimeError):
                checks.verify(list(actual), actual, {'reading': 'ok'})
        with self.assertRaises(RuntimeError):
            checks.verify(['reading'], {}, {})

    def test_ignored_without_reason_duplicate_and_failed_tests_fail(self):
        for output in ['test x ... ignored\n', 'test x ... ok\ntest x ... ok\n']:
            with self.assertRaises(RuntimeError):
                checks.outcomes(output)
        with self.assertRaises(RuntimeError):
            checks.verify(['x'], {'x': ('FAILED', '')}, {})

    def test_exception_expires_and_cannot_hide_missing_metadata(self):
        policy = {'exceptions': [dict(name='fixture', reason='test only', added='2026-11-14', expires='2026-12-14')]}
        checks.check_expiry(policy, datetime.date(2026, 11, 15))
        for day in [datetime.date(2026, 11, 13), datetime.date(2026, 12, 15)]:
            with self.assertRaises(RuntimeError):
                checks.check_expiry(policy, day)
        with self.assertRaises(RuntimeError):
            checks.check_expiry({'exceptions': [dict(name='missing reason')]})

    def test_licence_exception_needs_a_dated_decision_per_crate(self):
        plan = {'exceptions': [dict(name='decision', reason='owner', added='2026-11-15',
                                    expires='2027-05-15', scope='licence', crates=['lib-a'],
                                    licences=['MPL-2.0'])]}
        allowed = {'licenses': {'exceptions': [{'name': 'lib-a', 'allow': ['MPL-2.0']}]}}
        checks.check_licence_exceptions(allowed, plan)
        checks.check_licence_exceptions({'licenses': {}}, plan)
        for policy in [{'licenses': {'exceptions': [{'name': 'lib-b', 'allow': ['MPL-2.0']}]}},
                       {'licenses': {'exceptions': [{'name': 'lib-a', 'allow': ['GPL-3.0-only']}]}},
                       {'licenses': {'exceptions': [{'name': 'lib-a', 'allow': ['MPL-2.0', 'GPL-3.0-only']}]}}]:
            with self.assertRaises(RuntimeError):
                checks.check_licence_exceptions(policy, plan)
        with self.assertRaises(RuntimeError):
            checks.check_licence_exceptions(allowed, {'exceptions': []})


if __name__ == '__main__':
    unittest.main()
