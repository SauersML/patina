// `patina sing`: a take from a file becomes a line in a song, the same way as one that is
// sung into the window.

use super::{hear, Take};
use crate::drums::DrumVoice;
use crate::hand::{Hand, Splice};
use crate::live::house::House;
use crate::tune::desk;
use std::path::Path;
use std::time::{Duration, Instant};

/// The file has the line by then, whoever keeps it.
const PATIENCE: Duration = Duration::from_secs(5);

pub const USAGE: &str = "\
patina sing: what was sung, tapped or done with the mouth becomes notes in a song

USAGE:
    patina sing <song.song> <take.wav> --track NAME [options...]

It is one new line under the track, in the key and on the beat of the song unless it was
sung otherwise. Whoever has the song open sees it at once.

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
    let house = House::open(path, None)?;
    let news = house.news(0);
    let hand = Hand::read(&news.text, path.parent())?;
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
    put_in(house, news.version, &line.splices, path)
}

/// Into everybody's song, and wait until its file has it too.
pub(crate) fn put_in(house: House, version: usize, splices: &[Splice], path: &Path) -> Result<(), String> {
    house.edit(version, splices).map_err(|refused| refused.to_string())?;
    let since = Instant::now();
    // (it isn't there for an instant while somebody saves it)
    while desk::read(path).ok().as_ref() != Some(&house.news(version).text) {
        if since.elapsed() > PATIENCE {
            let why = house.trouble().unwrap_or_else(|| "nobody writes it there".into());
            return Err(format!("{} doesn't have the line: {why}", path.display()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sing::tests::voice;
    use crate::tune::cli::write_wav;

    /// Somebody has the song open while a take is sung into its file: it is one change for
    /// them, and one that can be taken back.
    #[test]
    fn a_take_is_one_change_for_everybody() {
        // (in two containers two programs may have the same number)
        let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("patina-sing-{}-{now}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (song, wav) = (dir.join("a.song"), dir.join("a.wav"));
        let text = "bpm 120\ntrack chords\n[C4 E4 G4]:16\ntrack lead\n";
        std::fs::write(&song, text).unwrap();
        let x = voice(&[(0.5, 0.45, 60.0), (1.0, 0.45, 64.0), (1.5, 0.97, 67.0)], 2.7);
        write_wav(wav.to_str().unwrap(), &x, &x, 24000).unwrap();
        let theirs = House::open(&song, Some("lark")).unwrap();
        let before = theirs.version();

        let args = [song.to_str().unwrap(), wav.to_str().unwrap(), "--track", "lead", "--at", "4"].map(str::to_string);
        cli(&args).unwrap();
        let new = format!("{text}>5 C4:1 E4:1 G4:2\n");
        assert_eq!(std::fs::read_to_string(&song).unwrap(), new);
        let since = Instant::now();
        while theirs.news(0).text != new {
            assert!(since.elapsed() < PATIENCE, "they never heard of it: {}", theirs.news(0).text);
            std::thread::sleep(Duration::from_millis(5));
        }
        let changes = theirs.news(before).changes;
        assert!(changes.len() == 1 && !changes[0].yours, "{changes:?}");
        theirs.take_back(changes[0].edit).unwrap();
        assert_eq!(theirs.news(0).text, text);
        drop(theirs);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
