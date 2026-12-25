//! Plays a recording as if it were a radio.

use crate::now_ms;
use anyhow::{Context, bail, ensure};
use cq_proto::{Epoch, Iq, IqChunk, IqSource, SourceError};
use std::{
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};

const SAMPLE_BYTES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    RealTime,
    /// As fast as the reader takes it, for tests.
    Fast,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub pace: Pace,
    /// Start over at the end. Positions keep counting up.
    pub repeat: bool,
}

/// Interleaved little-endian i16 I/Q.
pub struct FileSource {
    file: File,
    options: Options,
    epoch: Epoch,
    started: Option<Instant>,
    next: u64,
    /// 10 ms of raw samples.
    bytes: Vec<u8>,
}

impl FileSource {
    /// Open a recording named like `80m-3750kHz-500k.cs16`.
    pub fn open(path: &Path, options: Options) -> anyhow::Result<Self> {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let (center_hz, rate) = band_from_name(name)
            .with_context(|| format!("{name:?} doesn't give its frequency and rate, as in 80m-3750kHz-500k.cs16"))?;
        Self::open_as(path, center_hz, rate, options)
    }

    pub fn open_as(path: &Path, center_hz: f64, rate: u32, options: Options) -> anyhow::Result<Self> {
        ensure!(rate > 0 && center_hz.is_finite(), "a recording needs a frequency and a sample rate");
        let file = File::open(path).with_context(|| format!("can't open {}", path.display()))?;
        if file.metadata()?.len() < SAMPLE_BYTES as u64 {
            bail!("{} is empty", path.display());
        }
        let bytes = vec![0; (rate as usize / 100).max(1) * SAMPLE_BYTES];
        let epoch = Epoch { id: 0, center_hz, rate, started_ms: 0 };
        Ok(Self { file, options, epoch, started: None, next: 0, bytes })
    }

    /// Fill the buffer as far as the file goes and return the whole samples in
    /// bytes. A cut-off last sample is ignored.
    fn fill(&mut self) -> std::io::Result<usize> {
        let mut filled = 0;
        while filled < self.bytes.len() {
            match self.file.read(&mut self.bytes[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(filled / SAMPLE_BYTES * SAMPLE_BYTES)
    }
}

impl IqSource for FileSource {
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        let own = self.epoch;
        if center_hz != own.center_hz || rate != own.rate {
            return Err(SourceError::Unsupported(format!(
                "this recording only has {:.0} kHz at {} samples per second",
                own.center_hz / 1000.0,
                own.rate
            )));
        }
        // Nothing read yet means the first chunk already starts a new epoch.
        if self.started.take().is_some() {
            self.epoch.id += 1;
            self.next = 0;
        }
        Ok(())
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let failed = |e: std::io::Error| SourceError::Lost(format!("can't read the recording: {e}"));
        let mut len = self.fill().map_err(failed)?;
        if len == 0 && self.options.repeat {
            self.file.seek(SeekFrom::Start(0)).map_err(failed)?;
            len = self.fill().map_err(failed)?;
        }
        if len == 0 {
            return Err(SourceError::Ended);
        }
        let samples: Vec<Iq> = self.bytes[..len]
            .as_chunks::<SAMPLE_BYTES>()
            .0
            .iter()
            .map(|b| {
                let part = |lo, hi| f32::from(i16::from_le_bytes([lo, hi])) / 32768.0;
                Iq::new(part(b[0], b[1]), part(b[2], b[3]))
            })
            .collect();

        let started = *self.started.get_or_insert_with(|| {
            self.epoch.started_ms = now_ms();
            Instant::now()
        });
        let first = self.next;
        self.next += samples.len() as u64;
        if self.options.pace == Pace::RealTime {
            let due = started + Duration::from_secs_f64(self.next as f64 / f64::from(self.epoch.rate));
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        Ok(IqChunk { epoch: self.epoch, first, samples })
    }
}

/// Center in hertz and samples per second from `aircraft-11080kHz-6M.cs16`.
pub fn band_from_name(name: &str) -> Option<(f64, u32)> {
    let mut parts = name.strip_suffix(".cs16")?.rsplit('-');
    let rate = parts.next()?;
    let center = parts.next()?.strip_suffix("Hz")?;
    let (center, rate) = (scaled(center)?, scaled(rate)?);
    (rate >= 1.0 && rate <= f64::from(u32::MAX)).then_some((center, rate.round() as u32))
}

/// "3750k" is 3750000.
fn scaled(text: &str) -> Option<f64> {
    let (number, scale) = match text.as_bytes().last()? {
        b'k' => (&text[..text.len() - 1], 1e3),
        b'M' => (&text[..text.len() - 1], 1e6),
        b'G' => (&text[..text.len() - 1], 1e9),
        _ => (text, 1.0),
    };
    if !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some(number.parse::<f64>().ok()? * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_center_and_rate() {
        assert_eq!(band_from_name("80m-3750kHz-500k.cs16"), Some((3_750_000.0, 500_000)));
        assert_eq!(band_from_name("adsb-1090MHz-2400k.cs16"), Some((1_090_000_000.0, 2_400_000)));
        assert_eq!(band_from_name("my-air-band-131.5MHz-2M.cs16"), Some((131_500_000.0, 2_000_000)));
        for bad in ["", "x.cs16", "80m-3750-500k.cs16", "80m-3750kHz-0.cs16", "a-infHz-1.cs16", "a-1kHz-é.cs16"] {
            assert_eq!(band_from_name(bad), None, "{bad}");
        }
    }
}
