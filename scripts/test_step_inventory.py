"""Check the source links used by the crate-local step catalogs."""

from importlib import import_module
import re
import unittest
from unittest.mock import patch


inventory = import_module(f"{__package__}.step-inventory" if __package__ else "step-inventory")


class StepCatalogTests(unittest.TestCase):
    def test_inserting_a_line_preserves_catalog_targets(self):
        def bindings(source):
            files = [("crates/example/tests/runner.rs", source)]
            with patch.object(inventory, "sources", return_value=files):
                return list(inventory.definitions(None, set()).values())

        source = '#[given("a count")]\nfn start() {}\n#[then("the total")]\nfn total() {}\n'
        before = bindings(source)
        after = bindings("\n" + source)
        self.assertEqual([row["line"] for row in before], [1, 3])
        self.assertEqual([row["line"] for row in after], [2, 4])
        for rows in (before, after):
            self.assertEqual([row["catalog_path"] for row in rows], ["../runner.rs"] * 2)

    def test_catalogs_link_to_rust_files_without_line_anchors(self):
        catalogs = list(inventory.ROOT.glob("crates/*/tests/features/step_catalog.md"))
        self.assertTrue(catalogs)
        for catalog in catalogs:
            with self.subTest(catalog=catalog):
                text = catalog.read_text(encoding="utf-8")
                self.assertNotRegex(text, r"\.rs#L\d+")
                rows = re.findall(r"^\| (?:Given|When|Then)\b.*", text, re.M)
                self.assertTrue(rows)
                for row in rows:
                    link = re.search(r"\]\(([^)]+\.rs)\) \|$", row)
                    self.assertIsNotNone(link, row)
                    self.assertTrue((catalog.parent / link[1]).is_file(), link[1])


if __name__ == "__main__":
    unittest.main()
