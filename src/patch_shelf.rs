// The shelf the sounds stand on: a row with the name of the one that plays,
// one before and one after it, and a sheet with all of them, by family. The
// app and the plugin draw the same shelf. Where the sounds come from, and what
// choosing one does, is theirs.

use egui::text::{LayoutJob, TextWrapping};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Shape, Stroke};
use std::borrow::Cow;
use std::sync::Arc;

use crate::panel::{well, BG2_HOVER, TOUCH, TOUCH_HI, TOUCH_TXT, TXT, TXT_LOW, TXT_MID, WELL_TXT};
use crate::patches::FAMILIES;

/// A sound on the shelf.
pub struct Sound<'a> {
    pub name: Cow<'a, str>,
    /// One of `FAMILIES`, or any other word: those come after them. Empty: it
    /// stands first, alone.
    pub family: &'a str,
    /// A sentence to read while the mouse is on it.
    pub about: &'a str,
}

/// What a sound is called that somebody changed and left. Stand it right after
/// the one it began as, with the same family: then a step back leads to it.
pub fn yours(began: &str) -> String {
    format!("your {began}")
}

/// What the sound called `name` began as.
pub fn began(name: &str) -> &str {
    name.strip_prefix("your ").unwrap_or(name)
}

/// What the player did with the shelf in this frame: places in its list.
#[derive(Default)]
pub struct Touched {
    pub picked: Option<usize>,
    /// The mouse is on it.
    pub pointed: Option<usize>,
    /// It was clicked: the time to look for new sounds.
    pub used: bool,
}

const LINE: f32 = 22.0;
const COLUMN: f32 = 150.0;
/// Room for the sentence below the columns.
const FOOT: f32 = 44.0;

/// Draw the row into `rect`, and the sheet if it is open. `name` is what
/// plays, and may be a sound that is not on the shelf; `changed` says that what
/// plays is no longer quite that.
pub fn row(
    ui: &mut egui::Ui,
    rect: Rect,
    sounds: &[Sound],
    chosen: Option<usize>,
    name: Option<&str>,
    changed: bool,
) -> Touched {
    let mut touched = Touched::default();
    let id = ui.id().with("shelf");
    let order = by_family(sounds);
    well(ui.painter(), rect);
    let (before, rest) = rect.split_left_right_at_x(rect.left() + 28.0);
    let (middle, after) = rest.split_left_right_at_x(rect.right() - 28.0);
    for (arrow, step, tip) in [(before, -1, -1.0), (after, 1, 1.0)] {
        let response = ui.interact(arrow, id.with(step), Sense::click());
        let color = if response.hovered() { TXT } else { WELL_TXT };
        let points = [(-2.5, -5.0), (2.5, 0.0), (-2.5, 5.0)];
        let points = points.map(|(x, y)| arrow.center() + vec2(x * tip, y));
        let line = Shape::line(points.to_vec(), Stroke::new(1.8_f32, color));
        ui.painter().add(line);
        touched.used |= response.clicked();
        if response.clicked() && !order.is_empty() {
            let now = order.iter().position(|&i| Some(i) == chosen);
            let next = now.map_or(0, |now| now as i32 + step);
            touched.picked = Some(order[next.rem_euclid(order.len() as i32) as usize]);
        }
    }

    let response = ui.interact(middle, id.with("name"), Sense::click());
    let color = match (name.is_some() && !changed, response.hovered()) {
        (_, true) => TOUCH_HI,
        (true, false) => TOUCH_TXT,
        (false, false) => TXT,
    };
    let name = name.unwrap_or("Choose a sound");
    // (cut short, it still begins with "from")
    let words = match changed {
        true => format!("from {name}"),
        false => name.to_string(),
    };
    let words = fit(ui.painter(), words, 16.0, color, middle.width());
    let response = match (changed, words.elided) {
        (true, _) => response.on_hover_text(format!("It began as {name} and is different now.")),
        (false, true) => response.on_hover_text(name),
        (false, false) => response,
    };
    ui.painter()
        .galley(middle.center() - words.size() / 2.0, words, color);
    let popup = id.with("sheet");
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
        touched.used = true;
    }
    let close = egui::PopupCloseBehavior::CloseOnClick;
    egui::popup_below_widget(ui, popup, &response, close, |ui| {
        // All the room below the row, less its frame and a little air (a popup
        // has 400 otherwise)
        let most = ui.ctx().screen_rect().bottom() - rect.bottom() - 24.0;
        ui.set_max_height(most);
        ui.spacing_mut().item_spacing.y = 0.0;
        let talks = sounds.iter().any(|sound| !sound.about.is_empty());
        let most = if talks { most - FOOT } else { most };
        let shown = egui::ScrollArea::vertical()
            .max_height(most)
            .show(ui, |ui| {
                sheet(ui, most, sounds, &order, chosen, &mut touched)
            });
        if !talks {
            return;
        }
        // The sentence stands below what scrolls: it is always in view
        let size = vec2(shown.inner, FOOT);
        let (foot, _) = ui.allocate_exact_size(size, Sense::hover());
        if let Some(i) = touched.pointed.or(chosen) {
            let about = sounds[i].about.to_string();
            let font = FontId::proportional(14.0);
            let about = ui.painter().layout(about, font, TXT, size.x - 16.0);
            ui.painter().galley(foot.min + vec2(8.0, 8.0), about, TXT);
        }
    });
    touched
}

