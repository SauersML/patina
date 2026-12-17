use super::*;
use crate::hand::Splice;
use crate::live::Song;
use crate::surface::paint::{Extent, COPPER, REST, SOUND};
use eframe::egui::{self, RawInput};

const FIELD: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1200.0, 700.0) };

const SONG: &str = "bpm 120\nsection A 0..16\nsection B 16..32\n\
                    track keys\nC4:1 E4:1 G4:1 R:1 C5:4 D4:4 F4:4\nA4:4 B4:4 >30 E5:2\n\
                    track beat kit=909 gain=0.8\n(BD SD)x16\n";

/// Me at the surface, and wren and lark somewhere else.
struct Room {
    songs: Vec<Song>,
    /// Between me and each of the others: their number here, and mine there.
    links: Vec<(usize, usize)>,
    seen: usize,
    hand: Arc<Hand>,
    score: Arc<Score>,
    others: Others,
    ctx: egui::Context,
    /// How close I am, and from which beat on I see the song.
    closer: f64,
    from: f64,
}

/// What stands there.
#[derive(Default)]
struct Seen {
    words: Vec<(String, Rect, f32)>,
    /// The ground that words stand on.
    grounds: Vec<Rect>,
    outlines: Vec<Rect>,
    arrows: Vec<Rect>,
    next: Option<Duration>,
}

impl Room {
    fn new(me: &str, text: &str) -> Room {
        let mut songs = vec![Song::open(me, text).unwrap()];
        songs.extend(["wren.1", "lark.1"].map(Song::join));
        let links = (1..songs.len()).map(|i| (songs[0].connect(), songs[i].connect())).collect();
        let hand = Arc::new(Hand::read(text, None).unwrap());
        let score = Arc::new(Score::of(&hand, None, None));
        let (others, ctx) = (Others::new(me, &[], &hand, &score), egui::Context::default());
        let mut room = Room { songs, links, seen: 1, hand, score, others, ctx, closer: 0.0, from: 0.0 };
        room.talk();
        room
    }

    /// Until everybody knows everything, and then I look.
    fn talk(&mut self) {
        loop {
            let mut quiet = true;
            for (i, (theirs, mine)) in self.links.clone().into_iter().enumerate() {
                for (from, link, to, ear) in [(0, theirs, i + 1, mine), (i + 1, mine, 0, theirs)] {
                    for line in self.songs[from].lines(link) {
                        self.songs[to].hear(ear, &line).unwrap();
                        quiet = false;
                    }
                }
            }
            if quiet {
                break;
            }
        }
        let song = &self.songs[0];
        let (changes, aside, here) = (song.changes(self.seen), song.aside(), song.here());
        self.seen = song.version();
        self.hand = Arc::new(self.hand.again(song.text()).unwrap());
        self.score = Arc::new(Score::of(&self.hand, Some(&self.score), None));
        self.others.did(&changes, &here, &aside, &self.hand, &self.score);
    }

    /// Somebody (0 is me) writes `new` for `old`. Nobody has heard of it yet.
    fn change(&mut self, who: usize, old: &str, new: &str) -> usize {
        let song = &mut self.songs[who];
        assert_eq!(song.text().matches(old).count(), 1, "{old:?} in {:?}", song.text());
        let splice = Splice { at: song.text().find(old).unwrap(), old: old.into(), new: new.into() };
        song.edit(song.version(), &[splice]).unwrap().unwrap()
    }

    fn view(&self) -> View {
        let mut view = View::new(FIELD, Extent::of(&self.score), self.closer, 1.0);
        view.go(self.from, view.rest(&self.score), 0.0, &self.score);
        view
    }

