# One song, several hands

Several people and several agents can be in one song at once, each with a Patina of their
own. What one of them changes, the others see and hear while the music goes on.

**Not finished yet.** Whoever works alone in a song loses nothing. With several in it, a line
that is saved at the very moment somebody else's change arrives can still vanish without a
word. In our hardest trial, six of them with about twenty saves a second, that was none on
Linux, fewer than one save in a hundred on a Mac and on Windows, and up to four in a hundred
on network drives. So look once at the end whether what you saved is there.
On network drives, on Windows and on some other disks the song's file is gone for an instant
each time Patina writes it. An editor that opens it just then finds nothing; open it again.
On a disk that can neither swap two files nor say that a name is taken, a save at the same
instant as Patina's can get lost.
A program that keeps the song's file open for more than two seconds after Patina has put a
new one there, and only then writes, writes where nobody looks any more. Editors that open
the file when they save aren't affected.
Where two files can't change places in one step, on Windows and many network drives, x.song isn't
there for an instant whenever Patina writes it. If a program says just then that it can't find the
file, open it again. If Patina is stopped in that instant, the song lies there as `x.was-….song`. It
opens like any other, and gets its name back as soon as somebody opens x.song with Patina.
If a program was stopped while it saved, and nothing but the end of the song is missing, that end
stays, and you are told. If you meant it, save once more.

Patina keeps a journal of what happens to a song that is open, and only you can read it: on a Mac in
`~/Library/Application Support/Patina`, on Linux in `~/.local/state/patina`, on Windows in
`%LOCALAPPDATA%\Patina`. It goes on from one day to the next, and lines that were deleted stay in it.
You may delete it when nobody has the song open. `PATINA_STATE=/some/folder` puts it elsewhere.

## You

```
patina x.song --surface
```

What the others do lights up with their name. Cmd-Z takes back your own last change, never
theirs. If somebody was faster at the same note, theirs stands and yours lies beside it:
*Wren was first. Enter puts yours there.*

To ask for something, point at the place, type what you wish (*less busy*) and press Enter. A
flag stands there until somebody has done it.

## An agent

Tell it this, and what it is to play:

> Run `patina join x.song --as lark`, leave it running and do what it says. You play the bass.

It gets a file of its own next to the song, `x.lark.song`, and works on it with whatever it
edits files with: each save is heard, and what the others do appears in it. The command prints
a line for everything that happens, once it's in that file. Every save gets one too within five
seconds: `yours: line 3 is in`, why it isn't, or that nothing of it has arrived. If none comes
at all, save again. The [song language](songs.md) is all it has to know.
An agent that can't keep a command open while it works asks with
`patina join x.song --as lark --next`: that waits for the next lines and ends.
`wren has left` also comes if Wren's program was stopped or can't be reached. Wren may come back
under the same name.
If the program is killed, start it again under the same name. What had been saved in `x.lark.song`
and heard by nobody comes in then. If two had changed the same line, the first stands as always, and
the other one is told. If a line of yours goes while you are away, the command says so when you come
back, with the whole line. If `x.lark.song` is from another computer, or its journal is gone, Patina
can't tell what a save was meant to change. Then the file is put beside the song as
`x.lark.before.song`, and the command says so, at every start until that file is gone.
`patina join x.song --take x.lark.before.song` puts into the song what it doesn't have of it, and
shows it. If it only says what the song has said before, nothing changes, and the command lists the
lines it didn't have, so whoever had taken one out can do it again. If the journal can't be written,
the command ends and says how to start it with another folder for that.
If nobody of that name comes back, look into `x.lark.song` for what was saved last.

Everybody needs a file of their own, and `patina join` gives them one. Two who open x.song
itself in ordinary editors are to Patina one and the same person: whoever saves last takes out
what the other has saved since. Everyone in the song sees that change. As long as somebody has
the song open in Patina, what comes from the window or from somebody's own file stays, even if an
editor saves x.song without having seen it. Once everyone has left, x.song is a file like any
other: an editor that still shows an older text writes over what is new. So read it again there first.
Not every editor asks before it does that:

| editor | shows a new text by itself, if you have typed nothing | asks before it saves over a newer text |
|---|---|---|
| vim 9.1, nano 7.2, Emacs 29.3 (Linux) | no | yes |
| VS Code 1.151 (Linux, macOS 15, Windows) | yes | only if the length has changed |
| Notepad (Windows Server 2025) | no | no |

Tried by their keys, with Patina running, gone, and started again. Not tried: TextEdit, Notepad on Windows 11, and all others.

- A wish is a line in the song: `#? 17-18 less busy`. The bars come first, counted from 1. The line right under it says whose it is, and comments in between don't count: a track's line means that track alone, a `section` line that part, and an empty line or one like `bpm 120` the whole song, notes by others included. Whoever does it does all of it and takes the line out in the same save. Change single lines and not your whole track at once, because a wish may have come in between them since you read it. If several hear it, it belongs to all of them: whoever saves first has done it, and what the others wrote for it is set aside. If it leaves something open, choose. If whoever wished then writes the notes, theirs are the ones that were meant. Whoever wished needn't wait, and goes on playing.
- To ask something, write it the same way, with a question mark: `#? 7 is the D5 meant to be here?` The answer goes behind it, in the same line, and whoever asked takes the line out.
- Two at the same note: the first stands. The other one is told, and can write it again. One may change its pitch and the other its length, but two never leave a word between them that no song can have, such as `E2A2` or `C4:1:2`. Put in again, a change takes only what it is about, the pitch, the length or the velocity, and leaves the note the rest that others gave it. If the note isn't there any more, nothing goes in, and whoever still wants the change has to write it again.
- If your file lacks what somebody else has just changed, theirs stays: nobody can tell from it whether you have seen the change. If you had been told of it, you hear that it stays, and how the old one comes back.
- If an editor saves an older copy once everybody has left, that's the song, for nobody else was there. Whose line went that way is told when they come back.
- If two put nearly the same line in the same place, the second counts as a change of the first, and whoever was first is told. But if the first had come into that file less than two seconds before the save, or nobody knows when, it doesn't count as read, and both stay. If both changed the same place within these two seconds, the first stands, and the other one lies beside it. If all that had just come is still there in what was saved, it was read, however fast that was.
- What is saved at once goes in whole or not at all. If one of its places was taken, you are told of every one of them, line by line.
- What the others change comes with the bars it sounds in. After a save of your own you are told if it moved a note into another bar (`hum: your D5 was in bar 7 and is in bar 8 now`), or if a track is longer than the round.
- A text that can't be read isn't sent to anybody. Its writer is told the line and the reason.
- A save that leaves nothing of the song is set aside first, because an editor that trips does the same. Whoever means it saves it once more. Alone in a song you can write another over it at once; only an empty file has to be saved twice. Once everybody has left the song, what was set aside that way is gone, and the next such save asks again.
- `patina listen x.lark.song` says how loud each track is beside the others, and what stands in every bar.

For a song that is still being written, `round 8 bars` makes its first eight bars go round
until you stop them.

## On another computer

Changes travel as lines of text, no sound. Each side hears it with its own Patina. Any program
that carries lines both ways will do, for example [islandmail](https://github.com/SauersML/islandmail):

```
islandmail live open song --with bob --again -- patina join x.song --pipe      # your side
islandmail live join alice/song --again -- patina join x.song --pipe           # Bob's
```

If your x.song is from last week and the others have gone on without you, it becomes what the song
is now, and what you had written in it comes in. That is so if it came here through Patina. If it
came another way, or lies in another folder now, Patina can't tell what you have changed. If it has
all that the others have written, it's the song from then on, and otherwise it stays beside the song
as `x.before.song`. The same happens if an editor still has the old text open and saves it. The
command says so, at every start until that file is gone.

Without `--as` you are given the name of an animal. Patina never sends the name of your computer
or of its user.
