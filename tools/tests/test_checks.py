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

spec = importlib.util.spec_from_file_location('checks', Path(__file__).parents[1] / 'checks.py')
checks = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checks)


class Accounting(unittest.TestCase):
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


class AdvisoryPaths(unittest.TestCase):
    def graph(self):
        return {
            'workspace_members': ['ours'],
            'packages': [dict(id=i, name=n, version=v) for i, n, v in [
                ('ours', 'fixture-app', '1.0.0'), ('parent', 'external-parent', '2.0.0'),
                ('middle', 'external-middle', '3.0.0'), ('leaf', 'external-leaf', '4.0.0')]],
            'resolve': {'nodes': [
                dict(id='ours', deps=[dict(name='renamed', pkg='parent', dep_kinds=[])]),
                dict(id='parent', deps=[dict(name='middle', pkg='middle', dep_kinds=[])]),
                dict(id='middle', deps=[dict(name='leaf', pkg='leaf', dep_kinds=[])]),
                dict(id='leaf', deps=[])]}}

    def plan(self):
        return {'exceptions': [dict(name='RUSTSEC-fixture', scope='advisory',
            crates=['external-leaf'], dependency_paths=[[
                'external-parent@2.0.0', 'external-middle@3.0.0', 'external-leaf@4.0.0']])]}

    def test_only_reviewed_versioned_external_paths_pass(self):
        checks.check_advisory_paths(self.plan(), self.graph())
        for index in [1, 2, 3]:
            graph = self.graph()
            graph['packages'][index]['version'] = '9.0.0'
            with self.assertRaisesRegex(RuntimeError, 'unapproved advisory path'):
                checks.check_advisory_paths(self.plan(), graph)
        graph = self.graph()
        graph['resolve']['nodes'][1]['deps'].append(dict(name='shortcut', pkg='leaf'))
        with self.assertRaisesRegex(RuntimeError, 'unapproved advisory path'):
            checks.check_advisory_paths(self.plan(), graph)

    def test_workspace_alias_normal_build_and_dev_edges_cannot_use_an_exception(self):
        for package in ['leaf', 'middle']:
            for kind in [None, 'build', 'dev']:
                graph = self.graph()
                graph['resolve']['nodes'][0]['deps'].append(dict(name='harmless-alias', pkg=package,
                    dep_kinds=[dict(kind=kind, target='cfg(target_os = "fixture")')]))
                with self.assertRaisesRegex(RuntimeError, 'direct workspace advisory path'):
                    checks.check_advisory_paths(self.plan(), graph)
        graph = self.graph()
        graph['workspace_members'].append('parent')
        with self.assertRaisesRegex(RuntimeError, 'direct workspace advisory path'):
            checks.check_advisory_paths(self.plan(), graph)

    def test_missing_graph_or_invalid_path_scope_fails_closed(self):
        for metadata in [{}, dict(self.graph(), resolve=None),
                         dict(self.graph(), workspace_members=[]),
                         dict(self.graph(), resolve={'nodes': []})]:
            with self.assertRaises(RuntimeError):
                checks.check_advisory_paths(self.plan(), metadata)
        for paths in [[], [['external-leaf@4.0.0']], [['external-parent', 'external-leaf@4.0.0']],
                      [['external-parent@2.0.0', 'another-leaf@4.0.0']]]:
            plan = self.plan()
            plan['exceptions'][0]['dependency_paths'] = paths
            with self.assertRaises(RuntimeError):
                checks.check_advisory_paths(plan, self.graph())

    def test_removing_the_dependency_needs_no_exception(self):
        graph = self.graph()
        graph['resolve']['nodes'][2]['deps'] = []
        checks.check_advisory_paths(self.plan(), graph)
        checks.check_advisory_paths({}, {})


if __name__ == '__main__':
    unittest.main()
