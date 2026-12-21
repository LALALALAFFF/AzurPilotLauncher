"""Exercise the embedded launcher helper without contacting GitHub."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = (Path(__file__).resolve().parents[1] / "core_versions.py").read_text(encoding="utf-8")


class Versions(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def run_action(self, action, current="", target=""):
        script = SCRIPT.replace("target = fetch()", 'target = git("rev-parse", CANDIDATE)')
        return json.loads(subprocess.check_output(
            [sys.executable, "-I", "-B", "-X", "utf8", "-c", script, action, current, target],
            cwd=self.root))

    def commit(self, value):
        (self.root / "file").write_text(value)
        self.git("add", ".")
        self.git("-c", "user.name=test", "-c", "user.email=test@example.org", "commit", "-m", value)
        return self.git("rev-parse", "HEAD")

    def test_switch(self):
        with tempfile.TemporaryDirectory() as directory:
            self.root = Path(directory)
            self.git("init", "-b", "master")
            for name in ("maintain.py", "local_policy.py"):
                (self.root / name).touch()
            old = self.commit("old")
            self.git("checkout", "--detach")
            new = self.commit("new")
            self.git("update-ref", "refs/azurpilot/candidate", new)
            self.git("checkout", "master")
            folder = self.root / "config/import"
            folder.mkdir(parents=True)
            (folder / "profile.json").write_text("{}")
            (folder.parent / "profile.json.bak-adb").touch()
            self.assertFalse(self.run_action("history")["choices"])
            self.assertEqual(self.run_action("check")["choices"][0]["sha"], new)
            self.assertEqual(self.git("rev-parse", "HEAD"), old)
            self.assertIn("error", self.run_action("apply", old, old))
            self.assertTrue(self.run_action("apply", old, new)["done"])
            self.assertFalse(self.run_action("check")["choices"])
            self.assertEqual(self.run_action("history")["choices"][0]["sha"], old)
            file = self.root / "file"
            file.write_text("dirty")
            self.assertIn("error", self.run_action("rollback", new, old))
            self.assertEqual(file.read_text(), "dirty")
            file.write_text("new")
            self.assertTrue(self.run_action("rollback", new, old)["done"])
            self.assertEqual(self.git("rev-parse", "HEAD"), old)
            self.assertTrue(self.run_action("apply", old, new)["done"])
            self.assertEqual(self.git("rev-parse", "HEAD"), new)


if __name__ == "__main__":
    unittest.main()
