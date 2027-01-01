//! Client for the programs that own the radio: `soapy_connector`, with samples
//! on one TCP port and commands on another, and `rtl_tcp`, with both on one.

use crate::{Now, OnTime, steer::Steer};
use cq_proto::{
    Iq, IqChunk, IqSource, SourceError,
    source::{Setup, Stick},
};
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
/// A command that is the last has to arrive before the connection ends, which throws away what waits.
const FAREWELL: Duration = Duration::from_millis(100);
/// Silence after which the connection is given up and made again.
const SILENCE: Duration = Duration::from_secs(3);
const IO_TIMEOUT: Duration = Duration::from_secs(1);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(5);
/// What was waiting before we connected comes all at once, and the gain has to be found. So a
/// measurement begins once the gain has stayed for this long, or after the second one in any case.
const CALM: Duration = Duration::from_secs(1);
const CALM_BY_NOW: Duration = Duration::from_secs(8);
/// From here on a sample is as large as it can be, so the signal was probably larger.
const FULL_SCALE: f32 = 0.999;

/// What a radio sent while it was measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub samples: u64,
    /// Those of them at full scale.
    pub full: u64,
    pub lasted: Duration,
}

impl Measured {
    /// Samples a second.
    pub fn rate(&self) -> f64 {
        self.samples as f64 / self.lasted.as_secs_f64().max(f64::MIN_POSITIVE)
    }

    /// From 0 to 1.
    pub fn full_share(&self) -> f64 {
        self.full as f64 / self.samples.max(1) as f64
    }
}

/// Connects on the first read and again whenever the connection fails.
/// While it is down, each read returns `Lost` within about a second.
pub struct ConnectorSource {
    data: SocketAddr,
    speaks: Speaks,
    center_hz: f64,
    rate: u32,
    /// `None` leaves the radio program as it was started.
    setup: Option<Setup>,
    /// How a stick gets below 24 MHz. From the setup, or from the start until there is one.
    stick: Option<Stick>,
    /// It was another than the usual stick, and may still sample past its tuner.
    unusual: bool,
    /// Voltage was put on the antenna socket. From then on every connection says whether it should be
    /// there, since a command that takes it away may be lost with the connection.
    powered: bool,
    /// Finds the gain when it is automatic.
    steer: Option<Steer>,
    link: Option<Link>,
    /// The epoch being received.
    current: Option<OnTime>,
    next_epoch: u32,
    clock: fn() -> Now,
    retry_at: Instant,
    retry_after: Duration,
    last_error: String,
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
    /// Whether the stick samples past its tuner. `None` if that isn't known.
    direct: Option<bool>,
    /// The same for the voltage on its antenna socket.
    powered: Option<bool>,
}

struct Settling {
    until: Instant,
    samples: usize,
}

impl ConnectorSource {
    pub fn new(data: SocketAddr, control: SocketAddr, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        let speaks = Speaks::Connector { control };
        check(speaks, None, center_hz, rate)?;
        Ok(Self::speaking(speaks, data, center_hz, rate))
    }

    /// An RTL-SDR stick, through the `rtl_tcp` that comes with its driver.
    pub fn rtl_tcp(at: SocketAddr, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        Self::stick(at, None, center_hz, rate)
    }

    /// The same for a stick that may begin below 24 MHz. Its [`Setup`] has to name the same one.
    pub fn stick(at: SocketAddr, stick: Option<Stick>, center_hz: f64, rate: u32) -> Result<Self, SourceError> {
        check(Speaks::RtlTcp, stick, center_hz, rate)?;
        let mut source = Self::speaking(Speaks::RtlTcp, at, center_hz, rate);
        (source.stick, source.unusual) = (stick, stick.is_some());
        Ok(source)
    }

