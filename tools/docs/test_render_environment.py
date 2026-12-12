import re
import unittest

from render_environment import ROOT, PASCAL, from_sources, relocate_links, render, scan_source, split_row


class EnvironmentReferenceTest(unittest.TestCase):
    def test_pipe_inside_a_code_example_is_not_a_column(self):
        self.assertEqual(split_row(r"| `LARP_EXAMPLE` | `l\|r` | unset | description |"),
                         ["`LARP_EXAMPLE`", r"`l\|r`", "unset", "description"])

    def test_links_remain_valid_from_repo_root(self):
        self.assertEqual(
            relocate_links("[guide](controls-and-input.md#s) [tool](../tools/caps-probe/README.md) "
                           "[again](docs/architecture.md) [upstream](https://example.com/x) [here](#a)"),
            "[guide](docs/controls-and-input.md#s) [tool](tools/caps-probe/README.md) "
            "[again](docs/architecture.md) [upstream](https://example.com/x) [here](#a)",
        )

    def test_source_names_and_pascal_shortlist_have_rows(self):
        _, catalog = from_sources()
        self.assertEqual(scan_source() - catalog.keys(), set())
        self.assertEqual(set(PASCAL) - catalog.keys(), set())

    def test_all_registry_rows_have_performance_notes(self):
        groups, catalog = from_sources()
        for row in catalog.values():
            self.assertTrue(row.impact.strip(), row.name)
        rows = [r for rs in groups.values() for r in rs]
        self.assertEqual(len(rows), len(catalog))
        self.assertIn("Either name can enable it.", catalog["DARNER_HDR"].description)

    def test_generated_local_links_resolve(self):
        groups, catalog = from_sources()
        markdown = relocate_links("\n".join(render(groups, catalog)))
        for link in re.findall(r"\]\(([^ )]+)\)", markdown):
            if not link.startswith(("https://", "http://", "#")):
                self.assertTrue((ROOT / link.split("#", 1)[0]).exists(), link)


if __name__ == "__main__":
    unittest.main()
