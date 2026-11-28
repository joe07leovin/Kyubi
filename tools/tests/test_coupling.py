"""Negative controls for the two architecture ratchets, with disposable repositories."""
import copy
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest import mock
SPEC = importlib.util.spec_from_file_location('coupling', Path(__file__).parents[1] / 'coupling.py')
check = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = check
SPEC.loader.exec_module(check)

class Coupling(unittest.TestCase):

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.policy = tomllib.loads((check.ROOT / check.POLICY).read_text(encoding='utf-8'))
        self.policy['vocabulary'] = []
        self.policy['kinds'] = []
        for key in ['format_packs', 'format_profiles', 'schema_packs']:
            self.policy['discovery'][key] = []
        self.write('ontology/sources.json', json.dumps({'FixtureStd': {'licence': 'MIT'}}))
        self.write('connectors/native-example/card.toml', 'title="ExampleBrand"\n[[packages]]\nid="native-examplebrand"\n')
        self.write('crates/core/Cargo.toml', '[package]\nname="core"\nversion="0.1.0"\n')

    def write(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding='utf-8', newline='')

    def scan(self, source, rule='kinds'):
        self.write('crates/core/src/lib.rs', source)
        return check.scan(self.root, self.policy, rule)

    def test_multiline_reversed_view_calls_and_escaped_literals(self):
        hits = self.scan('\nfn compare(f: F, kind: String, sure: String) {\n let a = f.kind.as_str()\n     == r#"metric"#;\n let b = "low" != sure;\n let c = (kind == "\\u{6d}achine");\n let d = f.how.eq_ignore_ascii_case("reader");\n}\n')
        self.assertEqual([h['value'] for h in hits], ['low', 'machine', 'metric', 'reader'])

    def test_matches_and_match_patterns_are_guarded(self):
        hits = self.scan('fn f(x:X){ matches!(x.kind.as_str(), "one" | "two"); match x.sure.as_str() { "low" => 0, _=>1 }; }')
        self.assertEqual([h['value'] for h in hits], ['low', 'one', 'two'])

    def test_bracket_looking_literals_are_not_parser_delimiters(self):
        source = 'fn f(){let x="(";let y=")";let z="match";if kind=="("{} if kind=="word"{}}'
        self.assertEqual([h['value'] for h in self.scan(source)], ['word'])

    def test_typed_enum_match_guards_are_not_literal_kind_patterns(self):
        source = 'fn f(x:X){match x.kind { K::Boolean if value=="true" => "On", K::Context{reason} if reason.contains("required")=>"Missing",_=>"Other"};}'
        self.assertEqual(self.scan(source), [])

    def test_non_discriminators_typed_enums_and_labels_are_not_word_comparisons(self):
        self.assertEqual(self.scan('fn f(x:X){let kind="label";let a=x.kind==Kind::Number;let b=x.other=="literal";println!("kind == example");}'), [])

    def test_comments_test_items_and_production_after_tests(self):
        source = '\n// FixtureStd kind == "bad"\n/* nested /* ExampleBrand */ comment */\n#[cfg(test)] mod checks { fn x(){ if kind=="bad"{} } }\n#[cfg(test)] fn only_test(){ let x=ExampleBrand; }\n#[test] fn test_function(){if kind=="bad"{}}\nfn real(){let name="ExampleBrand"; if x.kind=="real"{}}\n'
        self.assertEqual([h['value'] for h in self.scan(source)], ['real'])
        found = self.scan(source, 'vocabulary')
        self.assertEqual(len(found), 1)
        self.assertIn('examplebrand:string:ExampleBrand', found[0]['value'])

    def test_cfg_test_fields_do_not_consume_production_braces(self):
        source = 'struct S { x:usize, #[cfg(test)] done: Option<Result<X,Y>>, }\nimpl S {fn make()->Self{Self{x:0, #[cfg(test)] done:None,}} fn run(){if kind=="read"{}}}'
        self.assertEqual([h['value'] for h in self.scan(source)], ['read'])

    def test_rust_raw_strings_characters_lifetimes_and_unicode_stay_inert(self):
        source = 'fn f<\'a>(x:&\'a str){ let a=\'"\';let b=r###"/* ExampleBrand */"###;let c="\\u{46}ixtureStd";let d="é\\n"; }'
        found = self.scan(source, 'vocabulary')
        self.assertEqual(len(found), 2)
        self.assertIn('fixturestd:string:FixtureStd', [h['value'] for h in found])

    def test_vocabulary_comes_from_new_package_and_new_seed(self):
        source = 'fn f(){let x=BrandNew;let y=NewStandard;}'
        self.assertEqual(self.scan(source, 'vocabulary'), [])
        self.write('connectors/new/card.toml', 'title="BrandNew"\n')
        self.write('ontology/sources.json', json.dumps({'NewStandard': {'licence': 'MIT'}}))
        self.assertEqual(len(self.scan(source, 'vocabulary')), 2)

    def test_product_case_is_not_split_into_single_letter_exclusions(self):
        self.write('connectors/one/card.toml', 'title="eMaint"\n')
        self.assertEqual(self.scan('fn f(){let e=0;}', 'vocabulary'), [])
        self.assertEqual(len(self.scan('fn f(){let product="eMaint";}', 'vocabulary')), 1)

    def test_result_kind_suffix_is_guarded(self):
        found = self.scan('fn f(){if plan.result_kind=="value"{} if f.other_kind.as_str()=="event"{}}')
        self.assertEqual([h['value'] for h in found], ['event', 'value'])

    def test_external_test_support_modules_are_not_production(self):
        self.write('crates/core/src/fixture.rs', 'fn f(){if kind=="fixture"{} let x="ExampleBrand";}')
        source = '#[cfg(any(test,feature="test-support"))] mod fixture; fn normal(){if kind=="real"{}}'
        self.assertEqual([h['value'] for h in self.scan(source)], ['real'])
        self.assertEqual(self.scan(source, 'vocabulary'), [])
        self.write('crates/core/src/fixture.rs', 'fn f(){if kind=="active"{}}')
        self.assertEqual([h['value'] for h in self.scan('mod fixture;')], ['active'])

    def test_unknown_platform_cfg_is_scanned_but_negated_test_cfg_is_live(self):
        source = '#[cfg(windows)] fn w(){if kind=="windows"{}} #[cfg(not(test))] fn p(){if kind=="production"{}}'
        self.assertEqual([h['value'] for h in self.scan(source)], ['production', 'windows'])

    def test_declared_module_paths_follow_the_containing_file_and_inline_scope(self):
        self.write('crates/core/src/outer.rs', '#[path="neighbor.rs"] mod selected; mod nested { #[path="child.rs"] mod selected; }')
        self.write('crates/core/src/neighbor.rs', 'fn f(){if kind=="neighbor"{}}')
        self.write('crates/core/src/outer/nested/child.rs', 'fn f(){if kind=="child"{}}')
        self.assertEqual(sorted((h['value'] for h in self.scan('mod outer;'))), ['child', 'neighbor'])

    def test_declared_module_cannot_read_outside_the_workspace(self):
        with self.assertRaisesRegex(ValueError, 'escapes the workspace'):
            self.scan('#[path="../../../../outside.rs"] mod outside;')

    def test_workspace_parent_alias_keeps_modules_inside_the_canonical_root(self):
        self.write('crates/core/src/lib.rs', 'mod selected;')
        self.write('crates/core/src/selected.rs', 'fn f(){if kind=="word"{}}')
        # Model a platform temporary-directory alias without requiring symlink privileges.
        with tempfile.TemporaryDirectory() as name:
            alias = Path(name)
            for relative in ('crates/core/Cargo.toml', 'crates/core/src/lib.rs', 'crates/core/src/selected.rs'):
                file = alias / relative
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((self.root / relative).read_bytes())
            resolve = Path.resolve

            def through_alias(path, *args, **kwargs):
                if path.is_relative_to(alias):
                    path = self.root / path.relative_to(alias)
                return resolve(path, *args, **kwargs)

            with mock.patch.object(Path, 'resolve', through_alias):
                files = check.production_files(alias / 'crates/core/Cargo.toml')
                hits = check.scan(alias, self.policy, 'kinds')
            self.assertEqual([path for path, _ in files], [
                (self.root / 'crates/core/src/lib.rs').resolve(),
                (self.root / 'crates/core/src/selected.rs').resolve(),
            ])
            self.assertIn('word', [token.value for _, tokens in files for token in tokens])
            self.assertEqual([(hit['path'], hit['value']) for hit in hits], [('crates/core/src/selected.rs', 'word')])

    def test_declared_module_symlink_cannot_read_outside_the_workspace(self):
        self.write('crates/core/src/lib.rs', 'mod selected;')
        self.write('crates/core/src/selected.rs', 'fn f(){}')
        selected = (self.root / 'crates/core/src/selected.rs').resolve()
        outside = self.root.resolve().parent / 'outside.rs'
        resolve = Path.resolve

        def escaped(path, *args, **kwargs):
            result = resolve(path, *args, **kwargs)
            return outside if result == selected else result

        with mock.patch.object(Path, 'resolve', escaped):
            with self.assertRaisesRegex(ValueError, 'symlink escapes the workspace'):
                check.production_files(self.root / 'crates/core/Cargo.toml')

    def test_package_names_are_not_restricted_to_english_characters(self):
        self.write('connectors/unicode/card.toml', 'title="新品牌"\n')
        self.assertEqual(len(self.scan('fn f(){let x="新品牌";}', 'vocabulary')), 1)

    def test_malformed_metadata_cannot_exclude_a_generic_crate(self):
        for declaration in ['package="true"','family=false','family=""']:
            with self.subTest(declaration=declaration):
                self.write('crates/core/Cargo.toml', '[package]\nname="core"\nversion="0.1.0"\n[package.metadata.kyubi]\n'+declaration+'\n')
                with self.assertRaises(ValueError):
                    self.scan('fn f(){let product="ExampleBrand";}','vocabulary')

    def test_protocol_packages_are_not_classed_as_generic(self):
        self.write('crates/core/Cargo.toml', '[package]\nname="core"\nversion="0.1.0"\n[package.metadata.kyubi]\nfamily="fixture"\n')
        self.assertEqual(self.scan('fn f(){let name="ExampleBrand";}', 'vocabulary'), [])

    def test_new_place_and_duplicate_occurrence_are_refused(self):
        actual = self.scan('fn f(){if kind=="before"{}}')
        allowed = [dict(actual[0], reason='Verified legacy discriminator awaiting typed data.')]
        self.assertEqual(check.violations(actual, allowed), [])
        self.assertEqual(len(check.violations(self.scan('fn f(){if kind=="before"{} if kind=="before"{}}'), allowed)), 1)
        self.assertEqual(len(check.violations(self.scan('fn other(){if kind=="before"{}}'), allowed)), 1)

    def test_removed_code_must_also_remove_its_exception(self):
        actual = self.scan('fn f(){if kind=="before"{}}')
        allowed = [dict(actual[0], reason='Verified existing discriminator.')]
        self.assertEqual(check.stale_exceptions(actual, allowed), [])
        self.assertEqual(check.stale_exceptions([], allowed), allowed)
        with self.assertRaises(ValueError):
            check.violations(actual, [dict(allowed[0], count=True)])

    def test_exceptions_require_specific_reasons_and_unique_places(self):
        hit = self.scan('fn f(){if kind=="before"{}}')[0]
        with self.assertRaises(ValueError):
            check.violations([hit], [hit])
        allowed = dict(hit, reason='Reviewed literal.')
        with self.assertRaises(ValueError):
            check.violations([hit], [allowed, allowed])

    def test_ratchet_only_shrinks_and_cannot_reintroduce_a_removed_place(self):
        hit = dict(self.scan('fn f(){if kind=="before"{}}')[0], reason='Verified legacy branch.')
        old = copy.deepcopy(self.policy)
        old['kinds'] = [hit]
        check.ratchet(self.policy, old)
        with self.assertRaises(ValueError):
            check.ratchet(old, self.policy)
        changed = copy.deepcopy(old)
        changed['kinds'][0]['count'] += 1
        with self.assertRaises(ValueError):
            check.ratchet(changed, old)
        changed = copy.deepcopy(old)
        changed['mechanisms']['newbrand'] = 'not permitted'
        with self.assertRaises(ValueError):
            check.ratchet(changed, old)

    def test_git_ratchet_also_sees_an_expansion_after_commit(self):
        subprocess.run(['git', 'init', '-q'], cwd=self.root, check=True)
        text = '[discovery]\n[mechanisms]\n'
        self.write(check.POLICY, text)

        def commit():
            subprocess.run(['git', 'add', '--', check.POLICY], cwd=self.root, check=True)
            subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'fixture'], cwd=self.root, check=True)
        commit()
        self.write(check.POLICY, text + '\n[[kinds]]\npath="a"\nowner="b"\nvalue="word"\ncount=1\nreason="forbidden expansion"\n')
        previous = check.prior_policy(self.root)
        self.assertEqual(previous, tomllib.loads(text))
        commit()
        previous = check.prior_policy(self.root)
        with self.assertRaises(ValueError):
            check.ratchet(tomllib.loads((self.root / check.POLICY).read_text(encoding="utf-8")), previous)

    def test_shallow_history_cannot_disable_the_exception_ratchet(self):
        from unittest.mock import patch
        result = subprocess.CompletedProcess([], 0, stdout='true\n', stderr='')
        with patch.object(check.subprocess, 'run', return_value=result):
            with self.assertRaisesRegex(ValueError, 'full policy history'):
                check.prior_policy(self.root)

    def test_reviewed_relocation_moves_only_the_exact_existing_occurrence_budget(self):
        hit = dict(self.scan('fn before(){if kind=="word"{}}')[0], reason='Existing fixture coupling.')
        old = copy.deepcopy(self.policy)
        old['kinds'] = [hit]
        new = copy.deepcopy(old)
        new['kinds'][0]['owner'] = 'after'
        move = dict(rule='kinds', path=hit['path'], from_owner='before', to_owner='after', value='word', count=1)
        with self.assertRaises(ValueError):
            check.ratchet(new, old)
        check.ratchet(new, old, [move])
        for change in [dict(owner='another'), dict(value='new-word'), dict(count=2)]:
            bad = copy.deepcopy(new)
            bad['kinds'][0].update(change)
            with self.assertRaises(ValueError):
                check.ratchet(bad, old, [move])
        with self.assertRaises(ValueError):
            check.ratchet(new, self.policy, [move])

    def test_reviewed_receipt_cannot_be_edited_even_after_commit_or_deleted(self):
        subprocess.run(['git', 'init', '-q'], cwd=self.root, check=True)
        subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '--allow-empty', '-qm', 'fixture root'], cwd=self.root, check=True)
        path = Path(check.POLICY).with_name('coupling-moves.toml').as_posix()
        text = '[[moves]]\nrule="kinds"\npath="a"\nfrom_owner="before"\nto_owner="after"\nvalue="word"\ncount=1\nreason="Reviewed fixture move"\ndecision="Fixture review"\n'
        self.write(path, text)
        self.assertEqual(len(check.reviewed_moves(self.root)), 1)
        def commit():
            subprocess.run(['git', 'add', '--', path], cwd=self.root, check=True)
            subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'reviewed receipt fixture'], cwd=self.root, check=True)
        commit()
        self.write(path, text.replace('count=1', 'count=2'))
        with self.assertRaisesRegex(ValueError, 'immutable'):
            check.reviewed_moves(self.root)
        commit()
        with self.assertRaisesRegex(ValueError, 'immutable'):
            check.reviewed_moves(self.root)
        (self.root / path).unlink()
        with self.assertRaisesRegex(ValueError, 'removed'):
            check.reviewed_moves(self.root)

    def test_malformed_or_ambiguous_reviewed_receipts_are_explicitly_refused(self):
        from unittest.mock import patch
        path = Path(check.POLICY).with_name('coupling-moves.toml').as_posix()
        valid = '[[moves]]\nrule="kinds"\npath="a"\nfrom_owner="before"\nto_owner="after"\nvalue="word"\ncount=1\nreason="Reviewed fixture move"\ndecision="Fixture review"\n'
        for text in ['moves=[true]', 'moves="all"', valid + 'unknown=true\n',
                     valid.replace('count=1', 'count=true'), valid + valid]:
            self.write(path, text)
            with self.subTest(text=text), patch.object(check, 'policy_history', return_value=[]), self.assertRaises(ValueError):
                check.reviewed_moves(self.root)

    def test_malformed_source_fails_closed(self):
        for source in ['fn f(){', 'fn f(){let a="unterminated;}', '/* unterminated']:
            with self.subTest(source=source), self.assertRaises(ValueError):
                self.scan(source)

    def test_line_endings_preserve_identity_and_counts(self):
        source = 'fn f(){\nif kind=="before"{}\n}\n'
        self.assertEqual(self.scan(source), self.scan(source.replace('\n', '\r\n')))

    def test_large_input_accounts_for_every_comparison(self):
        count = 5000
        hits = self.scan('fn f(){' + 'if kind=="before"{}\n' * count + '}')
        self.assertEqual(sum((h['count'] for h in hits)), count)
        self.assertEqual(len(hits), 1)
        self.assertEqual(len(check.violations(hits, [dict(hits[0], count=count - 1, reason='Fixture count boundary.')])), 1)
if __name__ == '__main__':
    unittest.main()