    fn look(&mut self, now: f64) -> Seen {
        let view = self.view();
        // (what would be is read beside the window)
        for would in self.others.held.iter().filter_map(|held| held.would.as_ref()) {
            while would.get().is_none() {
                std::thread::yield_now();
            }
        }
        let mut seen = Seen::default();
        let input = RawInput { screen_rect: Some(FIELD), ..Default::default() };
        let output = self.ctx.clone().run(input, |ctx| {
            let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
            let enter = self.others.again();
            bare.show(ctx, |ui| seen.next = self.others.draw(&ui.painter_at(FIELD), &view, &self.score, &[], enter, now));
        });
        for shape in output.shapes {
            match shape.shape {
                Shape::Text(text) => {
                    let r = Rect::from_min_size(text.pos, text.galley.size());
                    seen.words.push((text.galley.text().to_string(), r, text.opacity_factor));
                }
                Shape::Rect(ground) if ground.fill != Color32::TRANSPARENT => seen.grounds.push(ground.rect),
                Shape::Path(path) => {
                    let all = if path.fill == Color32::TRANSPARENT { &mut seen.outlines } else { &mut seen.arrows };
                    all.push(Rect::from_points(&path.points));
                }
                _ => {}
            }
        }
        seen
    }

    /// The outlines of mine, once they have been looked at: from when to when, and the key.
    fn outlined(&self) -> Vec<(f64, f64, f64)> {
        let would = self.others.held.iter().filter_map(|held| held.would.as_ref()?.get());
        would.flatten().map(|spot| (spot.body.beat, spot.body.end, spot.body.key.unwrap())).collect()
    }

    /// The same for the notes of the keys.
    fn notes(&self) -> Vec<(f64, f64, f64)> {
        let keys = self.score.bands.iter().find(|band| band.name == "keys").unwrap();
        keys.bodies.iter().map(|body| (body.beat, body.end, body.key.unwrap())).collect()
    }

    /// Where the note of the keys is drawn that begins on this beat.
    fn note(&self, beat: f64) -> Rect {
        let view = self.view();
        let all = self.score.bands.iter().enumerate();
        let (lane, band) = all.into_iter().find(|(_, band)| band.name == "keys").unwrap();
        view.around(band, lane, band.bodies.iter().find(|b| (b.beat - beat).abs() < 1e-6).unwrap())
    }
}

impl Seen {
    fn said(&self) -> Vec<&str> {
        self.words.iter().map(|word| word.0.as_str()).collect()
    }
}

/// How far two rects are from each other.
fn gap(a: Rect, b: Rect) -> f32 {
    let x = (a.left() - b.right()).max(b.left() - a.right()).max(0.0);
    x.hypot((a.top() - b.bottom()).max(b.top() - a.bottom()).max(0.0))
}

#[test]
fn everyone_has_a_colour_of_their_own() {
    let names: Vec<String> = (0..COLORS.len()).map(|i| format!("bird{i}.x")).collect();
    let room = Room::new("me.x", SONG);
    let mut others = room.others;
    names.iter().for_each(|who| others.meet(who, &names));
    let mut colors: Vec<Color> = names.iter().map(|who| others.color(who)).collect();
    assert_eq!(others.color("me.x"), Color::YOURS);
    assert!(!colors.contains(&Color::YOURS));
    while let Some(color) = colors.pop() {
        assert!(!colors.contains(&color), "two have {color:?}");
    }
    // Who leaves gives their colour to the next one, if all are taken, and gets another one
    // later
    let third = others.color(&names[2]);
    let late = ["late.x".to_string()];
    let left = [&names[..2], &names[3..], &late].concat();
    others.meet("late.x", &left);
    assert_eq!(others.color("late.x"), third);
    let back = [&names[..3], &names[4..], &late].concat();
    others.meet(&names[2], &back);
    assert_eq!(others.color(&names[2]), others.color(&names[3]));
    // Alone with me, everyone has the same colour in every window and every time
    let first = |me: &str, who: &str| {
        let mut others = Room::new(me, SONG).others;
        others.colors.clear();
        others.meet(who, &[who.to_string()]);
        others.color(who)
    };
    assert_eq!(first("a.x", "otter.1"), first("b.x", "otter.2"));
}

