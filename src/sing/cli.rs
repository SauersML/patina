// `patina sing`: a take from a file becomes a line in a song, the same way as one that is
// sung into the window.

use super::{hear, Take};
use crate::drums::DrumVoice;
use crate::hand::Hand;
use crate::tune::desk;
use std::path::Path;

pub const USAGE: &str = "\
patina sing: what was sung, tapped or done with the mouth becomes notes in a song

USAGE:
    patina sing <song.song> <take.wav> --track NAME [options...]

It is one new line under the track, in the key and on the beat of the song unless it was
sung otherwise.

OPTIONS:
    --track NAME   whose notes they are; on a drum track they are drums
    --at PLACE     the beat on which the take begins: 16, or m5 for bar 5 (the start)
    --late MS      how late the take is as a whole, if that is known; what is left of it
                   is found out
    --drum NAME    a drum track: if all hits sound alike, they are this one (SD)
    --speakers     the song came from loudspeakers while the take was made: what it played
                   is taken out
    --print        only say the line, and leave the song as it is
";

pub fn cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return if args.is_empty() { Err("sing needs a song and a take (.wav)".into()) } else { Ok(()) };
    }
    let mut files: Vec<&str> = Vec::new();
    let (mut track, mut at, mut late, mut drum) = (None, "0", 0.0, None);
    let (mut speakers, mut print) = (false, false);
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or_else(|| format!("{word} needs a value"));
        match word {
            "--track" => track = Some(value()?),
            "--at" => at = value()?,
            "--late" => late = value()?.parse::<f64>().map_err(|_| "--late needs milliseconds")? / 1000.0,
            "--drum" => {
                let name = value()?;
                let voice = DrumVoice::from_name(name).ok_or_else(|| format!("there is no drum {name}"))?;
                drum = Some(voice.gm_note() as i32);
            }
            "--speakers" => speakers = true,
            "--print" => print = true,
            _ if word.starts_with("--") => return Err(format!("sing: unknown option '{word}' (patina sing --help)")),
            _ => files.push(word),
        }
    }
    let [song, wav] = files[..] else { return Err("sing needs a song and a take (.wav)".into()) };
    let track = track.ok_or("whose notes are they? --track NAME")?;
    let path = Path::new(song);
    let text = desk::read(path)?;
    let hand = Hand::read(&text, path.parent())?;
    let clock = &hand.song.clock;
    let beat = at.parse::<f64>().ok().filter(|b| *b >= 0.0).or_else(|| clock.bars.beat(at));
    let beat = beat.ok_or_else(|| format!("--at {at}: write a beat (16) or a bar (m5)"))?;
    let from = clock.time_of.as_ref().map_or(0.0, |time_of| time_of(beat));

    let take = crate::sampler::load_wav_stereo(wav)?;
    let x = crate::tune::mono_of(&take.left, &take.right);
    let played: Option<(Vec<f32>, Vec<f32>)> = speakers.then(|| {
        let song = crate::song::render_offline(&hand.song, take.rate as f32);
        song.skip((from * take.rate as f64) as usize).take(x.len()).unzip()
    });
    let played = played.as_ref().map(|(left, right)| [left.as_slice(), right.as_slice()]);
    let heard = hear(&hand, &Take { x: &x, rate: take.rate, played, from, late }, track, drum)?;
    eprintln!("(all of it was {:.0} ms late, and stands on the beat now)", 1e3 * heard.late);
    let line = hand.write_line(track, &heard.tones)?;
    line.splices.iter().for_each(|s| println!("{}", s.new.trim()));
    if print {
        return Ok(());
    }
    if desk::read(path)? != text {
        return Err(format!("{song} has been changed meanwhile: once more, please"));
    }
    desk::write(path, &line.hand.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sing::tests::voice;
    use crate::tune::cli::write_wav;

    #[test]
    fn a_take_is_one_line_in_the_file() {
        // (in two containers two programs may have the same number)
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("patina-sing-{}-{now}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (song, wav) = (dir.join("a.song"), dir.join("a.wav"));
        let text = "bpm 120\ntrack chords\n[C4 E4 G4]:16\ntrack lead\n";
        std::fs::write(&song, text).unwrap();
        let x = voice(&[(0.5, 0.45, 60.0), (1.0, 0.45, 64.0), (1.5, 0.97, 67.0)], 2.7);
        write_wav(wav.to_str().unwrap(), &x, &x, 24000).unwrap();
        let sing = |more: &[&str]| {
            let args = [song.to_str().unwrap(), wav.to_str().unwrap(), "--track", "lead", "--at", "4"];
            let args: Vec<String> = args.iter().chain(more).map(|arg| arg.to_string()).collect();
            cli(&args).unwrap();
            std::fs::read_to_string(&song).unwrap()
        };
        assert_eq!(sing(&["--print"]), text);
        // (nothing came from loudspeakers, so there is nothing to take out)
        for more in [&[][..], &["--speakers"]] {
            assert_eq!(sing(more), format!("{text}>5 C4:1 E4:1 G4:2\n"));
            std::fs::write(&song, text).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
