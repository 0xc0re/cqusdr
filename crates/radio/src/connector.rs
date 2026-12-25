//! Client for the programs that own the radio: `soapy_connector`, with samples
//! on one TCP port and commands on another, and `rtl_tcp`, with both on one.

use crate::{now_ms, steer::Steer};
use cq_proto::{Epoch, Iq, IqChunk, IqSource, SourceError, source::Setup};
use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};

/// Which program is at the other end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Speaks {
    /// Samples are two little-endian f32; commands are lines on `control`.
    Connector { control: SocketAddr },
    /// Samples are two bytes with zero at 127.5; commands are a number and a value.
    RtlTcp,
}

impl Speaks {
    fn sample_bytes(self) -> usize {
        if self == Speaks::RtlTcp { 2 } else { 8 }
    }
}

/// `rtl_tcp` says this first, then which tuner it has and how many gains.
const RTL_GREETING: &[u8; 4] = b"RTL0";
const RTL_GREETING_BYTES: usize = 12;
/// Samples taken during this time after a retune still belong to the old band
/// or to a tuner that hasn't settled.
const SETTLE: Duration = Duration::from_millis(60);
/// Silence after which the connection is given up and made again.
const SILENCE: Duration = Duration::from_secs(3);
const IO_TIMEOUT: Duration = Duration::from_secs(1);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(5);

/// Connects on the first read and again whenever the connection fails.
/// While it is down, each read returns `Lost` within about a second.
pub struct ConnectorSource {
    data: SocketAddr,
    speaks: Speaks,
    center_hz: f64,
    rate: u32,
    /// `None` leaves the radio program as it was started.
    setup: Option<Setup>,
    /// Finds the gain when it is automatic.
    steer: Option<Steer>,
    link: Option<Link>,
    current: Option<Current>,
    next_epoch: u32,
    retry_at: Instant,
    retry_after: Duration,
    last_error: String,
}

/// The epoch being received.
struct Current {
    epoch: Epoch,
    started: Instant,
    next: u64,
    /// The connection was lost, so samples are missing before the next one.
    interrupted: bool,
}

struct Link {
    speaks: Speaks,
    data: TcpStream,
    control: TcpStream,
    bytes: Vec<u8>,
    /// Bytes of a sample whose rest hasn't arrived, kept at the front of
    /// `bytes`. Dropping them would swap I and Q for good.
    partial: usize,
    last_data: Instant,
    settling: Option<Settling>,
}

struct Settling {
    until: Instant,
    samples: usize,
}

impl ConnectorSource {
    pub fn new(data: SocketAddr, control: SocketAddr, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        Self::speaking(Speaks::Connector { control }, data, center_hz, rate)
    }

    /// An RTL-SDR stick, through the `rtl_tcp` that comes with its driver.
    pub fn rtl_tcp(at: SocketAddr, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        Self::speaking(Speaks::RtlTcp, at, center_hz, rate)
    }

    fn speaking(speaks: Speaks, data: SocketAddr, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        check(speaks, center_hz, rate)?;
        Ok(Self {
            data,
            speaks,
            center_hz,
            rate,
            setup: None,
            steer: None,
            link: None,
            current: None,
            next_epoch: 0,
            retry_at: Instant::now(),
            retry_after: FIRST_RETRY,
            last_error: String::new(),
        })
    }

    fn connect(&mut self) -> std::io::Result<Link> {
        let (mut data, control) = match self.speaks {
            Speaks::Connector { control } => {
                let control = TcpStream::connect_timeout(&control, IO_TIMEOUT)?;
                (TcpStream::connect_timeout(&self.data, IO_TIMEOUT)?, control)
            }
            Speaks::RtlTcp => {
                let data = TcpStream::connect_timeout(&self.data, IO_TIMEOUT)?;
                let control = data.try_clone()?;
                (data, control)
            }
        };
        control.set_write_timeout(Some(IO_TIMEOUT))?;
        control.set_nodelay(true)?;
        if self.speaks == Speaks::RtlTcp {
            data.set_read_timeout(Some(IO_TIMEOUT))?;
            let mut greeting = [0; RTL_GREETING_BYTES];
            data.read_exact(&mut greeting)?;
            if !greeting.starts_with(RTL_GREETING) {
                return Err(std::io::Error::other("there is no rtl_tcp at this address"));
            }
        }
        data.set_read_timeout(Some(Duration::from_millis(200)))?;
        let mut link = Link {
            speaks: self.speaks,
            data,
            control,
            bytes: vec![0; 1 << 18],
            partial: 0,
            last_data: Instant::now(),
            settling: None,
        };
        if let Some(setup) = &self.setup {
            link.set_up(setup, None)?;
        }
        if let Some(steer) = &self.steer {
            link.gain(self.setup.as_ref(), steer.step())?;
        }
        link.tune(self.center_hz, self.rate)?;
        Ok(link)
    }