/// OKLab, as ordinary eyes see it and as the two kinds do that see red and green alike
/// (Machado, Oliveira and Fernandes 2009).
fn eyes(hex: u32) -> [[f32; 3]; 3] {
    const EYES: [[[f32; 3]; 3]; 3] = [
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
        [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    ];
    const CONES: [[f32; 3]; 3] =
        [[0.41222147, 0.53633254, 0.05144599], [0.2119035, 0.68069955, 0.10739696], [0.08830246, 0.28171884, 0.6299787]];
    const LAB: [[f32; 3]; 3] =
        [[0.21045426, 0.7936178, -0.00407205], [1.9779985, -2.4285922, 0.45059371], [0.02590404, 0.78277177, -0.80867577]];
    let times = |m: [[f32; 3]; 3], v: [f32; 3]| m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2]);
    let light = rgb(hex).map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    EYES.map(|eye| times(LAB, times(CONES, times(eye, light).map(|c| c.clamp(0.0, 1.0))).map(f32::cbrt)))
}

#[test]
fn the_colours_differ_for_every_eye() {
    let apart = |a: u32, b: u32| {
        let far = |(a, b): ([f32; 3], [f32; 3])| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
        eyes(a).into_iter().zip(eyes(b)).map(far).fold(f32::INFINITY, f32::min)
    };
    for (i, color) in COLORS.iter().enumerate() {
        let own = color.metal[1];
        for other in COLORS[..i].iter().map(|other| other.metal[1]).chain([BRASS[1], REST[1], SOUND[1]]) {
            assert!(apart(own, other) > 0.08, "{own:06X} and {other:06X}: {}", apart(own, other));
        }
        for ground in [COPPER[1], COPPER[0], 0x40625A] {
            assert!(apart(own, ground) > 0.12, "{own:06X} on {ground:06X}: {}", apart(own, ground));
        }
    }
}

#[test]
fn a_name_stands_at_the_last_change_for_ten_seconds() {
    let mut room = Room::new("zoe.1", SONG);
    assert_eq!(room.look(0.0).next, None, "nobody has done anything");
    room.change(1, "C5:4", "D5:4");
    room.talk();
    let seen = room.look(100.0);
    assert_eq!(seen.said(), ["Wren"]);
    assert!(gap(seen.grounds[0], room.note(4.0)) < 12.0, "{:?} and {:?}", seen.grounds, room.note(4.0));
    assert!((seen.next.unwrap().as_secs_f64() - 10.0).abs() < 1e-6);
    assert_eq!(room.look(109.9).words[0].2, 1.0);
    let fades = room.look(110.0 + 0.5 * FADES);
    assert!((fades.words[0].2 - 0.5).abs() < 1e-3 && fades.next.unwrap() < Duration::from_millis(50));
    assert!(room.look(110.1 + FADES).words.is_empty());

    // Whoever goes on takes the name along
    room.change(1, "A4:4", "A3:4");
    room.talk();
    room.look(120.0);
    room.change(1, "F4:4", "F3:4");
    room.change(2, "E5:2", "E3:2");
    room.talk();
    let seen = room.look(129.0);
    assert_eq!(seen.said(), ["Wren", "Lark"]);
    assert!(gap(seen.grounds[0], room.note(12.0)) < 12.0 && gap(seen.grounds[1], room.note(30.0)) < 12.0);
    assert_eq!(room.look(138.0).said(), ["Wren", "Lark"]);
}

#[test]
fn out_of_sight_a_name_stands_at_the_edge_and_points_there() {
    let mut room = Room::new("zoe.1", SONG);
    room.closer = paint::closest(FIELD, room.score.end) - 1.4;
    room.change(1, "C4:1", "D4:1");
    room.change(2, "E5:2", "E3:2");
    room.talk();
    room.from = 14.0;
    let seen = room.look(1.0);
    let [left, right] = &seen.arrows[..] else { panic!("{:?}", seen.arrows) };
    assert!(left.left() < 40.0 && right.right() > FIELD.right() - 40.0, "{left:?} {right:?}");
    assert_eq!(room.view(), room.view(), "nobody moves my view");
    // and there it points no more
    room.from = 0.0;
    assert_eq!(room.look(2.0).arrows.len(), 1);
}

