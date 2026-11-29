"""Run with the pinned build-only dependencies in requirements.txt."""
import hashlib
import json
import subprocess
import tomllib
import unittest
from unittest.mock import patch

import import_seed as imp


class ImportTests(unittest.TestCase):
    def test_permanent_ids_are_in_range_unique_and_cover_legacy_names(self):
        words = {"units": {"example": 1}}
        block = {"dictionary": "sample", "first": 1, "last": 9, "entries": words}
        self.assertEqual(imp.dictionary_allocations([block], "sample", words), words)
        for invalid in (True, 0, 10, -1, "1"):
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "outside"):
                imp.dictionary_allocations([{**block, "entries": {"units": {"example": invalid}}}],
                                           "sample", words)
        with self.assertRaisesRegex(ValueError, "duplicate concept ID"):
            imp.dictionary_allocations([{**block, "entries": {"units": {"a": 1, "b": 1}}}],
                                       "sample", words)
        with self.assertRaisesRegex(ValueError, "overlapping ID range"):
            imp.dictionary_allocations([block, {**block, "dictionary": "other"}], "sample", words)
        with self.assertRaisesRegex(ValueError, "disagrees"):
            imp.dictionary_allocations([block], "sample", {"units": {"new"}})

    def test_retired_site_ids_have_a_single_live_replacement(self):
        site = {"dictionary": "site", "first": 20, "last": 29, "entries": {},
                "retired": [{"id": 21, "replaced_by": 2}]}
        core = {"dictionary": "core", "first": 1, "last": 9, "entries": {"units": {"a": 2}},
                "promotions": [{"id": 2, "promoted_from": 21}]}
        self.assertEqual(imp.dictionary_allocations([site, core], "core", core["entries"]),
                         core["entries"])
        for change, reason in (({"retired": [{"id": 21, "replaced_by": 21}]}, "must be live"),
                               ({"entries": {"units": {"b": 21}}}, "still live")):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, reason):
                imp.dictionary_allocations([{**site, **change}, core], "core", core["entries"])
        with self.assertRaisesRegex(ValueError, "missing promotion"):
            imp.dictionary_allocations([site, {**core, "promotions": []}], "core", core["entries"])

    def test_published_allocations_keep_their_identity(self):
        path = "ontology/id-ranges.toml"
        old = tomllib.loads(subprocess.check_output(["git", "show", "origin/main:" + path],
                                                    cwd=imp.ROOT).decode("utf-8"))
        current = tomllib.loads((imp.ROOT / path).read_text(encoding="utf-8"))
        imp.check_registry_history(old["packs"], current["packs"])

    def test_history_refuses_reassignment_and_lost_retirements(self):
        original = {"dictionary": "site", "first": 1, "last": 9, "entries": {"units": {"a": 1}}}
        renamed = {**original, "entries": {"units": {"b": 1}}}
        with self.assertRaisesRegex(ValueError, "lost or reassigned"):
            imp.check_registry_history([original], [renamed])
        retired = {**original, "entries": {"units": {"b": 2}}, "retired": [{"id": 1, "replaced_by": 2}]}
        imp.check_registry_history([original], [retired])
        with self.assertRaisesRegex(ValueError, "changed retirement"):
            imp.check_registry_history([retired], [{**retired, "retired": []}])

    def test_base_language_preserves_every_id_synonym_and_source(self):
        seed = json.loads((imp.ROOT / imp.SEED).read_bytes())
        tag = imp.POLICY["base_language"]
        language = tomllib.loads((imp.ROOT / f"context/dictionary/languages/{tag}.toml").read_text(encoding="utf8"))
        self.assertEqual((language["language"], language["dictionary"]), (tag, seed["id"]))
        core = tomllib.loads((imp.ROOT / imp.PACK).read_text(encoding="utf8"))
        self.assertEqual(core["base_language"], tag)
        for group in ("equipment_classes", "signal_properties"):
            self.assertFalse(any("synonyms" in row for row in core[group]))
        labels = {}
        for group in ("equipment_classes", "signal_properties", "units"):
            entries = {row["id"]: row for row in language[group]}
            self.assertEqual(len(entries), len(language[group]))
            self.assertEqual(set(entries), {row["id"] for row in seed[group]})
            for row in seed[group]:
                entry = entries[row["id"]]
                self.assertEqual(entry.get("synonyms", []), row.get("synonyms", []))
                self.assertEqual(entry["provenance"], row["provenance"])
                if group == "units":
                    self.assertEqual(entry["display"], row["display"])
                else:
                    self.assertTrue(entry["label"].strip())
                    labels[row["name"]] = entry["label"]
        self.assertEqual(labels["centrifugal-pump"], "Centrifugal pump")
        self.assertEqual(labels["process-instrumentation-function"], "Instrument")
        self.assertEqual(labels["ph"], "pH")

    def test_regeneration_matches_both_shipped_files_twice(self):
        first = imp.outputs()
        self.assertEqual(first, imp.outputs())
        for filename, text in first.items():
            self.assertEqual(text.encode(), (imp.ROOT / filename).read_bytes())

    def test_kyubi_core_vocabulary_is_kept_with_its_provenance_and_adds_no_rule(self):
        doc, _ = imp.assemble()
        rows = {r["name"]: r for g in ("equipment_classes", "signal_properties") for r in doc[g]}
        for name in ("transmitter", "controller", "switch", "command", "load", "value",
                     "output", "mode"):
            row = rows[name]
            self.assertIn("Kyubi core vocabulary", {p["source"] for p in row["provenance"]}, name)
            self.assertEqual(
                [p["licence"] for p in row["provenance"] if p["source"] == "Kyubi core vocabulary"], ["none"])
            # The addition itself brings no rule: any rule on the word is a draft that names the
            # standard it came from (a standard may have the same word, as with transmitter).
            drafts = {(r["field"], r["target"]) for r in row.get("draft_rules", [])}
            for rule in row.get("draft_rules", []):
                self.assertNotEqual(rule["provenance"]["source"], "Kyubi core vocabulary", name)
            for field in ("parent", "parts", "must_have", "can_have", "cannot_have"):
                held = [row[field]] if field == "parent" and field in row else row.get(field, [])
                self.assertTrue(all((field, target) in drafts for target in held), name)
        self.assertEqual(rows["transmitter"]["description"],
                         "An instrument that measures one quantity and sends it as a signal.")
        # A generic word says what sort of signal, not what it measures.
        self.assertTrue(rows["value"].get("generic"))
        self.assertNotIn("generic", rows["load"])
        # status is a state (a synonym, not a second word); setpoint is a sort, not a measure.
        self.assertNotIn("status", rows)
        self.assertIn("status", rows["state"]["synonyms"])
        self.assertNotIn("setpoint", rows)
        # current is the existing electric-current, not a second word.
        self.assertNotIn("current", rows)
        self.assertIn("electric-current", rows)

    def test_a_standard_in_several_modules_is_read_from_its_own_declarations(self):
        # A made-up standard: nothing about it is known to the importer but the policy's words
        # for "package", "class" and "part". Its paths come from the aliases it declares.
        config = {"packages": ["BOX", "WHOLE"], "package_name": "label", "classes": ["KIND"],
                  "parents": "above", "parts": ["HOLDS"], "part_type": "of"}
        files = {
            "one": "\n".join(["R = WHOLE(label='Works')", "B = R.Base = BOX()", "B.Thing = KIND(above=[])",
                              "B.Part = KIND(above=[B.Thing])"]).encode(),
            "two": "\n".join(["R = WHOLE(label='Works')", "B = R.Base", "L = R.Lines = BOX()",
                              "L.Run = KIND(above=[B.Thing, Other.Thing])", "L.Run.Ends = HOLDS(of=B.Part)",
                              "L.Run.Size = HOLDS(of=Sizes.Length)"]).encode(),
            "bad": "\n".join(["import os", "os.system('x')", "B = R.Base = BOX()"]).encode(),
        }
        with patch.object(imp, "fetch", lambda entry: files[entry]), patch.dict(imp.SOURCES, {k: k for k in files}):
            one, _ = imp.syntax_model("one", config)
            two, parts = imp.syntax_model("two", config)
            # The upstream text is never executed.
            self.assertEqual(imp.syntax_model("bad", config), ({}, []))
        self.assertEqual(one, {"Works.Base.Thing": [], "Works.Base.Part": ["Works.Base.Thing"]})
        # A parent in another module is named by that module's path; an unknown one is left out.
        self.assertEqual(two, {"Works.Lines.Run": ["Works.Base.Thing"]})
        self.assertEqual(parts, [("Works.Lines.Run", "Works.Base.Part", "Works.Lines.Run.Ends")])

    def test_changed_or_excessive_download_refused(self):
        data = b"verified release"
        lock = {"sha256": hashlib.sha256(data).hexdigest()}
        self.assertEqual(imp.checked(data, lock), data)
        with self.assertRaisesRegex(ValueError, "digest"):
            imp.checked(data + b"!", lock)
        with patch.dict(imp.LIMIT, bytes=4), self.assertRaisesRegex(ValueError, "byte limit"):
            imp.checked(data, lock)

    def test_hierarchy_budgets_and_cycle(self):
        with self.assertRaisesRegex(ValueError, "cyclic"):
            imp.hierarchy({"a": {"parent": "b"}, "b": {"parent": "a"}})
        with patch.dict(imp.LIMIT, entries=1), self.assertRaisesRegex(ValueError, "entry limit"):
            imp.hierarchy({"a": {}, "b": {}})
        with patch.dict(imp.LIMIT, depth=2), self.assertRaisesRegex(ValueError, "depth limit"):
            imp.hierarchy({"a": {"parent": "b"}, "b": {"parent": "c"}, "c": {}})
        with self.assertRaisesRegex(ValueError, "unknown parent"):
            imp.hierarchy({"a": {"parent": "missing"}})

    def test_bad_unit_fails_at_import(self):
        original = imp.fetch
        def malicious(entry):
            if entry == imp.SOURCES["units"]:
                return b'@prefix q: <http://qudt.org/schema/qudt/> . <http://qudt.org/vocab/unit/A> a q:Unit ; q:symbol "" .'
            return original(entry)
        with patch.object(imp, "fetch", malicious), self.assertRaisesRegex(ValueError, "invalid word or unit"):
            imp.qudt(imp.Seed())

    def test_xml_entity_refused_before_parsing(self):
        with patch.object(imp, "fetch", return_value=b'<!DOCTYPE x [<!ENTITY e "x">]>'):
            with self.assertRaisesRegex(ValueError, "declarations refused"):
                imp.nodeset(imp.Seed(), "Pumps")


if __name__ == "__main__":
    unittest.main()