/// All the sounds, in columns no higher than `most` as long as they fit side by
/// side. Returns how wide it is.
fn sheet(
    ui: &mut egui::Ui,
    most: f32,
    sounds: &[Sound],
    order: &[usize],
    chosen: Option<usize>,
    touched: &mut Touched,
) -> f32 {
    // Each family under its name; one too long for a column goes on in the next
    let tall = ((most / LINE) as usize).max(2);
    let mut blocks: Vec<(&str, &[usize])> = Vec::new();
    for family in order.chunk_by(|&a, &b| sounds[a].family == sounds[b].family) {
        let heading = sounds[family[0]].family;
        let first = tall - !heading.is_empty() as usize;
        let (family, more) = family.split_at(first.min(family.len()));
        blocks.push((heading, family));
        blocks.extend(more.chunks(tall).map(|more| ("", more)));
    }
    let lines = |&(heading, family): &(&str, &[usize])| family.len() + !heading.is_empty() as usize;
    let heights: Vec<usize> = blocks.iter().map(lines).collect();
    let room = ((ui.ctx().screen_rect().width() - 60.0) / COLUMN) as usize;
    let places = columns(&heights, room.max(1));
    let wide = places.last().map_or(1, |&(column, _)| column + 1);
    let ends = places.iter().zip(&heights);
    let high = ends.map(|(&(_, line), h)| line + h).max().unwrap_or(0);
    let size = vec2(wide as f32 * COLUMN, high as f32 * LINE);
    let (sheet, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();

    for (&(heading, family), (column, mut line)) in blocks.iter().zip(places) {
        let mut cell = || {
            let corner = vec2(column as f32 * COLUMN, line as f32 * LINE);
            line += 1;
            Rect::from_min_size(sheet.min + corner, vec2(COLUMN - 6.0, LINE))
        };
        let left = |cell: Rect| pos2(cell.left() + 8.0, cell.center().y);
        if !heading.is_empty() {
            let mut letters = heading.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            let heading: String = first.into_iter().chain(letters).collect();
            let font = FontId::proportional(13.0);
            painter.text(left(cell()), Align2::LEFT_CENTER, heading, font, TXT_LOW);
        }
        for &i in family {
            let cell = cell();
            let response = ui.interact(cell, ui.id().with(i), Sense::click());
            if response.hovered() {
                painter.rect_filled(cell, CornerRadius::same(5), BG2_HOVER);
                touched.pointed = Some(i);
            }
            if response.clicked() {
                touched.picked = Some(i);
            }
            let color = match (chosen == Some(i), response.hovered()) {
                (true, _) => TOUCH,
                (false, true) => TXT,
                (false, false) => TXT_MID,
            };
            let name = sounds[i].name.to_string();
            let name = fit(painter, name, 15.0, color, cell.width() - 12.0);
            let corner = left(cell) - vec2(0.0, name.size().y / 2.0);
            painter.galley(corner, name, color);
        }
    }
    size.x
}

/// One line of letters, cut short where the room ends: a name can be a file's.
fn fit(
    painter: &egui::Painter,
    words: String,
    size: f32,
    color: Color32,
    room: f32,
) -> Arc<egui::Galley> {
    let mut line = LayoutJob::simple_singleline(words, FontId::proportional(size), color);
    line.wrap = TextWrapping::truncate_at_width(room);
    painter.layout_job(line)
}

/// The sounds as they stand on the shelf: by family, and in a family as they
/// came.
fn by_family(sounds: &[Sound]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sounds.len()).collect();
    order.sort_by_key(|&i| {
        let family = sounds[i].family;
        let known = FAMILIES.iter().position(|&f| f == family);
        (!family.is_empty(), known.unwrap_or(FAMILIES.len()), family)
    });
    order
}