#[test]
fn what_was_set_aside_stands_there_and_enter_puts_it_in() {
    let mut room = Room::new("zoe.1", SONG);
    (room.closer, room.from) = (paint::closest(FIELD, room.score.end) - 1.2, 2.0);
    room.change(1, "C5:4", "D5:4");
    let mine = room.change(0, "C5:4", "G5:4");
    room.talk();
    assert!(room.hand.text.contains("D5:4"));
    let seen = room.look(0.0);
    // (the sentence says the name already)
    assert_eq!(seen.said(), ["Wren was first. Enter puts yours there."]);
    assert_eq!(room.others.again(), Some(mine));
    // Mine is five semitones over what stands there now
    let keys = room.score.bands.iter().find(|band| band.name == "keys").unwrap();
    let up = 5.0 * room.view().semi_of(keys);
    let there = room.note(4.0).center();
    assert!((seen.outlines[0].center().y - (there.y - up)).abs() < 1.5, "{:?} over {there:?}", seen.outlines);
    // It stays while I only look
    assert_eq!(room.look(60.0).said(), ["Wren was first. Enter puts yours there."]);
    room.songs[0].again(mine).unwrap().unwrap();
    room.talk();
    assert!(room.hand.text.contains("G5:4"));
    assert!(room.look(61.0).words.is_empty());
    assert_eq!(room.others.again(), None);
}

/// Three notes changed at once, and one of them was just taken: all three are shown, and
/// Enter puts in all three.
#[test]
fn all_that_was_set_aside_is_shown() {
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "C5:4", "D5:4");
    let new = [("G4:1", "B4:1"), ("C5:4", "G5:4"), ("B4:4", "B3:4")];
    let with = |text: &str| new.iter().fold(text.to_string(), |text, (old, new)| text.replace(old, new));
    let all = Splice { at: 0, old: SONG.into(), new: with(SONG) };
    let song = &mut room.songs[0];
    let mine = song.edit(song.version(), &[all]).unwrap().unwrap();
    room.talk();
    assert_eq!(room.hand.text, SONG.replace("C5:4", "D5:4"));
    let seen = room.look(0.0);
    assert_eq!(seen.said()[0], "Wren was first. Enter puts all 3 of yours there.");
    let mut there: Vec<f32> = seen.outlines.iter().map(|outline| outline.center().x).collect();
    there.sort_by(f32::total_cmp);
    let notes: Vec<f32> = [2.0, 4.0, 20.0].map(|beat| room.note(beat).center().x).into();
    assert_eq!(there.len(), 3, "{:?}", seen.outlines);
    assert!(there.iter().zip(&notes).all(|(a, b)| (a - b).abs() < 10.0), "{there:?} and {notes:?}");
    assert_eq!(room.others.again(), Some(mine));
    room.songs[0].again(mine).unwrap().unwrap();
    room.talk();
    assert_eq!(room.hand.text, with(SONG));

    // One note pulled longer is one, though the rest behind it changes too
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "G4:1 R:1", "G4:0.5 R:1.5");
    room.change(0, "G4:1 R:1", "G4:1.5 R:0.5");
    room.talk();
    assert_eq!(room.look(0.0).said()[0], "Wren was first. Enter puts yours there.");
}

