// WAV files, read: one reader for everything that takes a recording
// (`sample=`, `vocal=`, `wav=`, `pitch=`, `patina tune`, `feel`, `guitar-check`).

/// A WAV file: integers of 8 to 32 bits or floats of 32 or 64, behind a plain
/// or an "extensible" header. Never empty, and its rate is never 0.
pub struct Wav {
    pub rate: u32,
    /// Float files can carry numbers beyond ±1.
    pub float: bool,
    bits: usize,
    channels: usize,
    file: Vec<u8>,
    audio: std::ops::Range<usize>,
    /// The frames its header promises; 0 if it names no length
    promised: usize,
}

impl Wav {
    pub fn read(path: &str) -> Result<Self, String> {
        let file = std::fs::read(path).map_err(|e| format!("wav '{path}': {e}"))?;
        let wav = Self::parse(file).map_err(|e| format!("wav '{path}': {e}"))?;
        if let Some(how) = wav.breaks_off() {
            eprintln!("warning: wav '{path}' {how}");
        }
        Ok(wav)
    }

    fn parse(file: Vec<u8>) -> Result<Self, String> {
        if file.len() < 12 || &file[..4] != b"RIFF" || &file[8..12] != b"WAVE" {
            return Err("not a RIFF/WAVE file (AIFF, CAF, MP3 and the like: export it as WAV)".into());
        }
        let short = |i: usize| u16::from_le_bytes([file[i], file[i + 1]]);
        let long = |i: usize| u32::from_le_bytes([file[i], file[i + 1], file[i + 2], file[i + 3]]);
        let (mut fmt, mut pos) = (None, 12);
        let (audio, size) = loop {
            let body = pos + 8;
            if body > file.len() {
                return Err("no data chunk".into());
            }
            // A program writing into a pipe never learns the length and leaves
            // the largest number there; a recording that broke off is shorter
            // than it says. Both have what is there.
            let size = long(pos + 4) as usize;
            let end = body.saturating_add(size).min(file.len());
            match &file[pos..pos + 4] {
                b"fmt " if end - body >= 16 => {
                    let mut format = short(body);
                    // Extensible, what most DAWs write: the format is the
                    // first two bytes of the SubFormat GUID
                    if format == 0xFFFE && end - body >= 40 {
                        format = short(body + 24);
                    }
                    fmt = Some((format, short(body + 2), long(body + 4), short(body + 14)));
                }
                b"data" => {
                    // A recorder that crashed never came back to fill in the
                    // lengths: no sound, and a RIFF that ends right here (or
                    // is 0). An empty file with more chunks behind it says so
                    let crashed = size == 0 && long(4) as usize <= pos;
                    break (body..if crashed { file.len() } else { end }, size);
                }
                _ => {}
            }
            pos = end + (size & 1); // chunks are word-aligned
        };
        let (format, channels, rate, bits) = fmt.ok_or("data before fmt")?;
        let float = match (format, bits) {
            (1, 8 | 16 | 24 | 32) => false,
            (3, 32 | 64) => true,
            _ => {
                return Err(format!(
                    "unsupported format {format} / {bits} bits (use PCM 8/16/24/32 or float 32/64)"
                ))
            }
        };
        // Everything downstream divides by the rate
        if rate == 0 {
            return Err("sample rate is 0".into());
        }
        let (bits, channels) = (bits as usize, channels.max(1) as usize);
        // (whoever writes into a pipe leaves some number from 2 GB up)
        let promised = if size < 0x7FFF_0000 { size / (channels * bits / 8) } else { 0 };
        let wav = Self { rate, float, bits, channels, file, audio, promised };
        if wav.length() == 0 {
            return Err("empty data chunk".into());
        }
        Ok(wav)
    }

    /// In frames.
    pub fn length(&self) -> usize {
        self.audio.len() / (self.channels * self.bits / 8)
    }

    /// What to say about a recording that is shorter than its header says.
    /// (Under a hundredth of a second somebody only rounded.)
    pub fn breaks_off(&self) -> Option<String> {
        let [there, said] = [self.length(), self.promised].map(|n| n as f64 / self.rate as f64);
        (said - there >= 0.01).then(|| format!("breaks off: {there:.2} s are there, its header says {said:.2} s"))
    }

    /// Every frame in turn, one value a channel.
    pub fn frames(&self, mut each: impl FnMut(&[f32])) {
        let width = self.bits / 8;
        let mut frame = vec![0.0; self.channels];
        for bytes in self.file[self.audio.clone()].chunks_exact(width * self.channels) {
            for (x, b) in frame.iter_mut().zip(bytes.chunks_exact(width)) {
                *x = self.value(b);
            }
            each(&frame);
        }
    }

    /// All channels mixed to one.
    pub fn mono(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.length());
        self.frames(|f| out.push(f.iter().sum::<f32>() / f.len() as f32));
        out
    }

    fn value(&self, bytes: &[u8]) -> f32 {
        let x = match *bytes {
            // (eight bits have no sign: silence is 128)
            [a] => (a as f32 - 128.0) / 128.0,
            [a, b] => i16::from_le_bytes([a, b]) as f32 / 32768.0,
            [a, b, c] => i32::from_le_bytes([0, a, b, c]) as f32 / 2147483648.0,
            [a, b, c, d] if self.float => f32::from_le_bytes([a, b, c, d]),
            [a, b, c, d] => i32::from_le_bytes([a, b, c, d]) as f32 / 2147483648.0,
            [a, b, c, d, e, f, g, h] => f64::from_le_bytes([a, b, c, d, e, f, g, h]) as f32,
            _ => 0.0,
        };
        // One broken number in a float file would spread through every filter
        // behind it
        if x.is_finite() {
            x
        } else {
            0.0
        }
    }
}