    fn lose(&mut self, why: String) -> SourceError {
        self.link = None;
        if let Some(c) = &mut self.current {
            c.interrupted = true;
        }
        self.retry_at = Instant::now() + self.retry_after;
        self.retry_after = (self.retry_after * 2).min(LAST_RETRY);
        self.last_error.clone_from(&why);
        SourceError::Lost(why)
    }

    fn place(&mut self, samples: Vec<Iq>) -> IqChunk {
        let len = samples.len() as u64;
        let rate = f64::from(self.rate);
        let current = self.current.get_or_insert_with(|| {
            let lasted = Duration::from_secs_f64(len as f64 / rate);
            let id = self.next_epoch;
            self.next_epoch += 1;
            Current {
                epoch: Epoch {
                    id,
                    center_hz: self.center_hz,
                    rate: self.rate,
                    started_ms: now_ms().saturating_sub(lasted.as_millis() as u64),
                },
                started: Instant::now().checked_sub(lasted).unwrap_or_else(Instant::now),
                next: 0,
                interrupted: false,
            }
        });
        if std::mem::take(&mut current.interrupted) {
            // Skip the samples that were missed, so positions still tell the time.
            let now = (current.started.elapsed().as_secs_f64() * rate) as u64;
            current.next = now.saturating_sub(len).max(current.next + 1);
        }
        let first = current.next;
        current.next += len;
        IqChunk { epoch: current.epoch, first, samples }
    }
}

impl IqSource for ConnectorSource {
    /// When the connection is down the band is remembered and used once it is back.
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        check(self.speaks, center_hz, rate)?;
        (self.center_hz, self.rate) = (center_hz, rate);
        self.current = None;
        let step = self.steer.as_mut().map(|s| s.moved(center_hz));
        let setup = self.setup.as_ref();
        if let Some(link) = &mut self.link
            && let Err(e) = link.tune(center_hz, rate).and_then(|()| step.map_or(Ok(()), |s| link.gain(setup, s)))
        {
            self.lose(format!("can't send commands to the radio: {e}"));
        }
        Ok(())
    }

    fn set_up(&mut self, setup: &Setup) {
        let before = self.setup.replace(setup.clone());
        if before.as_ref().map(|b| &b.steps) != Some(&setup.steps) {
            self.steer = (!setup.steps.is_empty()).then(|| Steer::new(setup.steps.len()));
            if let Some(steer) = &mut self.steer {
                steer.moved(self.center_hz);
            }
        }
        let step = self.steer.as_ref().map(Steer::step);
        if let Some(link) = &mut self.link
            && let Err(e) =
                link.set_up(setup, before.as_ref()).and_then(|()| step.map_or(Ok(()), |s| link.gain(Some(setup), s)))
        {
            self.lose(format!("can't send commands to the radio: {e}"));
        }
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let mut link = match self.link.take() {
            Some(link) => link,
            None => {
                let wait = self.retry_at.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    std::thread::sleep(wait.min(Duration::from_millis(100)));
                    if Instant::now() < self.retry_at {
                        return Err(SourceError::Lost(self.last_error.clone()));
                    }
                }
                self.connect().map_err(|e| self.lose(format!("can't reach the radio program: {e}")))?
            }
        };
        match link.receive(self.rate) {
            Ok(samples) => {
                if let Some(step) = self.steer.as_mut().and_then(|s| s.heard(&samples, self.rate)) {
                    tracing::info!("gain step {step} suits {:.3} MHz", self.center_hz / 1e6);
                    if let Err(e) = link.gain(self.setup.as_ref(), step) {
                        return Err(self.lose(format!("can't send commands to the radio: {e}")));
                    }
                }
                self.link = Some(link);
                self.retry_after = FIRST_RETRY;
                Ok(self.place(samples))
            }
            Err(why) => Err(self.lose(why)),
        }
    }
}

impl Link {
    /// Send what differs from `before`; the radio may click with every setting.
    fn set_up(&mut self, setup: &Setup, before: Option<&Setup>) -> std::io::Result<()> {
        let mut wishes = Vec::new();
        let mut say = |key: &str, value: Option<String>, old: Option<String>| {
            if let Some(value) = value.filter(|v| old.as_ref() != Some(v)) {
                wishes.push((key.to_owned(), value));
            }
        };
        say("antenna", setup.antenna.clone(), before.and_then(|b| b.antenna.clone()));
        say("settings", setup.settings.clone(), before.and_then(|b| b.settings.clone()));
        if setup.steps.is_empty() {
            let old = before.filter(|b| b.steps.is_empty()).map(|b| b.gain.clone());
            say("rf_gain", Some(setup.gain.clone()), old);
        }
        say("ppm", Some(setup.ppm.to_string()), Some(before.map_or(0.0, |b| b.ppm).to_string()));
        wishes.iter().try_for_each(|(key, value)| self.wish(key, value))
    }