/// What is drawn of mine is what Enter writes, note by note: not where it would have been
/// before somebody else's change, and nothing that only moves along with it.
#[test]
fn the_outline_is_what_enter_writes() {
    let line = "C4:1 E4:1 G4:1 R:1 C5:4 D4:4 F4:4";
    for (theirs, mine, enter, note) in [
        // They have changed the note before it too, or all of them
        ("C4:1 E4:1 A4:1 R:1 D5:4 D4:4 F4:4", ("C5:4", "E5:4"), "A4:1 R:1 E5:4 D4:4", (4.0, 76.0)),
        ("C4:1 E4:1 A4:0.5 R:1.5 D5:3@0.6 F4:5 F4:4", ("C5:4", "E5:4"), "R:1.5 E5:3@0.6 F4:5", (4.0, 76.0)),
        // Two notes behind it begin later
        ("C4:1 E4:1 G4:1 R:1 D5:3 D4:4 F4:4", ("C5:4", "C5:5"), "R:1 D5:5 D4:4", (4.0, 74.0)),
    ] {
        let mut room = Room::new("zoe.1", SONG);
        room.change(1, line, theirs);
        let edit = room.change(0, mine.0, mine.1);
        room.talk();
        assert!(room.hand.text.contains(theirs), "{}", room.hand.text);
        let seen = room.look(0.0);
        assert_eq!((seen.said()[0], seen.outlines.len()), ("Wren was first. Enter puts yours there.", 1), "{theirs}");
        assert_eq!(room.outlined().iter().map(|is| (is.0, is.2)).collect::<Vec<_>>(), [note], "{theirs}");
        // Something else makes it later before I press Enter
        room.change(1, "C4:1", "C4:3");
        room.talk();
        room.look(1.0);
        let later = room.outlined();
        assert_eq!(later.iter().map(|is| (is.0, is.2)).collect::<Vec<_>>(), [(note.0 + 2.0, note.1)], "{theirs}");
        room.songs[0].again(edit).unwrap().unwrap();
        room.talk();
        assert!(room.hand.text.contains(enter), "{}", room.hand.text);
        // From when to when, too
        assert!(room.notes().contains(&later[0]), "{later:?} in {:?}", room.notes());
    }
}

/// The line of my note is gone, at once or while I still think about it. Then Enter does
/// nothing, and that is said.
#[test]
fn what_has_no_place_any_more_has_no_outline() {
    let line = "C4:1 E4:1 G4:1 R:1 C5:4 D4:4 F4:4\n";
    let says = "Wren was first. Yours has no place there any more.";
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, line, "");
    let edit = room.change(0, "D4:4", "E4:4");
    room.talk();
    let seen = room.look(0.0);
    assert!(seen.said().contains(&says), "{:?}", seen.said());
    assert_eq!((room.outlined(), room.others.again()), (vec![], None));
    assert!(room.songs[0].again(edit).is_err());

    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "D4:4", "F4:3");
    let edit = room.change(0, "D4:4", "E4:4");
    room.talk();
    room.look(0.0);
    assert_eq!((room.outlined().len(), room.others.again()), (1, Some(edit)));
    room.change(1, &line.replace("D4:4", "F4:3"), "");
    room.talk();
    let seen = room.look(30.0);
    assert!(seen.said().contains(&says), "{:?}", seen.said());
    assert_eq!((room.outlined(), room.others.again()), (vec![], None));
    assert!(!room.look(60.0).said().contains(&says), "it stays for good");
}

#[test]
fn what_was_set_aside_goes_when_it_matters_no_more() {
    // Both want the same
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "C5:4", "D5:4");
    room.change(0, "C5:4", "D5:4");
    room.talk();
    assert_eq!((room.look(0.0).said(), room.others.again()), (vec!["Wren"], None));

    // Something else comes there
    room.change(1, "F4:4", "F3:4");
    room.change(0, "F4:4", "F5:4");
    room.talk();
    assert!(room.others.again().is_some());
    room.change(1, "F3:4", "G3:4");
    room.talk();
    assert_eq!(room.others.again(), None);

    // I have had time to read it, and go on
    room.change(1, "A4:4", "A3:4");
    room.change(0, "A4:4", "A5:4");
    room.talk();
    room.look(100.0);
    room.change(0, "B4:4", "B5:4");
    room.talk();
    assert!(room.others.again().is_some(), "that was too soon");
    room.look(111.0);
    room.change(0, "B5:4", "B4:4");
    room.talk();
    assert_eq!(room.others.again(), None);
}

