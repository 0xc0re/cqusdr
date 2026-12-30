//! Waterfall rows for one view.

use crate::{
    BLOCKS_PER_SECOND, DspError,
    channelizer::{BIN_HZ, Block},
    extract::Extractor,
    fft::Transform,
    filter::HALF_TRANSITION_HZ,
};
use cq_proto::{
    At, Epoch, Iq,
    frame::{Header, Kind, db_to_byte},
};
use std::f64::consts::TAU;

const ROWS_PER_SECOND: u32 = 20;
const MAX_COLUMNS: u16 = 8192;

/// Which bins one column shows. The strongest one wins, so a narrow signal
/// survives any zoom level. If no bin falls inside, the two around it are blended.
#[derive(Clone, Copy)]
pub(crate) enum Column {
    Bins(usize, usize),
    Between(usize, f32),
    Outside,
}

impl Column {
    pub(crate) fn of(self, power: &[f32]) -> f32 {
        match self {
            Column::Bins(a, b) => strongest(&power[a..b]),
            Column::Between(i, part) => power[i] + (power[i + 1] - power[i]) * part,
            Column::Outside => 0.0,
        }
    }
}

/// The column between these two places, counted in bins.
pub(crate) fn column(from: f64, to: f64, bins: usize) -> Column {
    if to < 0.0 || from > (bins - 1) as f64 {
        return Column::Outside;
    }
    let (a, b) = (from.ceil().max(0.0) as usize, (to.ceil() as usize).min(bins));
    let middle = (from + to) / 2.0;
    if a < b {
        Column::Bins(a, b)
    } else if middle >= 0.0 && (middle as usize) + 1 < bins {
        Column::Between(middle as usize, middle.fract() as f32)
    } else {
        Column::Outside
    }
}

fn columns(low_hz: f64, high_hz: f64, count: u16, first_bin_hz: f64, bin_hz: f64, bins: usize) -> Vec<Column> {
    let place = |c: f64| (low_hz + (high_hz - low_hz) * c / f64::from(count) - first_bin_hz) / bin_hz;
    (0..count).map(|c| column(place(f64::from(c)), place(f64::from(c) + 1.0), bins)).collect()
}

fn strongest(power: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    let (eights, rest) = power.as_chunks::<8>();
    let rest = rest.iter().fold(0.0_f32, |a, b| a.max(*b));
    for x in eights {
        for i in 0..8 {
            lanes[i] = if x[i] > lanes[i] { x[i] } else { lanes[i] };
        }
    }
    lanes.iter().fold(rest, |a, b| a.max(*b))
}

/// A longer transform of a narrow view, for finer detail than the shared 25 Hz bins.
struct Zoom {
    extractor: Extractor,
    recent: Vec<Iq>,
    window: Vec<f32>,
    transform: Transform,
    work: Vec<Iq>,
    power: Vec<f32>,
}

impl Zoom {
    /// `None` if the shared bins are fine enough.
    fn new(epoch: &Epoch, low_hz: f64, high_hz: f64, count: u16) -> Option<(Self, Vec<Column>)> {
        let span = high_hz - low_hz;
        let detail = span / f64::from(count);
        let windows = match detail {
            d if d >= BIN_HZ => return None,
            d if d >= BIN_HZ / 2.0 => 2,
            d if d >= BIN_HZ / 4.0 => 4,
            _ => 8,
        };
        let least = (span + 2.0 * HALF_TRANSITION_HZ).max(1_000.0);
        let rate = ((least / 100.0).ceil() as u32..).find(|r| is_smooth(*r))? * 100;
        let middle = (low_hz + high_hz) / 2.0;
        let extractor = Extractor::new(epoch.rate, middle - epoch.center_hz, rate, -span / 2.0, span / 2.0).ok()?;
        let len = (rate / 25 * windows) as usize;
        let bin_hz = f64::from(rate) / len as f64;
        let first = middle - f64::from(rate) / 2.0;
        let zoom = Self {
            extractor,
            recent: vec![Iq::default(); len],
            window: blackman_harris(len),
            transform: Transform::forward(len),
            work: vec![Iq::default(); len],
            power: vec![0.0; len],
        };
        Some((zoom, columns(low_hz, high_hz, count, first, bin_hz, len)))
    }

    fn feed(&mut self, block: &Block) {
        self.extractor.run(block, &mut self.recent);
        let extra = self.recent.len() - self.work.len();
        self.recent.copy_within(extra.., 0);
        self.recent.truncate(self.work.len());
    }

    fn power(&mut self) -> &[f32] {
        for ((z, x), w) in self.work.iter_mut().zip(&self.recent).zip(&self.window) {
            *z = x * *w;
        }
        self.transform.run(&mut self.work);
        let half = self.work.len() / 2;
        for (i, p) in self.power.iter_mut().enumerate() {
            *p = self.work[(i + half) % (2 * half)].norm_sqr();
        }
        &self.power
    }
}

