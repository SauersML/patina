# page-turner, lab only
set +e +o pipefail; export CARGO_TERM_COLOR=never
mkdir -p "$OUT"
said() { grep -A14 -E '^(error|warning)' "$1" | head -190; grep -E 'panicked|FAILED|^test result|looks,' -A6 "$1" | head -170; }

timeout 1500 cargo test --features editor --lib --test live_songs --test house --no-run > "$OUT/build.txt" 2>&1; build=$?
echo "build: exit $build"; said "$OUT/build.txt"
[ $build = 0 ] || exit 1
timeout 1500 cargo test --features editor --lib -- --nocapture surface:: live:: hand:: > "$OUT/small.txt" 2>&1; echo "small: exit $?"; said "$OUT/small.txt"
timeout 900 cargo test --features editor --test live_songs --test house > "$OUT/songs.txt" 2>&1; echo "live songs and the House: exit $?"; said "$OUT/songs.txt"
timeout 600 cargo test --features editor --lib -- --nocapture --ignored surface::others > "$OUT/clock.txt" 2>&1; grep 'notes:' "$OUT/clock.txt"

cat >> src/surface/others/tests.rs <<'END'

/// Only for this job: what it looks like.
#[test]
fn pictures() {
    use crate::hand::Edit;
    let out = std::path::PathBuf::from(std::env::var("OUT").unwrap());
    let text = std::fs::read_to_string("songs/the-long-way-home.song").unwrap();
    for (name, closer, scale) in [("far", 0.0, 1.0), ("far-2x", 0.0, 2.0), ("half", 0.55, 2.0), ("close", 0.8, 2.0)] {
        let mut room = Room::new("zoe.1", &text);
        let does = |room: &mut Room, who: usize, lane: usize, beat: f64, by: i32| {
            let band = &room.score.bands[lane];
            let near = band.bodies.iter().min_by(|a, b| (a.beat - beat).abs().total_cmp(&(b.beat - beat).abs())).unwrap();
            let edit = if band.drums { Edit::Out { note: None } } else { Edit::Pitch { note: 0, by } };
            let (beat, moved) = (near.beat, room.hand.edit(near.step, edit).unwrap());
            let version = room.songs[who].version();
            room.songs[who].edit(version, &moved.splices).unwrap();
            let signs = moved.steps.iter().filter_map(|k| sign(&moved.hand.steps[*k]));
            println!("PICTURE {who} on beat {beat} of {}", band.name);
            signs.map(|sign| (sign, room.songs[who].me().to_string())).collect::<Vec<_>>()
        };
        let mut glows = Vec::new();
        for beat in [40.0, 41.0, 42.0, 44.0] {
            glows.extend(does(&mut room, 1, 0, beat, 3));
            room.talk();
        }
        let lanes = room.score.bands.len();
        glows.extend(does(&mut room, 2, 2, 100.0, -5));
        room.talk();
        glows.extend(does(&mut room, 2, lanes - 2, 130.0, 4));
        room.talk();
        // and one that both want
        glows.extend(does(&mut room, 1, 0, 46.0, 2));
        does(&mut room, 0, 0, 46.0, -4);
        room.talk();
        println!("PICTURE {name}: {lanes} lanes, {} new, again {:?}", glows.len(), room.others.again());

        let file = crate::surface::tests::File::new(&format!("picture-{name}"), &room.hand.text);
        let mut page = file.page();
        (page.hand, page.score) = (Arc::clone(&room.hand), Arc::clone(&room.score));
        page.others = room.others;
        page.glow = glows.into_iter().map(|(sign, who)| (sign, crate::surface::Glow { age: 0.5, who: who.into(), yours: false })).collect();
        page.closer = closer * paint::closest(FIELD, page.score.end);
        page.from = if closer > 0.0 { 40.0 } else { 0.0 };
        page.top = if closer > 0.0 { 300.0 } else { View::new(FIELD, Extent::of(&page.score), 0.0, 1.0).rest(&page.score) };
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        let plate = ctx.load_texture("plate", crate::metal::plate(1200, 700), Default::default());
        let mut film = crate::raster::Raster::new();
        for n in 0..6 {
            let input = RawInput { screen_rect: Some(FIELD), time: Some(n as f64 * 0.03), focused: true, ..Default::default() };
            let output = ctx.run(input, |ctx| {
                let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
                bare.show(ctx, |ui| page.show(ui, Some(plate.id())));
            });
            std::thread::sleep(Duration::from_millis(200));
            film.update_textures(&output.textures_delta);
            let prims = ctx.tessellate(output.shapes, output.pixels_per_point);
            film.resize((1200.0 * scale) as usize, (700.0 * scale) as usize);
            film.clear([0x0a, 0x11, 0x14]);
            film.paint(&prims, output.pixels_per_point);
        }
        let mut ppm = format!("P6\n{} {}\n255\n", (1200.0 * scale) as usize, (700.0 * scale) as usize).into_bytes();
        ppm.extend(film.fb.chunks(4).flat_map(|c| [c[0], c[1], c[2]]));
        std::fs::write(out.join(format!("{name}.ppm")), ppm).unwrap();
    }
}
END
cat > "$HOME/png.py" <<'END'
import os, pathlib, struct, zlib
out = pathlib.Path(os.environ["OUT"])
for ppm in out.glob("*.ppm"):
    data = ppm.read_bytes()
    head, size, most, pixels = data.split(b"\n", 3)
    w, h = map(int, size.split())
    rows = b"".join(b"\0" + pixels[3 * w * y:3 * w * (y + 1)] for y in range(h))
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    ppm.with_suffix(".png").write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))
    ppm.unlink()
END
timeout 1500 cargo test --features editor --lib -- --nocapture surface::others::tests::pictures > "$OUT/pictures.txt" 2>&1; echo "pictures: exit $?"; said "$OUT/pictures.txt"; grep PICTURE "$OUT/pictures.txt"
python3 "$HOME/png.py"; ls -la "$OUT"
git checkout -q -- src
for with in "" editor plugin,editor; do
  timeout 600 cargo check --lib --no-default-features --features "$with" > "$OUT/without.txt" 2>&1; echo "without the app, with '$with': exit $?"; said "$OUT/without.txt"
done