#[test]
fn somebody_elses_is_said_more_quietly() {
    let mut room = Room::new("ada.1", SONG);
    room.change(0, "C5:4", "G5:4");
    room.change(1, "C5:4", "D5:4");
    room.talk();
    assert_eq!(room.look(0.0).said(), ["Wren, but you were first"]);
    room.change(1, "F4:4", "F3:4");
    room.change(2, "F4:4", "F5:4");
    room.talk();
    assert_eq!(room.look(1.0).said(), ["Lark", "Wren, but Lark was first"]);
    assert_eq!(room.others.again(), None);
    assert!(room.look(20.0).words.is_empty());
}

#[test]
fn what_stays_is_said_at_its_note() {
    let mut room = Room::new("ada.1", SONG);
    room.change(0, "C5:4", "G5:4");
    room.talk();
    room.change(1, "G5:4", "A5:4");
    room.talk();
    let Err(crate::live::Refused::Changed(by, at)) = room.songs[0].undo() else { panic!("it was taken back") };
    room.others.stays(&by, at, &room.hand, &room.score);
    let seen = room.look(0.0);
    assert_eq!(seen.said(), ["Wren has changed this since. Cmd-Z again for the one before."]);
    assert!(gap(seen.grounds[0], room.note(4.0)) < 12.0);
    assert!(room.look(0.1 + STAYS + FADES).words.is_empty());
}

/// It is said as long as a name stands, but doesn't go from under the pointer. It is not
/// said again for the same save, and it goes at once when there is nothing to choose.
#[test]
fn what_a_save_did_not_know_is_said_for_a_while() {
    let mut room = Room::new("ada.1", SONG);
    let edit = room.change(1, "C5:4", "G5:4");
    room.talk();
    let at = room.songs[0].text().find("G5:4").unwrap();
    let stays = [Stays { makers: vec!["wren.1".into()], edits: vec![edit], at: vec![at..at + 4] }];
    let says = format!("Wren's bar 2 stays: the file's save still had the old one. {} brings the old one back.", say::BACK);
    let stand_by = |room: &mut Room, stays: &[Stays], is_new| room.others.stand_by(stays, is_new, &room.hand, &room.score);
    let is_said = |room: &mut Room, now: f64| room.look(now).said().contains(&says.as_str());

    stand_by(&mut room, &stays, true);
    assert!(is_said(&mut room, 0.0));
    assert_eq!(room.look(0.0).said(), [says.as_str()], "the sentence says the name already");
    let r = room.others.stood[0].seen.unwrap();
    assert!(gap(r, room.note(4.0)) < 80.0, "{r:?}");
    assert_eq!((room.others.stays_at(r.center()), room.others.stays_at(room.note(4.0).center())), (Some(vec![edit]), None));
    stand_by(&mut room, &stays, false);
    assert!(is_said(&mut room, 0.5 * STAYS));
    assert!(!is_said(&mut room, 0.1 + STAYS + FADES));
    stand_by(&mut room, &stays, false);
    assert!(!is_said(&mut room, 0.2 + STAYS + FADES), "once more for the same save");

    stand_by(&mut room, &stays, true);
    assert!(is_said(&mut room, 100.0));
    room.others.pointer = Some(room.others.stood[0].seen.unwrap().center());
    for second in 1..30 {
        assert!(is_said(&mut room, 100.0 + second as f64), "gone after {second}");
    }
    stand_by(&mut room, &[], false);
    assert!(!is_said(&mut room, 130.0));
}

#[test]
fn what_stays_is_named_by_its_bars() {
    let hand = Hand::read("bpm 120\ntrack a patch=init\n(C4:1)x16\nD4:4 E4:4\n", None).unwrap();
    let place = |words: &str| {
        let at = hand.text.find(words).unwrap();
        at..at + words.len()
    };
    let says = |at: &[Range<usize>]| what_stays(at, &hand).split(". ").next().unwrap().to_string();
    let (one, more) = ("the file's save still had the old one", "the file's save still had the old ones");
    assert_eq!(says(&[place("E4:4")]), format!(" bar 6 stays: {one}"));
    assert_eq!(says(&[place("E4:4"), place("C4")]), format!(" bars 1-4 and 6 stay: {more}"));
    // (something went from there)
    let gone = place("E4:4").start;
    assert_eq!(says(&[gone..gone]), format!(" bar 6 stays: {one}"));
    assert_eq!(says(&[place("patch")]), " change stays: the file's save didn't have it");
}

