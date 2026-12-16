// The sounds within the keyboard's reach (`--keys growl,piano`), in a row on
// the top rail beside the octave: the panel's own and the tracks'. The lit one
// is what the next key plays. Without `--keys` there is no row.

use super::*;
use crate::keys::Offer;

const HEIGHT: f32 = 24.0;
/// The word in front of the names.
const LEGEND: f32 = 48.0;
/// A longer name is cut short; the hover text has all of it.
const CELL_MAX: f32 = 110.0;

/// Draw the row. Returns the channel of the sound that was clicked.
pub(super) fn row(ui: &mut egui::Ui, offers: &[Offer], playing: u16) -> Option<u16> {
    let panel = std::iter::once(("panel", 0, None));
    let tracks = offers.iter().map(|o| (o.name.as_str(), o.channel, o.caution));
    let cells = panel.chain(tracks);
    let width = |name: &str| (22.0 + name.chars().count() as f32 * 7.2).min(CELL_MAX);
    // Many names share the room there is
    let wanted: f32 = cells.clone().map(|c| width(c.0)).sum();
    let room = ui.available_width() - LEGEND - 24.0;
    let scale = (room / wanted).clamp(0.1, 1.0);

    ui.add_space(12.0);
    let size = vec2(LEGEND + wanted * scale + 4.0, HEIGHT);
    let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(bar, CornerRadius::same(6), INSET);
    painter.rect_stroke(
        bar,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, WELL_LINE),
        egui::StrokeKind::Inside,
    );
    painter.text(
        pos2(bar.left() + 10.0, bar.center().y),
        Align2::LEFT_CENTER,
        tracked("keys"),
        FontId::proportional(9.0),
        TXT_LOW,
    );

    let mut clicked = None;
    let mut x = bar.left() + LEGEND;
    for (name, channel, caution) in cells {
        let w = width(name) * scale;
        let cell = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(w, HEIGHT - 6.0));
        x += w;
        let response = ui.interact(cell, ui.id().with(("keys", channel)), Sense::click());
        let lit = channel == playing;
        if lit {
            gloss_fill(&painter, cell, 5.0);
        }
        let color = if lit {
            TOUCH_INK
        } else if response.hovered() {
            WELL_TXT_HOVER
        } else {
            WELL_TXT
        };
        let mut text = egui::text::LayoutJob::simple_singleline(
            name.to_string(),
            FontId::proportional(10.5),
            color,
        );
        text.wrap = egui::text::TextWrapping::truncate_at_width(w - 8.0);
        let text = painter.layout_job(text);
        painter.galley(cell.center() - text.size() / 2.0, text, color);
        if response.clicked() {
            clicked = Some(channel);
        }
        let mut hint = match channel {
            0 => "the next keys play the panel's own sound".to_string(),
            _ => format!(
                "the next keys play the song's {name}, with the song's settings: \
                 the oscillator, filter and envelope knobs here set the panel's sound"
            ),
        };
        if let Some(caution) = caution {
            hint = format!("{hint} · {caution}");
        }
        response.on_hover_text(hint);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;
    use crate::song::{parse_song_text, Player};

    fn window(ctx: &egui::Context, ui: &mut SynthUI, width: f32, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, WINDOW[1]))),
            focused: true,
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| ui.update(ctx))
    }

    /// Where the window writes `word`.
    fn find(output: &egui::FullOutput, word: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == word => Some(s.shape.visual_bounding_rect()),
            _ => None,
        })
    }

    #[test]
    fn a_click_gives_the_next_keys_another_sound() {
        let mut song = parse_song_text(
            "track growl additive\n  A2:1\ntrack grand piano\n  A3:1\ntrack lead\n  A4:1\n",
        )
        .unwrap();
        let sounds = keys::twins(&mut song, "growl,grand").unwrap();
        let mut vm = VoiceManager::new(48000.0, 10);
        let _player = Player::new(&mut vm, song);
        keys::open(sounds, &mut vm);
        let [growl, grand] = [0, 1].map(|i| vm.keys_offers()[i].channel);
        let vm = Arc::new(Mutex::new(vm));
        let mut ui = SynthUI::new(Arc::clone(&vm));
        for width in [WINDOW[0], 1350.0] {
            let ctx = egui::Context::default();
            window(&ctx, &mut ui, width, vec![]);
            for (word, channel) in [("grand", grand), ("panel", 0), ("growl", growl)] {
                let pos = find(&window(&ctx, &mut ui, width, vec![]), word)
                    .unwrap_or_else(|| panic!("no `{word}` in a window {width} wide"))
                    .center();
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                window(&ctx, &mut ui, width, vec![egui::Event::PointerMoved(pos)]);
                window(&ctx, &mut ui, width, vec![button(true)]);
                window(&ctx, &mut ui, width, vec![button(false)]);
                assert_eq!(vm.lock().keys_channel(), channel, "clicked `{word}`");
            }
        }
    }

    #[test]
    fn without_keys_there_is_no_row() {
        let vm = Arc::new(Mutex::new(VoiceManager::new(48000.0, 10)));
        let mut ui = SynthUI::new(vm);
        let ctx = egui::Context::default();
        window(&ctx, &mut ui, WINDOW[0], vec![]);
        let output = window(&ctx, &mut ui, WINDOW[0], vec![]);
        assert!(find(&output, &tracked("Patina")).is_some());
        assert!(find(&output, &tracked("keys")).is_none());
    }
}