    fn speaking(speaks: Speaks, data: SocketAddr, center_hz: f64, rate: u32) -> Self {
        Self {
            data,
            speaks,
            center_hz,
            rate,
            setup: None,
            stick: None,
            unusual: false,
            powered: false,
            steer: None,
            link: None,
            current: None,
            next_epoch: 0,
            clock: Now::read,
            retry_at: Instant::now(),
            retry_after: FIRST_RETRY,
            last_error: String::new(),
        }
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
            data.read_exact(&mut greeting).map_err(|e| match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut => std::io::Error::other(
                    "it takes the connection and says nothing for a second. rtl_tcp serves one program at a time, \
                     so another one may be using it",
                ),
                _ => e,
            })?;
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
            // A stick that always was a usual one isn't told about what it never did.
            direct: (!self.unusual).then_some(false),
            powered: (!self.powered).then_some(false),
        };
        let place = Stick::place(self.stick, self.center_hz);
        link.sample_past_tuner(place.direct)?;
        if let Some(setup) = &self.setup {
            link.set_up(setup, None)?;
            self.powered |= setup.bias_tee;
            link.power(setup.bias_tee)?;
        }
        if let Some(steer) = &self.steer {
            link.gain(self.setup.as_ref(), steer.step())?;
        }
        link.tune(place.hz, self.rate)?;
        Ok(link)
    }

    fn lose(&mut self, why: String) -> SourceError {
        self.link = None;
        if let Some(c) = &mut self.current {
            c.interrupt();
        }
        self.retry_at = Instant::now() + self.retry_after;
        self.retry_after = (self.retry_after * 2).min(LAST_RETRY);
        self.last_error.clone_from(&why);
        SourceError::Lost(why)
    }

    /// Connect once and count what really comes for this long, with the gain that suits the band.
    /// [`IqSource::read`] can't tell, because it fills gaps to keep the time. For a radio that
    /// nobody uses. The error says why nothing comes.
    pub fn measure(&mut self, time: Duration) -> Result<Measured, String> {
        self.link = None;
        let mut link = self.connect().map_err(|e| format!("can't reach the radio program at {}: {e}", self.data))?;
        let measured = self.count(&mut link, time);
        // Kept, so that the stick is left as it should be in the end.
        self.link = Some(link);
        measured
    }

    fn count(&mut self, link: &mut Link, time: Duration) -> Result<Measured, String> {
        let (began, mut calm_since) = (Instant::now(), Instant::now());
        // Set by the last samples that don't count.
        let mut from: Option<Instant> = None;
        let mut sum = Measured { samples: 0, full: 0, lasted: Duration::ZERO };
        loop {
            let samples = link.next(self.rate)?;
            let now = Instant::now();
            let steer = self.steer.as_mut().filter(|_| link.direct != Some(true));
            if let Some(step) = steer.and_then(|s| s.heard(&samples, self.rate)) {
                link.gain(self.setup.as_ref(), step).map_err(|e| format!("can't send commands to the radio: {e}"))?;
                calm_since = now;
            }
            let Some(from) = from else {
                if now - calm_since >= CALM && !samples.is_empty() || now - began >= CALM_BY_NOW {
                    from = Some(now);
                }
                continue;
            };
            sum.samples += samples.len() as u64;
            sum.full += samples.iter().filter(|z| z.re.abs().max(z.im.abs()) >= FULL_SCALE).count() as u64;
            sum.lasted = now - from;
            // It ends with samples, as it began, unless they stay away.
            if sum.lasted >= time && !samples.is_empty() || sum.lasted >= time + IO_TIMEOUT {
                return if sum.samples > 0 { Ok(sum) } else { Err(silent(self.rate)) };
            }
        }
    }

    /// Send the radio to where its band is now.
    fn go(&mut self) {
        self.current = None;
        let step = self.steer.as_mut().map(|s| s.moved(self.center_hz));
        let (place, rate, setup) = (Stick::place(self.stick, self.center_hz), self.rate, self.setup.as_ref());
        let Some(link) = &mut self.link else { return };
        let sent = link.sample_past_tuner(place.direct).and_then(|came_back| {
            link.tune(place.hz, rate)?;
            match (step, setup) {
                (Some(step), _) => link.gain(setup, step),
                // The tuner begins anew, without the gain it had.
                (None, Some(setup)) if came_back => link.wish("rf_gain", &setup.gain),
                _ => Ok(()),
            }
        });
        if let Err(e) = sent {
            self.lose(format!("can't send commands to the radio: {e}"));
        }
    }

    fn place(&mut self, samples: Vec<Iq>) -> IqChunk {
        let now = (self.clock)();
        if self.current.as_ref().is_some_and(OnTime::is_over) {
            self.current = None;
        }
        let current = self.current.get_or_insert_with(|| {
            self.next_epoch += 1;
            OnTime::new(self.next_epoch - 1, self.center_hz, self.rate, samples.len(), now)
        });
        current.place(samples, now)
    }
}