#[test]
fn what_is_gone_leaves_its_outline() {
    let mut room = Room::new("zoe.1", SONG);
    let was = room.note(8.0);
    room.change(1, "D4:4", "R:4");
    room.talk();
    let seen = room.look(0.0);
    assert_eq!((seen.said(), seen.outlines.len()), (vec!["Wren"], 1));
    assert!(seen.outlines[0].center().distance(was.center()) < 8.0, "{:?} and {was:?}", seen.outlines);
    assert!(gap(seen.grounds[0], was) < 12.0);
}

/// Two take a note out at once, and each name has its own outline. Fewer rounds of a group
/// are notes that are gone, too.
#[test]
fn everyone_has_the_outlines_of_their_own_change() {
    let gone = |room: &Room, who: &str| {
        let name = room.others.names.iter().find(|name| name.who == who).unwrap();
        name.spots.iter().filter(|spot| spot.gone).map(|spot| spot.body.beat).collect::<Vec<_>>()
    };
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "D4:4", "R:4");
    room.change(2, "B4:4", "R:4");
    room.talk();
    assert_eq!((gone(&room, "wren.1"), gone(&room, "lark.1")), (vec![8.0], vec![20.0]));

    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "(BD SD)x16", "(BD SD)x14 R:4");
    room.talk();
    assert_eq!(gone(&room, "wren.1"), [28.0, 29.0, 30.0, 31.0]);
    assert_eq!((room.look(0.0).said(), room.look(0.1).outlines.len()), (vec!["Wren"], 4));

    for (text, gap, from) in [
        ("(BD SD)x16", 8..10, 0),
        ("R (BD (SD)x2)x16", 14..16, 2),
        ("R (BD (SD)x2)x16", 11..12, 6),
        ("R BD x16", 5..8, 5),
        ("BD)x16", 4..6, 4),
    ] {
        assert_eq!(with_its_group(text, gap.clone()), from..gap.end, "{text} {gap:?}");
    }
}

/// A name goes once nothing of what they did stands any more.
#[test]
fn a_name_goes_with_its_change() {
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "C5:4", "D5:4");
    room.talk();
    assert_eq!(room.look(0.0).said(), ["Wren"]);
    room.change(0, "F4:4", "F3:4");
    room.talk();
    assert_eq!(room.look(1.0).said(), ["Wren"], "that was another note");
    room.change(2, "D5:4", "E5:4");
    room.talk();
    assert_eq!(room.look(2.0).said(), ["Lark"]);
    // What was taken out comes back
    room.change(1, "D4:4", "R:4");
    room.talk();
    assert_eq!(room.look(3.0).outlines.len(), 1);
    room.change(0, "R:4", "D4:4");
    room.talk();
    let seen = room.look(4.0);
    assert_eq!((seen.said(), seen.outlines.len()), (vec!["Lark"], 0));
}

/// A change to a line that is no note stands at the beginning of its track, and one that
/// is for the whole song over it.
#[test]
fn a_track_and_the_song_have_a_place_too() {
    let mut room = Room::new("zoe.1", SONG);
    room.change(1, "gain=0.8", "gain=0.5");
    room.change(2, "bpm 120", "bpm 90");
    room.talk();
    let seen = room.look(0.0);
    assert_eq!(seen.said(), ["Wren", "Lark"]);
    let view = room.view();
    let (lane, band) = room.score.bands.iter().enumerate().find(|(_, band)| band.drums).unwrap();
    let begins = pos2(view.x(band.begins().max(0.0)), view.lane_y(lane));
    assert!(seen.grounds[0].distance_to_pos(begins) < 60.0, "{:?} and {begins:?}", seen.grounds);
    assert!(seen.grounds[1].bottom() <= STRIP, "{:?}", seen.grounds);
}

