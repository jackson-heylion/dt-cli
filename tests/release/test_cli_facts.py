"""Compatibility checks preserve independently versioned business Skills."""
import pathlib
import json
import runpy
import tempfile
import unittest

CHECK = runpy.run_path(str(pathlib.Path(__file__).resolve().parents[2] / 'scripts/check_cli_facts.py'))


class CliFactsTest(unittest.TestCase):
    def test_existing_business_skill_accepts_a_compatible_patch_cli(self):
        self.assertTrue(CHECK['compatible_minimum']('0.8.0', '0.8.1'))
        self.assertTrue(CHECK['compatible_minimum']('0.8.1', '0.8.1'))

    def test_retired_root_contract_and_future_minimum_are_rejected(self):
        self.assertFalse(CHECK['compatible_minimum']('0.7.1', '0.8.1'))
        self.assertFalse(CHECK['compatible_minimum']('0.8.2', '0.8.1'))
        self.assertFalse(CHECK['compatible_minimum']('0.8.1', '0.8.0'))

    def test_non_concrete_or_malformed_versions_are_rejected(self):
        for value in ['latest', '0.8', '0.08.1', None]:
            with self.assertRaises(ValueError):
                CHECK['compatible_minimum'](value, '0.8.1')

    def test_ticket_status_and_local_dependencies_are_checked(self):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            first = root / '01-read.md'
            first.write_text('Status: resolved', encoding='utf-8')
            second = root / '02-follow-up.md'
            second.write_text('Status: claimed\nBlocked by: 01', encoding='utf-8')
            self.assertEqual(CHECK['check_tickets'](root), [])
            second.write_text('Status: unknown\nBlocked by: 03', encoding='utf-8')
            self.assertEqual(len(CHECK['check_tickets'](root)), 2)

    def test_batch_commands_check_required_flags_conflicts_and_retired_prefix(self):
        commands = {'dt-cli call': [{'name': '--profile', 'required': True},
                                    {'name': '--alias', 'conflicts': ['--operation']},
                                    {'name': '--operation'}]}
        args = [['call', '--profile', 'work'], ['platform', 'call'],
                ['call'], ['call', '--profile', 'work', '--alias', 'a', '--operation', 'b']]
        calls = [{'cli': True, 'argv': ['launcher', *row]} for row in args]
        with tempfile.TemporaryDirectory() as folder:
            doc = pathlib.Path(folder) / 'example.md'
            fence = chr(96) * 3
            doc.write_text(f"{fence}json\n" + json.dumps({'calls': calls}) + f"\n{fence}\n")
            self.assertEqual(len(CHECK['check_examples'](doc, commands)), 3)

    def test_shell_examples_validate_options_without_treating_values_as_options(self):
        fence = chr(96) * 3
        with tempfile.TemporaryDirectory() as folder:
            doc = pathlib.Path(folder) / 'example.md'
            doc.write_text(
                f"{fence}sh\ndt-cli call --profile work --input-file '<文本 --flag>'\n"
                f"dt-cli call --bad-flag case\n{fence}\n"
                f"{fence}text\ndt-cli retired --ignore-me\n{fence}\n",
                encoding='utf-8')
            commands = {'dt-cli call': [{'name': '--profile'}, {'name': '--input-file'}]}
            problems = CHECK['check_examples'](doc, commands)
            self.assertEqual(len(problems), 1)
            self.assertIn('--bad-flag', problems[0])


if __name__ == '__main__':
    unittest.main()
