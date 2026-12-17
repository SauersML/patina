// `patina hum`: a take from a file becomes a line in a song, the same way as one that is
// sung into the window.

use super::{hear, Take};
use crate::drums::DrumVoice;
use crate::hand::Hand;
use crate::tune::desk;
use std::path::Path;

pub const USAGE: &str = "\
patina hum: what was sung, tapped or done with the mouth becomes notes in a song

USAGE:
    patina hum <song.song> <take.wav> --track NAME [options...]

It is one new line under the track, in the key and on the beat of the song unless it was
sung otherwise.

OPTIONS:
    --track NAME   whose notes they are; on a drum track they are drums
    --at PLACE     the beat on which the take begins: 16, or m5 for bar 5 (the start)
    --late MS      how late the take is as a whole, if that is known; what is left of it
                   is found out
    --drum NAME    a drum track: if all hits sound alike, they are this one (SD)
    --print        only say the line, and leave the song as it is
";

pub fn cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return if args.is_empty() { Err("hum needs a song and a take (.wav)".into()) } else { Ok(()) };
    }
    let mut files: Vec<&str> = Vec::new();
    let (mut track, mut at, mut late, mut drum, mut print) = (None, "0", 0.0, None, false);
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
            "--print" => print = true,
            _ if word.starts_with("--") => return Err(format!("hum: unknown option '{word}' (patina hum --help)")),
            _ => files.push(word),
        }
    }
    let [song, wav] = files[..] else { return Err("hum needs a song and a take (.wav)".into()) };
    let track = track.ok_or("whose notes are they? --track NAME")?;
    let path = Path::new(song);
    let hand = Hand::read(&desk::read(path)?, path.parent())?;
    let clock = &hand.song.clock;
    let beat = at.parse::<f64>().ok().filter(|b| *b >= 0.0).or_else(|| clock.bars.beat(at));
    let beat = beat.ok_or_else(|| format!("--at {at}: write a beat (16) or a bar (m5)"))?;
    let from = clock.time_of.as_ref().map_or(0.0, |time_of| time_of(beat));

    let take = crate::sampler::load_wav_stereo(wav)?;
    let x = crate::tune::mono_of(&take.left, &take.right);
    let heard = hear(&hand, &Take { x: &x, rate: take.rate, played: None, from, late }, track, drum)?;
    let line = hand.write_line(track, &heard.tones)?;
    line.splices.iter().for_each(|s| println!("{}", s.new.trim()));
    if print {
        return Ok(());
    }
    desk::write(path, &line.hand.text)
}