/// In the songs of this repo, wherever one is and however close: names lie on no note, on
/// no other name, and in the window, and nobody's is missing.
#[test]
fn a_name_lies_on_nothing_one_could_take() {
    let mut songs: Vec<_> = std::fs::read_dir("songs").unwrap().map(|file| file.unwrap().path()).collect();
    songs.retain(|path| path.extension().is_some_and(|e| e == "song"));
    songs.sort();
    let (mut looks, mut on_strip) = (0, 0);
    for path in songs.iter().step_by(6) {
        let text = std::fs::read_to_string(path).unwrap();
        let Ok(hand) = Hand::read(&text, path.parent()) else { continue };
        let score = Arc::new(Score::of(&hand, None, None));
        let hand = Arc::new(hand);
        let notes: Vec<&Step> = hand.steps.iter().filter(|step| notes_of(step).is_some() && step.end.is_finite()).collect();
        if notes.is_empty() {
            continue;
        }
        let ctx = egui::Context::default();
        let mut others = Others::new("me.1", &[], &hand, &score);
        for look in 0..12 {
            let closest = paint::closest(FIELD, score.end);
            let mut view = View::new(FIELD, Extent::of(&score), closest * [0.0, 0.3, 0.6, 1.0][look % 4], 1.0);
            let place = |i: usize| (i * 7919 + look * 104_729) % notes.len();
            let lane = (look * 5) % score.bands.len();
            view.go(notes[place(0)].beat - 2.0, 350.0 - lane as f32 * view.lane, 0.0, &score);
            for (i, who) in ["wren.1", "lark.1", "otter.1", "newt.1"].into_iter().enumerate() {
                others.stand(who, spots_of(notes[place(i / 2)], &score, false), None);
            }
            let mut grounds = Vec::new();
            let input = RawInput { screen_rect: Some(FIELD), ..Default::default() };
            let output = ctx.run(input, |ctx| {
                let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
                bare.show(ctx, |ui| others.draw(&ui.painter_at(FIELD), &view, &score, &[], None, look as f64));
            });
            grounds.extend(output.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Rect(r) if r.fill != Color32::TRANSPARENT => Some(r.rect),
                _ => None,
            }));
            let what = format!("{} look {look}", path.display());
            assert_eq!(grounds.len(), 4, "{what}");
            for (i, r) in grounds.iter().enumerate() {
                assert!(FIELD.contains_rect(*r), "{what}: {r:?}");
                assert!(grounds[..i].iter().all(|other| !other.intersects(*r)), "{what}: {grounds:?}");
                for (lane, band) in score.bands.iter().enumerate() {
                    let on = band.bodies.iter().find(|b| view.around(band, lane, b).intersects(*r));
                    // (over the names of the parts nothing can be taken)
                    assert!(on.is_none() || r.bottom() <= STRIP, "{what}: {r:?} on {on:?}");
                }
                on_strip += (r.bottom() <= STRIP) as usize;
            }
            looks += 1;
        }
    }
    assert!(looks > 100, "{looks}");
    println!("{looks} looks, {on_strip} of {} names in the strip", 4 * looks);
}

/// What is drawn over a full song in every frame.
#[test]
#[ignore = "a clock"]
fn how_long_it_takes() {
    let path = "songs/generative.song";
    let hand = Hand::read(&std::fs::read_to_string(path).unwrap(), None).unwrap();
    let score = Score::of(&hand, None, None);
    let view = View::new(FIELD, Extent::of(&score), 0.0, 1.0);
    let start = std::time::Instant::now();
    for _ in 0..100 {
        std::hint::black_box(super::Room::around(&view, &score, &[]));
    }
    let notes: usize = score.bands.iter().map(|band| band.bodies.len()).sum();
    println!("{notes} notes: {:.2} ms", start.elapsed().as_secs_f64() * 10.0);
}