impl IqSource for ConnectorSource {
    /// When the connection is down the band is remembered and used once it is back.
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        check(self.speaks, self.stick, center_hz, rate)?;
        (self.center_hz, self.rate) = (center_hz, rate);
        self.go();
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
        if let Some(link) = &mut self.link {
            let sent = link
                .set_up(setup, before.as_ref())
                .and_then(|()| step.map_or(Ok(()), |s| link.gain(Some(setup), s)))
                .and_then(|()| link.power(setup.bias_tee));
            self.powered |= setup.bias_tee;
            if let Err(e) = sent {
                self.lose(format!("can't send commands to the radio: {e}"));
            }
        }
        self.unusual |= setup.stick.is_some();
        if std::mem::replace(&mut self.stick, setup.stick) != setup.stick
            // Otherwise it is about to be sent to another band.
            && check(self.speaks, self.stick, self.center_hz, self.rate).is_ok()
        {
            self.go();
        }
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        if let Some(silence) = self.current.as_mut().and_then(OnTime::silence) {
            return Ok(silence);
        }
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
                let steer = self.steer.as_mut().filter(|_| link.direct != Some(true));
                if let Some(step) = steer.and_then(|s| s.heard(&samples, self.rate)) {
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

impl Drop for ConnectorSource {
    /// `rtl_tcp` may go on without us: leave the stick as the next program expects it, and without voltage.
    fn drop(&mut self) {
        let Some(link) = &mut self.link else { return };
        if link.direct == Some(true) || link.powered == Some(true) {
            // If this fails, nobody is left to tell.
            let _ = link.sample_past_tuner(false).and_then(|_| link.power(false));
            std::thread::sleep(FAREWELL);
        }
    }
}

impl Link {
    /// Past the tuner means direct sampling, with the input that the RTL-SDR Blog V3 uses, called Q.
    /// True if the tuner is back in use.
    fn sample_past_tuner(&mut self, direct: bool) -> std::io::Result<bool> {
        if self.speaks != Speaks::RtlTcp || self.direct == Some(direct) {
            return Ok(false);
        }
        self.control.write_all(&rtl_command(9, if direct { 2 } else { 0 }))?;
        self.direct = Some(direct);
        Ok(!direct)
    }

    /// The bias tee: voltage on the antenna socket.
    fn power(&mut self, on: bool) -> std::io::Result<()> {
        if self.speaks == Speaks::RtlTcp && self.powered != Some(on) {
            self.control.write_all(&rtl_command(14, on.into()))?;
            self.powered = Some(on);
        }
        Ok(())
    }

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
        // Also when it is none: the program may still have the one from before.
        say("ppm", Some(setup.ppm.to_string()), before.map(|b| b.ppm.to_string()));
        wishes.iter().try_for_each(|(key, value)| self.wish(key, value))
    }

    fn wish(&mut self, key: &str, value: &str) -> std::io::Result<()> {
        // The tuner rests, and gets its gain when it is back.
        if key == "rf_gain" && self.direct == Some(true) {
            return Ok(());
        }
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
            let samples = self.next(rate)?;
            let samples = self.drop_unsettled(samples);
            if !samples.is_empty() {
                return Ok(samples);
            }
        }
    }

