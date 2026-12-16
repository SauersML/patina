#!/usr/bin/env python3
"""What remove.py takes away and, above all, what it leaves: python3 scripts/test_remove.py

It works in a made-up repo with a made-up home and temporary folder.
"""
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
# Runs remove.py up to the first thing that deletes, moves or starts another
# program: Python reports each of them before it happens
HARMLESS = """
import runpy, sys
DELETES = {"os.remove", "os.rmdir", "os.rename", "os.truncate", "shutil.rmtree", "shutil.move", "os.system",
           "os.exec", "os.posix_spawn", "os.fork", "os.forkpty", "subprocess.Popen"}
def watch(event, args):
    if event in DELETES:
        print("WOULD DELETE", args[0], flush=True)
        raise SystemExit(3)
sys.addaudithook(watch)
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
"""


class Remove(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = pathlib.Path(folder.name).resolve()
        self.repo, self.home, self.tmp = (self.dir / name for name in ("repo", "home", "tmp"))
        for path in (self.repo / "scripts", self.home, self.tmp):
            path.mkdir(parents=True)
        shutil.copy(HERE / "remove.py", self.repo / "scripts")
        plugins = self.home / "Library/Audio/Plug-Ins"
        self.places = [
            self.repo / "target/bundled/Patina.component",
            self.repo / "target/bundled/Patina Test.component",
            plugins / "Components/Patina.component",
            plugins / "Components/Patina Test.component",
            plugins / "CLAP/Patina.clap",
            plugins / "VST3/Patina.vst3",
            self.home / ".clap/Patina.clap",
            self.home / ".vst3/Patina.vst3",
        ]

    def bundle(self, path):
        (path / "Contents/MacOS").mkdir(parents=True, exist_ok=True)
        (path / "Contents/MacOS/Patina").write_text("x")
        return path

    def remove(self, *paths, harmless=False, **env):
        env = {**os.environ, "HOME": str(self.home), "TMPDIR": f"{self.tmp}/", **env}
        # (-B: a .pyc is written under another name first and then moved)
        python = [sys.executable, "-I", "-B"] + ["-c", HARMLESS] * harmless
        script = [*python, "scripts/remove.py", *map(str, paths)]
        return subprocess.run(script, cwd=self.repo, env=env, capture_output=True, text=True)

    def goes(self, *paths, **env):
        run = self.remove(*paths, **env)
        self.assertEqual((run.returncode, run.stderr), (0, ""), paths)
        for path in paths:
            self.assertFalse(os.path.lexists(self.repo / path), path)

    def refused(self, *paths, **env):
        # (some of these are real places: a remove.py that is broken must not
        # delete them on the machine that finds out)
        run = self.remove(*paths, harmless=True, **env)
        self.assertEqual((run.returncode, run.stdout), (1, ""), paths)
        self.assertIn("nothing deleted", run.stderr)

    def test_an_old_plugin_goes_and_its_neighbours_stay(self):
        neighbours = [self.bundle(place.with_name("Surge" + place.suffix)) for place in self.places]
        self.goes(*map(self.bundle, self.places))
        self.goes(*self.places)  # (gone already)
        self.assertTrue(all((n / "Contents/MacOS/Patina").exists() for n in neighbours))
        # as bundle-au.sh spells it, and a CLAP on Linux, which is one file
        self.bundle(self.places[0])
        self.goes("target/bundled/Patina.component")
        self.places[6].write_text("x")
        self.goes(self.places[6])

    def test_anything_else_stays_and_so_does_what_came_with_it(self):
        good = self.bundle(self.places[4])
        clap = good.parent
        elsewhere = self.bundle(self.dir / "elsewhere/Patina.clap")
        wrong = [
            "", ".", "..", "/", "*", "~", self.home, self.repo, self.tmp, self.repo / "target/bundled", clap,
            f"{clap}/*", f"{clap}/Patina.*", f"{good}/..", f"{good}/Contents", f"{good} ", clap / "Surge.clap",
            clap / "Patina", clap / "Patina.vst3", elsewhere, "/Library/Audio/Plug-Ins/CLAP/Patina.clap",
        ]
        for path in wrong:
            self.refused(path)
            self.refused(good, path)
            self.refused(path, good)
        self.assertEqual(self.remove().returncode, 1)
        self.assertIn("WOULD DELETE", self.remove(good, harmless=True).stdout)
        self.assertTrue(good.exists())

    def test_without_a_home_nothing_goes(self):
        good = self.bundle(self.places[0])
        for home in ("", "/", "//", ".", "home"):
            self.refused(good, HOME=home)

    def test_nothing_goes_through_a_link(self):
        mine = self.dir / "mine"
        mine.mkdir()
        (mine / "song").write_text("x")
        link, inside = self.places[4], self.bundle(self.places[5])
        link.parent.mkdir(parents=True)
        voice = self.tmp / "patina-voice.a1B2c3"
        for path in (link, inside / "Contents/Resources", voice):
            path.symlink_to(mine, target_is_directory=True)
        self.goes(link, inside, voice)
        link.symlink_to(mine, target_is_directory=True)
        self.goes(f"{link}/")
        link.symlink_to(self.dir / "nowhere")
        self.goes(link)
        self.assertTrue((mine / "song").exists())

    def test_the_borrowed_voice_leaves_nothing_behind(self):
        voice = self.tmp / "patina-voice.a1B2c3"
        voice.mkdir()
        (voice / "say_001.wav").write_text("x")
        self.goes(voice)
        for name in ("patina-voice", "tmp.a1B2c3", *("patina-voice." + x for x in ("a1B2c", "a1B2c3d", "a1/2c3", "a1B2c3\n"))):
            path = self.tmp / name
            path.mkdir(parents=True, exist_ok=True)
            self.refused(path)
        self.refused(self.home / "patina-voice.a1B2c3")
        # It holds sound files and no folders: one in there is somebody else's
        (voice / "a folder").mkdir(parents=True)
        self.assertNotEqual(self.remove(voice).returncode, 0)
        self.assertTrue((voice / "a folder").exists())


class NoRm(unittest.TestCase):
    def test_no_script_deletes_by_itself(self):
        deletes = re.compile(r"(^|[\s;&|(`'\"/])(rm|rmdir|unlink)\s|\s-delete\b")
        root = HERE.parent
        listed = ["git", "ls-files", "-z", "--", "*.sh", ".githooks", ".github/workflows"]
        names = subprocess.run(listed, cwd=root, capture_output=True, text=True, check=True).stdout
        files = [root / name for name in names.split("\0") if name]
        self.assertGreater(len(files), 5)
        for file in files:
            for number, line in enumerate(file.read_text().splitlines(), 1):
                if not line.lstrip().startswith("#"):
                    self.assertIsNone(deletes.search(line), f"{file.relative_to(root)}:{number}: {line.strip()}")


if __name__ == "__main__":
    unittest.main()
