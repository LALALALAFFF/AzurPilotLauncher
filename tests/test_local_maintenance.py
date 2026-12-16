"""Offline integration tests. No live remote or running application is required."""
import importlib.util
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch


class LocalMaintenance(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        src = Path(__file__).resolve().parents[1]
        spec = importlib.util.spec_from_file_location('local_maintenance', src / 'maintain.py')
        self.m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.m)
        self.m.ROOT = self.root
        self.git = self.m.git
        self.git('init', '-b', self.m.BRANCH)
        self.git('config', 'user.name', 'Local test')
        self.git('config', 'user.email', 'test@example.invalid')
        self.git('config', 'commit.gpgSign', 'false')
        for name in ('maintain.py', 'local_policy.py'):
            if (src / name).exists():
                shutil.copy(src / name, self.root)
        self.first = self.commit('one')

    def commit(self, text):
        (self.root / 'version').write_text(text)
        self.git('add', '.')
        self.git('commit', '-m', text)
        return self.git('rev-parse', 'HEAD')

    def test_fetch_only_contacts_the_pinned_repo(self):
        with patch.object(self.m, 'git', side_effect=[self.m.URL, '', 'candidate']) as git:
            self.assertEqual(self.m.fetch(), 'candidate')
            args = git.call_args_list[1].args
            self.assertEqual(args[0], 'fetch')
            self.assertEqual(args[-2], 'https://github.com/LALALALAFFF/AzurPilotLauncher.git')
            self.assertEqual(args[-1], '+refs/heads/main:refs/azurpilot/candidate')
        self.git('config', 'url.https://example.invalid/.insteadOf', 'https://github.com/')
        with self.assertRaises(RuntimeError):
            self.m.fetch()

    def test_switch_and_recover(self):
        self.git('checkout', '-b', 'future')
        second = self.commit('two')
        self.git('checkout', self.m.BRANCH)
        self.git('update-ref', self.m.CANDIDATE, second)
        (self.root / 'version').write_text('dirty')
        with self.assertRaises(RuntimeError):
            self.m.switch()
        self.assertEqual((self.root / 'version').read_text(), 'dirty')
        (self.root / 'version').write_text('one')
        self.assertEqual(self.m.switch(), second)
        self.assertEqual(self.m.switch('previous'), self.first)
        self.assertEqual(self.git('rev-parse', self.m.BRANCH), second)
        self.assertEqual(self.m.switch(), second)
        self.assertEqual(self.m.switch(self.first), self.first)
        self.git('checkout', '-b', 'other')
        other = self.commit('other')
        self.git('checkout', self.m.BRANCH)
        self.git('update-ref', self.m.CANDIDATE, other)
        with self.assertRaises(subprocess.CalledProcessError):
            self.m.switch()
        self.assertEqual(self.git('rev-parse', 'HEAD'), second)


if __name__ == '__main__':
    unittest.main()
