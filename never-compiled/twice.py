"""twice.py: on the branch my worktree is on, a new file that was left with both its names is found once. One commit, one test."""
import subprocess
from pathlib import Path

D = Path(__file__).resolve().parent
W = D.parent.parent / "worktree"
END = ("\n\nCo-Authored-By: Claude Code <noreply@anthropic.com>\n"
       "Claude-Session: https://claude.ai/code/session_012rnwkFo4uyLwryCAB9d8mo\n")


def git(*a):
    r = subprocess.run(["git", "-C", str(W), "-c", "maintenance.auto=false", "-c", "gc.auto=0", "-c", "user.name=SauersML",
                        "-c", "user.email=123714540+SauersML@users.noreply.github.com", *a], capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"{a[:4]}: {r.stdout[-600:]} {r.stderr[-900:]}")
    return r.stdout


assert git("status", "--porcelain", "--untracked-files=no") == "", "something is not committed"
assert git("branch", "--show-current").startswith("turner/")
sheet = W / "src/live/sheet.rs"
text = sheet.read_text()
for old, new in [
    ("""            let last = all.iter().rev().find(|(_, _, came, _)| *came == new);
""", """            let last = all.iter().rev().find(|(_, _, came, _)| *came == new);
            // (it may have both its names, on a disk that gives a second one. Found twice it
            // would count as saved twice)
            if last.is_some_and(|(.., was)| std::fs::read(was).is_ok_and(|was| hash(&was) == new)) {
                let _ = std::fs::remove_file(ours);
                continue;
            }
"""),
    ("""    /// What was found in an old file is only in this program until the song's file has it,
""", """    /// Whoever was to put a new one there was stopped when it had both its names. Nobody has
    /// saved that text, and certainly not twice.
    #[test]
    fn a_new_file_with_two_names_is_found_once() {
        let Some((dir, path)) = folder("names", "bpm 120\\n") else { return };
        let (number, new) = (now(), "bpm 121\\n");
        let was = named(&path, number, hash(b"bpm 120\\n"), hash(new.as_bytes()));
        [&coming(&path, number, new.as_bytes()), &was].into_iter().for_each(|file| std::fs::write(file, new).unwrap());
        let (mut next, _) = Sheet::open(&path).unwrap();
        next.inherit();
        assert_eq!(names(&dir), [was.file_name().unwrap().to_str().unwrap(), "x.song"]);
        assert_eq!(heard(&mut next), (Ok(new.to_string()), Some(hash(b"bpm 120\\n"))));
        until_the_old_ones_go(&mut next);
        assert_eq!(names(&dir), ["x.song"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What was found in an old file is only in this program until the song's file has it,
"""),
]:
    assert text.count(old) == 1, (text.count(old), old)
    text = text.replace(old, new)
sheet.write_text(text)
git("add", "src/live/sheet.rs")
git("commit", "-q", "-m", """live: a new file that was left with both its names is found once

The trial of every order found it, on a disk that can't swap two files but gives one a second
name. Whoever has somebody's own file is killed while the new text has both its names. The next
one found it twice, and the same old text twice means that somebody wants it back. So it took
the place of the whole song, and a line written in a window meanwhile went out.""" + END)
print(git("log", "--stat", "--format=%h %s", "-1"))
