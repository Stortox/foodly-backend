"""Tests for apply_catalog_changes.py (Foodly-FE #704). Run from the repo root:
    python3 -m unittest resources/data/test_apply_catalog_changes.py
"""
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))
import apply_catalog_changes as acc  # noqa: E402

FIXTURES = ROOT / 'tests' / 'fixtures'


def entry(name, category='gemuese', plural=None, aliases=()):
    return {'name': name, 'plural': plural, 'weightPlural': None if plural is None else False,
            'category': category, 'aliases': list(aliases), 'densityGPerMl': None, 'pieceWeightG': None,
            'unitWeights': [], 'nutritionPer100g': None, 'nutritionSource': None}


CATALOG = [
    entry('Zwiebel', plural='Zwiebeln', aliases=['Speisezwiebel']),
    entry('Karotte', plural='Karotten', aliases=['Möhre']),
    entry('Salz', category='gewuerze'),
]


def changes(**parts):
    return {'version': 1, 'newEntries': [], 'newAliases': [], 'links': [], 'ignored': [], **parts}


class MergeTest(unittest.TestCase):
    def assert_error(self, change_list, fragment):
        with self.assertRaises(acc.ChangeListError) as ctx:
            acc.merge(change_list, CATALOG)
        self.assertIn(fragment, str(ctx.exception))

    def test_unknown_ingredient(self):
        self.assert_error(changes(newAliases=[{'ingredient': 'Gibtsnicht', 'alias': 'X'}]), 'unknown ingredient')
        self.assert_error(changes(links=[{'key': 'x', 'ingredient': 'Gibtsnicht'}]), 'unknown ingredient')

    def test_alias_collisions(self):
        # With a name, a plural or an alias of another entry, case and spaces ignored.
        for alias in ['salz', ' Karotten ', 'MÖHRE']:
            self.assert_error(changes(newAliases=[{'ingredient': 'Zwiebel', 'alias': alias}]), 'already used by')
        # Within the list.
        self.assert_error(changes(newEntries=[{'name': 'Tahin', 'plural': None, 'category': 'saucen_wuerzmittel',
                                               'aliases': ['Sesampaste']}],
                                  newAliases=[{'ingredient': 'Zwiebel', 'alias': 'sesampaste'}]), 'already used by')
        self.assert_error(changes(newEntries=[{'name': 'Speisezwiebel', 'plural': None, 'category': 'gemuese',
                                               'aliases': []}]), 'already used by')
        self.assert_error(changes(newAliases=[{'ingredient': 'Zwiebel', 'alias': 'zwiebeln'}]), 'already a form')

    def test_invalid_category_and_names(self):
        self.assert_error(changes(newEntries=[{'name': 'Tahin', 'plural': None, 'category': 'paste',
                                               'aliases': []}]), 'unknown category')
        self.assert_error(changes(newEntries=[{'name': 'Tahin (hell)', 'plural': None, 'category': 'sonstiges',
                                               'aliases': []}]), 'without parentheses')
        with self.assertRaises(acc.ChangeListError):
            acc.merge({'version': 2}, CATALOG)
        self.assert_error(changes(links=[{'key': 'a', 'ingredient': 'Salz'}, {'key': 'a', 'ingredient': 'Salz'}]),
                          'twice')

    def test_merge_adds_entries_aliases_and_checklist(self):
        merged, checklist = acc.merge(changes(
            newEntries=[{'name': 'Tahin', 'plural': None, 'category': 'gewuerze', 'aliases': ['Tahini']}],
            newAliases=[{'ingredient': 'Zwiebel', 'alias': 'Küchenzwiebel'},
                        {'ingredient': 'Tahin', 'alias': 'Sesampaste'}]), CATALOG)
        names = [e['name'] for e in merged]
        # At the end of its category's block.
        self.assertEqual(names, ['Zwiebel', 'Karotte', 'Salz', 'Tahin'])
        tahin = merged[3]
        self.assertEqual(tahin['aliases'], ['Tahini', 'Sesampaste'])
        self.assertIsNone(tahin['nutritionPer100g'])
        self.assertEqual(list(tahin), list(CATALOG[0]))
        self.assertEqual(merged[0]['aliases'], ['Speisezwiebel', 'Küchenzwiebel'])
        self.assertEqual(CATALOG[0]['aliases'], ['Speisezwiebel'], 'the input stays unchanged')
        self.assertEqual(len(checklist), 1)
        self.assertIn('Tahin', checklist[0])
        self.assertIn('nutritionPer100g', checklist[0])
        # A second merge of the same list fails instead of duplicating.
        with self.assertRaises(acc.ChangeListError):
            acc.merge(changes(newEntries=[{'name': 'Tahin', 'plural': None, 'category': 'gewuerze',
                                           'aliases': []}]), merged)

    def test_cli_merge_writes_catalog_and_prints_todo(self):
        with tempfile.TemporaryDirectory() as tmp:
            catalog = Path(tmp) / 'ingredients.json'
            catalog.write_text(json.dumps(CATALOG, ensure_ascii=False, indent=1), encoding='utf-8')
            listing = Path(tmp) / 'list.json'
            listing.write_text(json.dumps(changes(newEntries=[
                {'name': 'Tahin', 'plural': None, 'category': 'gewuerze', 'aliases': []}])), encoding='utf-8')
            out = io.StringIO()
            with redirect_stdout(out):
                acc.main(['merge', str(listing), '--catalog', str(catalog)])
            self.assertIn('TODO Tahin', out.getvalue())
            self.assertEqual(json.loads(catalog.read_text(encoding='utf-8'))[-1]['name'], 'Tahin')


class MigrationTest(unittest.TestCase):
    def test_fixture_is_up_to_date(self):
        """tests/fixtures/catalog_changes_example.sql is what the script makes of the fixture list; the Rust test
        runs that file, so it must not drift from the generator."""
        sql = acc.migration_sql(acc.load_json(FIXTURES / 'catalog_changes_example.json'),
                                acc.load_json(FIXTURES / 'catalog_changes_example_catalog.json'),
                                '999_catalog_changes_example', 'catalog_changes_example.json')
        self.assertEqual(sql, (FIXTURES / 'catalog_changes_example.sql').read_text(encoding='utf-8'))

    def test_needs_the_finished_catalog(self):
        with self.assertRaises(acc.ChangeListError) as ctx:
            acc.migration_sql(changes(newEntries=[{'name': 'Tahin', 'plural': None, 'category': 'gewuerze',
                                                   'aliases': []}]), CATALOG, '029_x', 'x.json')
        self.assertIn('run merge first', str(ctx.exception))
        with self.assertRaises(acc.ChangeListError):
            acc.migration_sql(changes(), CATALOG, '029_x', 'x.json')


if __name__ == '__main__':
    unittest.main()
