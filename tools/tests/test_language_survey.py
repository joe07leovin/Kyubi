"""Validate the language survey against ONT-001 and the published coverage table."""
import json
from collections import Counter
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
RESEARCH = ROOT / "docs/research"


class LanguageSurvey(unittest.TestCase):
    def test_match_inventory_and_coverage(self):
        ontology = json.loads((ROOT / "ontology/ont-001.json").read_bytes())
        axes = ("equipment_classes", "signal_properties", "units")
        terms = {axis: {row.get("name", row.get("code")) for row in ontology[axis]}
                 for axis in axes}
        inventory = json.loads((RESEARCH / "language-source-matches.json").read_bytes())
        report = (RESEARCH / "language-sources.md").read_text(encoding="utf-8")
        source_names = [line.split("|")[1].strip() for line in report.splitlines()
                        if line.startswith("|")]
        languages = {"de": "German", "pt": "Portuguese"}
        totals = Counter()
        seen = set()
        for row in inventory:
            language, axis, term = row["language"], row["axis"], row["term"]
            with self.subTest(language=language, axis=axis, term=term):
                self.assertIn(language, languages)
                self.assertIn(term, terms[axis])
                key = (language, axis, term)
                self.assertNotIn(key, seen)
                seen.add(key)
                self.assertTrue(row["identifier"] or row["name"])
                for sources in (row["identifier"], row["name"]):
                    self.assertIsInstance(sources, dict)
                    for source, refs in sources.items():
                        self.assertTrue(any(source in name for name in source_names), source)
                        self.assertIsInstance(refs, list)
                        self.assertTrue(refs)
                        self.assertTrue(all(isinstance(ref, str) and ref.strip() for ref in refs))
                        self.assertEqual(len(refs), len(set(refs)))
                totals[language, axis, bool(row["identifier"])] += 1
        for language, label in languages.items():
            direct = [totals[language, axis, True] for axis in axes]
            names = [totals[language, axis, False] for axis in axes]
            missing = [len(terms[axis]) - d - n for axis, d, n in zip(axes, direct, names)]
            cells = [" / ".join(map(str, counts)) for counts in (direct, names, missing)]
            self.assertIn("| " + " | ".join([label, *cells]) + " |", report.splitlines())


if __name__ == "__main__":
    unittest.main()
