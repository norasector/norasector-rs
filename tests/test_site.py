"""Exercise setup from a clean copy, including machines without Docker."""
import argparse
import json
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class SiteTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.site = self.root / "site"
        self.site.mkdir()
        self.local = self.root / "local"
        for file in ["setup", "tools/region.py", ".gitignore"]:
            (self.root / file).parent.mkdir(exist_ok=True)
            shutil.copy(ROOT / file, self.root / file)
        shutil.copytree(ROOT / "examples/river", self.root / "examples/river")
        shutil.copytree(ROOT / "config/example", self.root / "config/example")
        self.select = runpy.run_path(str(self.root / "setup"))["select_region"]

    def init(self):
        return subprocess.run([sys.executable, "setup", "--init"], cwd=self.root,
                              capture_output=True, env={"PATH": ""}, text=True)

    def test_private_starter(self):
        self.site.rmdir()  # A fresh clone has no site directory.
        self.assertEqual(self.init().returncode, 0)
        self.assertFalse(self.local.exists())
        for name in ("project.json", "channels.csv", "beats.geojson", "turbine/radio.yaml", "turbine/hackrf.yaml"):
            self.assertTrue((self.site / name).is_file())
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        visible = subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard", "site"],
                                          cwd=self.root, text=True)
        self.assertEqual(visible.strip(), "")
        channels = self.site / "channels.csv"
        channels.write_text("mine")
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(channels.read_text(), "mine")

    def test_separate_repository_is_ignored_and_preserved(self):
        for root in (self.root, self.site):
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
        self.assertNotEqual(self.init().returncode, 0)
        self.assertFalse((self.site / "project.json").exists())
        (self.site / "private").write_text("own checkout")
        generated = self.root / "fly" / "web" / "fly.toml"
        generated.parent.mkdir(parents=True)
        generated.write_text("own settings")
        self.local.mkdir()
        (self.local / "home.env").touch()
        status = subprocess.check_output(
            ["git", "status", "--porcelain", "--untracked-files=all", "--", "site", "fly", "local"],
            cwd=self.root, text=True,
        )
        self.assertEqual(status, "")

    def test_prebuilt_site(self):
        catalog = self.site / "catalog"
        catalog.mkdir()
        self.assertNotEqual(self.init().returncode, 0)
        self.assertEqual(self.select(argparse.Namespace(region=None, project=None), {}), (catalog, False))

    def test_edits_and_overrides(self):
        self.local.mkdir()
        default = argparse.Namespace(region=None, project=None)
        demo, active = self.select(default, {})
        self.assertEqual(demo, self.root / "config/example")
        self.assertFalse(active)
        self.assertEqual(self.init().returncode, 0)
        first, active = self.select(default, {"region": str(demo)})
        self.assertTrue(active)
        state = {"region": str(first), "use_site": True}
        self.assertEqual(self.select(default, state), (first, True))
        project = self.site / "project.json"
        data = json.loads(project.read_text())
        data["region"]["name"] = "My Town"
        project.write_text(json.dumps(data))
        changed, active = self.select(default, state)
        self.assertTrue(active)
        self.assertNotEqual(first, changed)
        self.assertIn("My Town", (changed / "region.json").read_text())
        self.assertNotIn("My Town", (first / "region.json").read_text())
        self.assertEqual(self.select(argparse.Namespace(region=demo, project=None), state), (demo, False))
        self.assertEqual(self.select(default, {"region": str(demo), "use_site": False}), (demo, False))