    fn wish(&mut self, key: &str, value: &str) -> std::io::Result<()> {
        match self.speaks {
            Speaks::Connector { .. } => self.control.write_all(format!("{key}:{value}\n").as_bytes()),
            Speaks::RtlTcp => rtl_commands(key, value).iter().try_for_each(|c| self.control.write_all(c)),
        }
    }

    fn gain(&mut self, setup: Option<&Setup>, step: usize) -> std::io::Result<()> {
        let Some(gain) = setup.and_then(|s| s.steps.get(step)) else { return Ok(()) };
        self.wish("rf_gain", gain)
    }

    fn tune(&mut self, center_hz: f64, rate: u32) -> std::io::Result<()> {
        self.wish("samp_rate", &rate.to_string())?;
        self.wish("center_freq", &format!("{center_hz:.0}"))?;
        let samples = (f64::from(rate) * SETTLE.as_secs_f64()) as usize;
        self.settling = Some(Settling { until: Instant::now() + SETTLE, samples });
        self.last_data = Instant::now();
        Ok(())
    }

    /// Wait for settled samples.
    fn receive(&mut self, rate: u32) -> Result<Vec<Iq>, String> {
        loop {
            match self.data.read(&mut self.bytes[self.partial..]) {
                Ok(0) => return Err("the radio program closed the connection".into()),
                Ok(n) => {
                    self.last_data = Instant::now();
                    let samples = self.take_whole_samples(self.partial + n);
                    let samples = self.drop_unsettled(samples);
                    if !samples.is_empty() {
                        return Ok(samples);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                    if self.last_data.elapsed() > SILENCE {
                        return Err(format!("no samples for {} seconds at {rate} per second", SILENCE.as_secs()));
                    }
                }
                Err(e) => return Err(format!("the connection to the radio program failed: {e}")),
            }
        }
    }

    fn take_whole_samples(&mut self, filled: usize) -> Vec<Iq> {
        let size = self.speaks.sample_bytes();
        let whole = filled / size * size;
        let bytes = &self.bytes[..whole];
        let samples = match self.speaks {
            Speaks::Connector { .. } => {
                let part = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                bytes.as_chunks::<8>().0.iter().map(|b| Iq::new(part(&b[..4]), part(&b[4..]))).collect()
            }
            Speaks::RtlTcp => {
                let part = |b: u8| (f32::from(b) - 127.5) / 127.5;
                bytes.as_chunks::<2>().0.iter().map(|[i, q]| Iq::new(part(*i), part(*q))).collect()
            }
        };
        self.bytes.copy_within(whole..filled, 0);
        self.partial = filled - whole;
        samples
    }

    /// Both the time and the number of samples must have passed: the time
    /// alone would let a backlog of the old band through.
    fn drop_unsettled(&mut self, mut samples: Vec<Iq>) -> Vec<Iq> {
        let Some(s) = &mut self.settling else { return samples };
        if Instant::now() < s.until {
            s.samples = s.samples.saturating_sub(samples.len());
            return Vec::new();
        }
        let dropped = s.samples.min(samples.len());
        s.samples -= dropped;
        if s.samples == 0 {
            self.settling = None;
        }
        samples.split_off(dropped)
    }
}

/// What `rtl_tcp` calls these settings. It knows no antennas and no filters.
fn rtl_commands(key: &str, value: &str) -> Vec<[u8; 5]> {
    let command = |number: u8, value: u32| {
        let [a, b, c, d] = value.to_be_bytes();
        [number, a, b, c, d]
    };
    let number = value.parse::<f64>();
    match (key, number) {
        ("center_freq", Ok(hz)) => vec![command(1, hz as u32)],
        ("samp_rate", Ok(rate)) => vec![command(2, rate as u32)],
        ("ppm", Ok(ppm)) => vec![command(5, ppm.round() as i32 as u32)],
        // By hand, in tenths of a decibel.
        ("rf_gain", Ok(db)) => vec![command(3, 1), command(4, (db * 10.0).round() as i32 as u32)],
        ("rf_gain", Err(_)) => vec![command(3, 0)],
        _ => vec![],
    }
}

/// Limits of RTL-SDR sticks, and of anything a connector may drive. What each
/// kind of radio can do is checked where its bands are set up.
fn check(speaks: Speaks, center_hz: f64, rate: u32) -> Result<(), SourceError> {
    if speaks == Speaks::RtlTcp {
        if !(24e6..=1.766e9).contains(&center_hz) {
            return Err(SourceError::Unsupported("this radio covers 24 MHz to 1.766 GHz".into()));
        }
        if !(900_100..=3_200_000).contains(&rate) {
            return Err(SourceError::Unsupported("this radio takes 900,100 to 3.2 million samples per second".into()));
        }
        return Ok(());
    }
    if !(1e3..=6e9).contains(&center_hz) {
        return Err(SourceError::Unsupported("the radio covers 1 kHz to 6 GHz".into()));
    }
    if !(50_000..=10_000_000).contains(&rate) {
        return Err(SourceError::Unsupported("the radio takes 50,000 to 10 million samples per second".into()));
    }
    Ok(())
}
