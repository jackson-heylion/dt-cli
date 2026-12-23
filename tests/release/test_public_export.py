"""Public export reads a fixed commit, excludes internal records, and preserves existing destinations."""
import importlib.util
import json
import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = pathlib.Path(__file__).resolve().parents[2] / 'scripts/release/export_public.py'
SPEC = importlib.util.spec_from_file_location('public_export', SCRIPT)
EXPORT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(EXPORT)


class PublicExportTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = pathlib.Path(self.temporary.name) / 'source'
        self.root.mkdir()
        self.output = self.root.parent / 'public'
        self.git('init', '-q')
        for path, body in {'src/main.rs': 'committed source\n',
                           'docs/public/README.md': 'public guide\n',
                           'docs/acceptance/internal.md': 'private acceptance\n',
                           '.scratch/task/spec.md': 'internal plan\n'}.items():
            destination = self.root / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text(body, encoding='utf-8')
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True)

    def export(self):
        with patch.object(EXPORT, 'ROOT', self.root):
            EXPORT.export(self.commit, self.output)

    def test_export_uses_commit_and_excludes_internal_records_and_history(self):
        (self.root / 'src/main.rs').write_text('uncommitted material\n')
        self.export()
        self.assertEqual((self.output / 'src/main.rs').read_text(), 'committed source\n')
        self.assertEqual((self.output / 'README.md').read_text(), 'public guide\n')
        self.assertFalse((self.output / 'docs').exists())
        self.assertFalse((self.output / '.scratch').exists())
        self.assertFalse((self.output / '.git').exists())
        manifest = json.loads((self.output / 'source-export.json').read_text())
        self.assertEqual(manifest['sourceCommit'], self.commit)
        self.assertEqual(set(manifest['files']), {'README.md', 'src/main.rs'})

    def test_internal_five_repo_acceptance_is_excluded_but_public_tests_remain(self):
        for path in ('tests/platform_multi_role_e2e/README.md',
                     'tests/platform_multi_role_e2e/browser.py',
                     'scripts/governed-stg-acceptance.sh',
                     '.github/workflows/internal-platform-contracts.yml',
                     'tests/platform_execution_http.rs', 'Cargo.lock'):
            destination = self.root / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text('fixture content\n')
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                 'commit', '-qm', 'acceptance fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        self.export()
        self.assertFalse((self.output / 'tests/platform_multi_role_e2e').exists())
        self.assertFalse((self.output / 'scripts/governed-stg-acceptance.sh').exists())
        self.assertFalse((self.output / '.github/workflows/internal-platform-contracts.yml').exists())
        self.assertTrue((self.output / 'tests/platform_execution_http.rs').is_file())
        self.assertTrue((self.output / 'Cargo.lock').is_file())

    def test_independent_skill_is_excluded_and_distributed_credentials_are_rejected(self):
        independent = self.root / 'skills/member360-advisor/SKILL.md'
        independent.parent.mkdir(parents=True)
        synthetic = 'member360-brand-0-0.' + 'a' * 64
        independent.write_text(synthetic)
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                 'commit', '-qm', 'local Skill fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        self.export()
        self.assertFalse((self.output / 'skills/member360-advisor').exists())

        self.output = self.root.parent / 'rejected'
        (self.root / 'docs/public/README.md').write_text(synthetic)
        self.git('add', 'docs/public/README.md')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                 'commit', '-qm', 'credential fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        with self.assertRaisesRegex(SystemExit, '疑似凭证') as rejected:
            self.export()
        self.assertNotIn(synthetic, str(rejected.exception))
        self.assertFalse(self.output.exists())

    def test_public_readme_resolves_in_the_export_not_the_private_checkout(self):
        source = self.root / 'docs/public/README.md'
        source.write_text('[private](docs/acceptance/internal.md)')
        self.git('add', 'docs/public/README.md')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                 'commit', '-qm', 'private link fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        with self.assertRaisesRegex(SystemExit, '未分发'):
            self.export()
        self.assertFalse(self.output.exists())
        source.write_text('[source](src/main.rs)')
        self.git('add', 'docs/public/README.md')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                 'commit', '-qm', 'public link fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        self.export()
        self.assertTrue((self.output / 'src/main.rs').is_file())

    def test_existing_checkout_is_not_overwritten(self):
        self.output.mkdir()
        sentinel = self.output / 'existing.txt'
        sentinel.write_text('preserve')
        with self.assertRaises(SystemExit):
            self.export()
        self.assertEqual(sentinel.read_text(), 'preserve')
        self.assertEqual(list(self.output.iterdir()), [sentinel])


if __name__ == '__main__':
    unittest.main()
