# strips.py: put a test into src/listen.rs (in the lab only) that writes every track, as `listen` hears it, to a WAV: after its strip, before reverb and compressor.
p = 'src/listen.rs'
s = open(p).read()
mark = '    const SECONDS: usize = 16;\n'
assert s.count(mark) == 1
s = s.replace(mark, mark + '''
    #[test]
    fn strips_to_files() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
        let dir = var("STRIPS_DIR");
        std::fs::create_dir_all(&dir).unwrap();
        let mut song = crate::song::load_song(&var("STRIPS_SONG")).unwrap();
        let cut = Audition { range: Some(var("STRIPS_RANGE")), ..Audition::default() }.cut(&mut song).unwrap();
        let mut tracks: Vec<(String, u16)> = Vec::new();
        for (name, channel) in &song.tracks {
            if *channel != MIX_CHANNEL && !tracks.iter().any(|t| t.1 == *channel) {
                tracks.push((name.clone(), *channel));
            }
        }
        let channels: Vec<u16> = tracks.iter().map(|t| t.1).collect();
        let mut strips: Vec<Vec<(f32, f32)>> = vec![Vec::new(); tracks.len()];
        let (mut off, mut loud) = (0.0f32, 0.0f32);
        play(&song, &channels, &cut, None, |block| {
            for (i, dry) in block.dry.iter().enumerate() {
                let sum: f32 = block.strips.iter().map(|s| s[i].0).sum();
                (off, loud) = (off.max((sum - dry.0).abs()), loud.max(dry.0.abs()));
            }
            strips.iter_mut().zip(block.strips).for_each(|(all, new)| all.extend(new));
        });
        println!("{} tracks, {} frames; their sum is off the desk's by {off:e} at most, the desk's peak is {loud}", tracks.len(), strips[0].len());
        for ((name, _), x) in tracks.iter().zip(&strips) {
            let bytes = x.len() as u32 * 8;
            let mut w = Vec::with_capacity(bytes as usize + 44);
            w.extend(b"RIFF");
            w.extend((36 + bytes).to_le_bytes());
            w.extend(b"WAVEfmt ");
            w.extend(16u32.to_le_bytes());
            // (32-bit floats, two channels)
            w.extend(3u16.to_le_bytes());
            w.extend(2u16.to_le_bytes());
            w.extend(48000u32.to_le_bytes());
            w.extend((48000u32 * 8).to_le_bytes());
            w.extend(8u16.to_le_bytes());
            w.extend(32u16.to_le_bytes());
            w.extend(b"data");
            w.extend(bytes.to_le_bytes());
            x.iter().for_each(|(l, r)| {
                w.extend(l.to_le_bytes());
                w.extend(r.to_le_bytes());
            });
            std::fs::write(format!("{dir}/{name}.wav"), w).unwrap();
        }
    }
''')
open(p, 'w').write(s)