/// Stand blocks of so many lines in at most `most` columns, in their order,
/// with a line between two of them, and no column longer than it has to be:
/// the column and the first line of each.
fn columns(blocks: &[usize], most: usize) -> Vec<(usize, usize)> {
    let longest = blocks.iter().copied().max().unwrap_or(0);
    let all = blocks.iter().sum::<usize>() + blocks.len();
    let mut places = Vec::new();
    for limit in longest..=all {
        places.clear();
        let (mut column, mut next) = (0, 0);
        for &lines in blocks {
            if next > 0 && next + lines > limit {
                (column, next) = (column + 1, 0);
            }
            places.push((column, next));
            next += lines + 1;
        }
        if column < most {
            break;
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound<'a>(name: &'a str, family: &'a str) -> Sound<'a> {
        let about = "It says something about itself, in a sentence that is not short.";
        Sound {
            name: name.into(),
            family,
            about,
        }
    }

    #[test]
    fn families_stand_together_in_their_order() {
        let sounds = [
            sound("mine", "yours"),
            sound("Ember", "pad"),
            sound("Fathom", "bass"),
            sound("Init", ""),
            sound("Aurora", "pad"),
            sound("Basement", "bass"),
        ];
        let order = by_family(&sounds);
        let names: Vec<_> = order.iter().map(|&i| &*sounds[i].name).collect();
        let want = ["Init", "Fathom", "Basement", "Ember", "Aurora", "mine"];
        assert_eq!(names, want);
    }

    #[test]
    fn columns_are_as_short_as_they_can_be() {
        assert!(columns(&[], 3).is_empty());
        assert_eq!(columns(&[4, 4, 4], 1), [(0, 0), (0, 5), (0, 10)]);
        assert_eq!(columns(&[4, 4, 4], 3), [(0, 0), (1, 0), (2, 0)]);
        assert_eq!(columns(&[2, 3, 6, 1], 2), [(0, 0), (0, 3), (1, 0), (1, 7)]);
    }

    /// One frame of a small app that has nothing but the shelf.
    fn frame(
        ctx: &egui::Context,
        sounds: &[Sound],
        playing: (Option<usize>, &str, bool),
        rect: Rect,
        button: Option<(egui::Pos2, bool)>,
    ) -> (Vec<egui::epaint::ClippedShape>, Touched) {
        let mut input = egui::RawInput {
            screen_rect: Some(SCREEN),
            ..Default::default()
        };
        if let Some((pos, pressed)) = button {
            input.events.push(egui::Event::PointerMoved(pos));
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut touched = Touched::default();
        let (chosen, name, changed) = playing;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let now = row(ui, rect, sounds, chosen, Some(name), changed);
                // (egui may run a frame twice to settle its sizes)
                touched.picked = touched.picked.or(now.picked);
                touched.used |= now.used;
            });
        });
        (output.shapes, touched)
    }

    /// The app's smallest window.
    const SCREEN: Rect = Rect {
        min: pos2(0.0, 0.0),
        max: pos2(1000.0, 624.0),
    };

    /// Ninety sounds are all in view in the smallest window, and a click on
    /// one picks it: in ten families, and in one.
    #[test]
    fn a_full_shelf_is_all_in_view() {
        all_in_view(|i| FAMILIES[(i + 1) / 9]);
        all_in_view(|_| "yours");
    }

    fn all_in_view(family: impl Fn(usize) -> &'static str) {
        let names: Vec<String> = (0..90).map(|i| format!("Sound number {i}")).collect();
        let sounds: Vec<Sound> = (0..90).map(|i| sound(&names[i], family(i))).collect();
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(600.0, 12.0), vec2(300.0, 34.0));
        let playing = (Some(3), "Sound number 3", false);
        let click = |at| {
            frame(&ctx, &sounds, playing, rect, Some((at, true)));
            frame(&ctx, &sounds, playing, rect, Some((at, false))).1
        };
        let look = || frame(&ctx, &sounds, playing, rect, None).0;
        look();
        assert!(click(rect.center()).used);
        look();
        look();
        let mut places = std::collections::HashMap::new();
        for clipped in &look() {
            if let Shape::Text(text) = &clipped.shape {
                let at = clipped.shape.visual_bounding_rect();
                let words = text.galley.text().to_string();
                let seen = clipped.clip_rect.intersect(SCREEN);
                assert!(seen.contains_rect(at), "`{words}` is at {at:?}");
                places.insert(words, at.center());
            }
        }
        for name in &names {
            assert!(places.contains_key(name), "`{name}` is not on the sheet");
        }
        assert_eq!(click(places["Sound number 77"]).picked, Some(77));
    }

    /// In a narrow row a long name leaves the arrows alone, and the row still
    /// says that the sound is no longer that one.
    #[test]
    fn a_narrow_row_keeps_its_arrows_free() {
        let rect = Rect::from_min_size(pos2(600.0, 12.0), vec2(168.0, 34.0));
        let playing = (None, "a name somebody gave a file one night", true);
        let ctx = egui::Context::default();
        frame(&ctx, &[], playing, rect, None);
        let shapes = frame(&ctx, &[], playing, rect, None).0;
        let name = shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(text) => Some((text.galley.text().to_string(), s.shape.clone())),
            _ => None,
        });
        let (words, shape) = name.unwrap();
        assert!(words.starts_with("from a name"), "{words}");
        let at = shape.visual_bounding_rect();
        assert!(rect.shrink2(vec2(27.0, 0.0)).contains_rect(at), "{at:?}");
    }

    #[test]
    fn the_arrows_go_round_the_families() {
        let sounds = [
            sound("Ember", "pad"),
            sound("Fathom", "bass"),
            sound("Init", ""),
        ];
        let rect = Rect::from_min_size(pos2(600.0, 12.0), vec2(300.0, 34.0));
        let ctx = egui::Context::default();
        let mut now = 2;
        let mut steps = Vec::new();
        for _ in 0..3 {
            let playing = (Some(now), &*sounds[now].name, false);
            let at = rect.right_center() - vec2(14.0, 0.0);
            frame(&ctx, &sounds, playing, rect, None);
            frame(&ctx, &sounds, playing, rect, Some((at, true)));
            let after = frame(&ctx, &sounds, playing, rect, Some((at, false))).1;
            now = after.picked.expect("a step to the next sound");
            steps.push(&*sounds[now].name);
        }
        assert_eq!(steps, ["Fathom", "Ember", "Init"]);
    }
}
