"""scene.py: lab only. What Lark, a real player, wrote for the bass in take 2 of 17 December, and in which second of the take. The hand took hold of
the note on beat 16 at TAKEN. A stand-in plays it once more, so that one sees whether the hand gets through it now."""
TAKEN = 35.44
TAKE_2 = [
    # the bass is there: one note of four beats a bar
    (16.242, '# a new root each bar, so the E is its 5th, #5, 6th, b7, maj7, 9th, 4th, and at last the root\nA1:4 G#1:4 | G1:4 F#1:4 | F1:4 D2:4 | B1:4 E1:4\n'),
    # 12.3 s after the hand has taken hold: every bar in four pieces, the wish not answered yet
    (47.757, '# a new root each bar, so the E is its 5th, #5, 6th, b7, maj7, 9th, 4th, and at last the root\n#? 5 only the first note higher\nA1:2 R:0.5 A1:0.5@0.7 A1:1>G#1@0.8 | G#1:2 R:0.5 G#1:0.5@0.7 G#1:1>G1@0.8\nG1:2 R:0.5 G1:0.5@0.7 G1:1>F#1@0.8 | F#1:2 R:0.5 A1:0.5@0.7 C2:0.5@0.8 F#1:0.5>F1@0.7\nF1:2 R:0.5 F1:0.5@0.7 C2:1>D2@0.7 | D2:2 R:0.5 D2:0.5@0.7 D2:1>B1@0.8\nB1:2 R:0.5 B1:0.5@0.7 D2:0.5@0.8 B1:0.5>E1@0.8 | E1:3 E2:1>A1@0.7\n'),
    # 15.6 s later: the wish is answered, key 41 instead of 29, two beats long
    (63.401, '# a new root each bar, so the E is its 5th, #5, 6th, b7, maj7, 9th, 4th, and at last the root\nA1:2 R:0.5 A1:0.5@0.7 A1:1>G#1@0.8 | G#1:2 R:0.5 G#1:0.5@0.7 G#1:1>G1@0.8\nG1:2 R:0.5 G1:0.5@0.7 G1:1>F#1@0.8 | F#1:2 R:0.5 A1:0.5@0.7 C2:0.5@0.8 F#1:0.5>F1@0.7\nF2:2 R:0.5 F1:0.5@0.7 C2:1>D2@0.7 | D2:2 R:0.5 D2:0.5@0.7 D2:1>B1@0.8\nB1:2 R:0.5 B1:0.5@0.7 D2:0.5@0.8 B1:0.5>E1@0.8 | E1:3 E2:1>A1@0.7\n'),
]
