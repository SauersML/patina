#!/usr/bin/env python3
"""What remove.py takes away and, above all, what it leaves: python3 scripts/test_remove.py"""
import pathlib
import re
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent


class Remove(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = pathlib.Path(folder.name)

    def bundle(self, name):
        path = self.dir / name
        (path / "Contents" / "MacOS").mkdir(parents=True)
        (path / "Contents" / "MacOS" / "Patina").write_text("x")
        return path

    def remove(self, *paths):
        script = [sys.executable, "-I", str(HERE / "remove.py")]
        return subprocess.run(script + [str(p) for p in paths], cwd=self.dir, capture_output=True, text=True)

    def stays(self, path, *also):
        run = self.remove(path, *also)
        self.assertEqual(run.returncode, 2, path)
        self.assertIn("nothing was removed", run.stderr)

    def test_bundles_go(self):
        names = ["Patina.clap", "Patina.vst3", "Patina.component", "Patina Test.component"]
        paths = [self.bundle(name) for name in names]
        (paths[1] / ".DS_Store").write_text("")
        neighbour = self.bundle("Surge.clap")
        self.assertEqual(self.remove(*paths).returncode, 0)
        self.assertEqual(list(self.dir.iterdir()), [neighbour])
        self.assertEqual(self.remove(*paths).returncode, 0, "gone already is fine")

    def test_a_linux_clap_is_a_file(self):
        clap, vst3 = self.dir / "Patina.clap", self.dir / "Patina.vst3"
        clap.write_text("x")
        self.assertEqual(self.remove(clap).returncode, 0)
        self.assertFalse(clap.exists())
        vst3.write_text("x")
        self.stays(vst3)
        self.assertTrue(vst3.exists())

    def test_anything_else_stays(self):
        good, other = self.bundle("Patina.clap"), self.bundle("Surge.clap")
        folder = self.dir / "Patina"
        folder.mkdir()
        for path in [other, folder, self.dir, "*", "Patina.*", "", ".", "/", f"{good}/", f"{good}/..", f"{good}/Contents"]:
            self.stays(path)
            self.stays(good, path)
            self.stays(path, good)
        self.assertTrue((good / "Contents" / "MacOS" / "Patina").exists())
        self.assertTrue((other / "Contents" / "MacOS" / "Patina").exists())
        self.assertEqual(self.remove().returncode, 2)

    def test_a_bundle_with_something_of_yours_in_it_stays(self):
        good = self.bundle("Patina.vst3")
        (good / "my presets").mkdir()
        self.stays(good)
        self.assertTrue((good / "my presets").exists())

    def test_nothing_is_removed_through_a_link(self):
        mine = self.dir / "mine"
        mine.mkdir()
        (mine / "song").write_text("x")
        link = self.dir / "Patina.clap"
        link.symlink_to(mine, target_is_directory=True)
        inside = self.bundle("Patina.vst3")
        (inside / "Contents" / "Resources").symlink_to(mine, target_is_directory=True)
        self.assertEqual(self.remove(link, inside).returncode, 0)
        self.assertFalse(link.is_symlink() or inside.exists())
        self.assertTrue((mine / "song").exists())


class NoRm(unittest.TestCase):
    def test_no_script_deletes_by_itself(self):
        deletes = re.compile(r"(^|[\s;&|(`'\"/])(rm|rmdir|unlink)\s|\s-delete\b")
        root = HERE.parent
        files = [*HERE.glob("*.sh"), *(root / ".githooks").iterdir(), *(root / ".github" / "workflows").glob("*.yml")]
        self.assertGreater(len(files), 5)
        for file in files:
            for number, line in enumerate(file.read_text().splitlines(), 1):
                if not line.lstrip().startswith("#"):
                    self.assertIsNone(deletes.search(line), f"{file.relative_to(root)}:{number}: {line.strip()}")


if __name__ == "__main__":
    unittest.main()