    /// Whatever comes next, or nothing after a moment without any.
    fn next(&mut self, rate: u32) -> Result<Vec<Iq>, String> {
        match self.data.read(&mut self.bytes[self.partial..]) {
            Ok(0) => Err("the radio program closed the connection".into()),
            Ok(n) => {
                self.last_data = Instant::now();
                Ok(self.take_whole_samples(self.partial + n))
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                if self.last_data.elapsed() > SILENCE {
                    Err(silent(rate))
                } else {
                    Ok(Vec::new())
                }
            }
            Err(e) => Err(format!("the connection to the radio program failed: {e}")),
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

fn silent(rate: u32) -> String {
    format!("no samples for {} seconds at {rate} per second", SILENCE.as_secs())
}

fn rtl_command(number: u8, value: u32) -> [u8; 5] {
    let [a, b, c, d] = value.to_be_bytes();
    [number, a, b, c, d]
}

/// What `rtl_tcp` calls these settings. It knows no antennas and no filters.
fn rtl_commands(key: &str, value: &str) -> Vec<[u8; 5]> {
    let number = value.parse::<f64>();
    match (key, number) {
        ("center_freq", Ok(hz)) => vec![rtl_command(1, hz as u32)],
        ("samp_rate", Ok(rate)) => vec![rtl_command(2, rate as u32)],
        ("ppm", Ok(ppm)) => vec![rtl_command(5, ppm.round() as i32 as u32)],
        // By hand, in tenths of a decibel.
        ("rf_gain", Ok(db)) => vec![rtl_command(3, 1), rtl_command(4, (db * 10.0).round() as i32 as u32)],
        ("rf_gain", Err(_)) => vec![rtl_command(3, 0)],
        _ => vec![],
    }
}

/// Limits of RTL-SDR sticks, and of anything a connector may drive. What each
/// kind of radio can do is checked where its bands are set up.
fn check(speaks: Speaks, stick: Option<Stick>, center_hz: f64, rate: u32) -> Result<(), SourceError> {
    if speaks == Speaks::RtlTcp {
        let (low, high) = Stick::covers(stick);
        if !(low..=high).contains(&center_hz) {
            let why = format!("this radio covers {} MHz to {} GHz", low / 1e6, high / 1e9);
            return Err(SourceError::Unsupported(why));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, net::TcpListener};

    thread_local!(static NOW: Cell<Option<Now>> = const { Cell::new(None) });

    /// The radio is a thousandth too fast or too slow, for an hour that takes no time.
    #[test]
    fn time_stays_right_with_a_radio_that_is_not() {
        for off in [-0.001, 0.001] {
            let listen = || TcpListener::bind("127.0.0.1:0").expect("free port");
            let (data, control) = (listen(), listen());
            let at = |l: &TcpListener| l.local_addr().expect("bound");
            let mut source = ConnectorSource::new(at(&data), at(&control), 7e6, 50_000).expect("valid band");
            // So few that an hour of them is soon sent.
            source.rate = 1000;
            source.clock = || NOW.get().expect("set below");
            source.link = Some(source.connect().expect("connects"));
            let mut radio = data.accept().expect("connected").0;
            radio.set_nodelay(true).expect("socket option");
            std::thread::sleep(SETTLE);
            radio.write_all(&[0; 60 * 8]).expect("sent");

            let (base, mut seconds, mut next) = (Instant::now(), 0.0, 0);
            let (mut worst, mut silent) = (0.0f64, 0);
            while seconds < 3600.0 {
                seconds += 0.2 / (1.0 + off);
                let wall_ms = 1_800_000_000_000 + (seconds * 1000.0) as u64;
                NOW.set(Some(Now { steady: base + Duration::from_secs_f64(seconds), wall_ms }));
                radio.write_all(&1f32.to_le_bytes().repeat(200 * 2)).expect("sent");
                let mut chunk = source.read().expect("samples");
                while chunk.samples.first().is_some_and(|s| s.re == 0.0) {
                    assert_eq!(chunk.first, next);
                    next += chunk.samples.len() as u64;
                    silent += chunk.samples.len();
                    chunk = source.read().expect("samples");
                }
                assert_eq!((chunk.epoch.id, chunk.first), (0, next));
                next += chunk.samples.len() as u64;
                worst = worst.max((chunk.epoch.time_ms(next) as f64 - wall_ms as f64).abs() / 1000.0);
            }
            // It would be 3.6 seconds, and is half a second just before what is left out.
            assert!(worst < 1.0, "{worst} s off");
            assert_eq!(silent > 0, off < 0.0);
        }
    }
}