fn is_smooth(mut n: u32) -> bool {
    for f in [2, 3, 5] {
        while n.is_multiple_of(f) {
            n /= f;
        }
    }
    n == 1
}

/// Scaled so that a steady tone keeps its amplitude.
pub(crate) fn blackman_harris(len: usize) -> Vec<f32> {
    let part = |i: usize, k: f64| (TAU * k * i as f64 / len as f64).cos();
    (0..len)
        .map(|i| {
            let w = 0.358_75 - 0.488_29 * part(i, 1.0) + 0.141_28 * part(i, 2.0) - 0.011_68 * part(i, 3.0);
            (w / (0.358_75 * len as f64)) as f32
        })
        .collect()
}

/// Draws one view of the band, 20 rows per second. A steady signal of
/// amplitude 1 reads 0 dB. Views with columns finer than 25 Hz use a longer
/// transform, so their first row comes up to 0.16 s later.
pub struct Spectrum {
    low_hz: f64,
    high_hz: f64,
    columns: Vec<Column>,
    zoom: Option<Zoom>,
    sums: Vec<f32>,
    summed: u32,
    /// Where this run of blocks began.
    started: u64,
    /// Where the next row is due, and which block should come next.
    due: u64,
    expected: Option<At>,
}

impl Spectrum {
    /// The view may stick out of the capture (that part stays black) but must
    /// overlap it.
    pub fn new(epoch: &Epoch, low_hz: f64, high_hz: f64, count: u16) -> Result<Self, DspError> {
        let rate = f64::from(epoch.rate);
        let first = epoch.center_hz - rate / 2.0;
        let sane = low_hz.is_finite() && high_hz.is_finite() && (1..=MAX_COLUMNS).contains(&count);
        if !sane || high_hz - low_hz < 100.0 || high_hz - low_hz > 4.0 * rate {
            return Err(DspError::BadView);
        }
        if high_hz <= first || low_hz >= first + rate {
            return Err(DspError::BadView);
        }
        let (zoom, columns) = match Zoom::new(epoch, low_hz, high_hz, count) {
            Some((zoom, columns)) => (Some(zoom), columns),
            None => (None, columns(low_hz, high_hz, count, first, BIN_HZ, (rate / BIN_HZ) as usize)),
        };
        Ok(Self {
            low_hz,
            high_hz,
            sums: vec![0.0; columns.len()],
            columns,
            zoom,
            summed: 0,
            started: 0,
            due: 0,
            expected: None,
        })
    }

    /// Append one complete frame to `out` if a row is due, and say whether it did.
    /// The frame's position is the middle of the signal it shows.
    pub fn process(&mut self, block: &Block, out: &mut Vec<u8>) -> bool {
        let at = block.at();
        let step = u64::from(block.rate() / ROWS_PER_SECOND);
        if self.expected != Some(at) {
            self.sums.fill(0.0);
            self.summed = 0;
            self.started = at.sample;
            self.due = at.sample + step;
            if let Some(z) = &mut self.zoom {
                z.recent.fill(Iq::default());
            }
        }
        let end = at.sample + block.len() as u64;
        self.expected = Some(At { sample: end, ..at });
        if let Some(z) = &mut self.zoom {
            z.feed(block);
        }
        let ready = end >= self.due;
        let power = match &mut self.zoom {
            Some(_) if !ready => return false,
            Some(z) => z.power(),
            None => block.power(),
        };
        for (sum, column) in self.sums.iter_mut().zip(&self.columns) {
            *sum += column.of(power);
        }
        self.summed += 1;
        if !ready {
            return false;
        }
        self.due += step;
        let blocks = match &self.zoom {
            Some(z) => z.recent.len() as u64 * u64::from(BLOCKS_PER_SECOND) / u64::from(z.extractor.out_rate()),
            None => u64::from(self.summed),
        };
        let back = blocks * block.len() as u64 / 2;
        if end < self.started + back {
            // A zoomed view has not seen enough signal yet.
            self.sums.fill(0.0);
            self.summed = 0;
            return false;
        }
        let shown = At { sample: end - back, ..at };
        self.write(shown, out);
        true
    }

    fn write(&mut self, at: At, out: &mut Vec<u8>) {
        let count = self.columns.len() as u16;
        Header { kind: Kind::Spectrum, codec: 0, count, stream: 0, at }.write(out);
        let scale = 1.0 / self.summed as f32;
        out.extend(self.sums.iter().map(|p| db_to_byte(10.0 * (p * scale).max(1e-15).log10())));
        out.extend(self.low_hz.to_le_bytes());
        out.extend(self.high_hz.to_le_bytes());
        self.sums.fill(0.0);
        self.summed = 0;
    }
}
