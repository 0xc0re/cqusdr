//! The radios and their bands, as the owner set them up. Kept in
//! `DIR/radios.toml`, which the settings page writes; it can be edited by hand
//! while the server is stopped.

use crate::{
    config::Config,
    files, finding,
    place::{Place, Sun},
    plan,
    programs::{Program, Runs},
};
use anyhow::{Context, bail, ensure};
use cq_decoders::recorder;
use cq_proto::{
    Band, Mode,
    source::{Setup, Stick},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io::ErrorKind, ops::RangeInclusive, path::Path};

const DEFAULTS: &str = include_str!("default-radios.toml");
const RTL_DEFAULTS: &str = include_str!("default-radios-rtl.toml");
const FILE: &str = "radios.toml";
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";
const MOST_RADIOS: usize = 16;
const MOST_BANDS: usize = 100;
const MOST_RESTS: usize = 24;
/// A band may begin this many minutes before or after sunrise or sunset.
const MOST_OFFSET: i16 = 360;
/// More samples per second than this are too many for the server, whatever the radio can do.
const MOST_RATE: u32 = 10_000_000;
const MOST_PARTS: usize = 40;
const MOST_BACKGROUND: usize = 24;
const MOST_RECORDERS: usize = 8;
const LONGEST_NAME: usize = 40;
/// A recording of no known band goes by this name.
pub const RECORDING: &str = "recording";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Radios {
    pub radios: Vec<Device>,
}

/// A radio and the bands it is used for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Radio"))]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub on: bool,
    /// As the driver calls it. Its own choice when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub antenna: Option<String>,
    /// 0 to 100. Automatic when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub gain: Option<u8>,
    /// How far off its clock is, in parts per million.
    #[serde(default)]
    pub ppm: f64,
    /// Keep strong FM stations out. Only the SDRplay has these two.
    #[serde(default)]
    pub block_fm: bool,
    #[serde(default)]
    pub block_dab: bool,
    /// Voltage on the antenna socket for an amplifier there. Only RTL-SDR sticks have this and the next.
    #[serde(default, skip_serializing_if = "is_off")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub bias_tee: bool,
    /// How it gets below 24 MHz. When left out it doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub stick: Option<Stick>,
    /// How the server gets at it. When left out, the command line says, for the
    /// first radio that is on without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub runs: Option<Runs>,
    /// Where it goes when nobody listens: a time of day, and the band from then
    /// on. The last one of a day goes on past midnight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub rest: Vec<(When, String)>,
    pub bands: Vec<Profile>,
}

/// Left out of the file, so that an older version can read it as long as nobody uses what it doesn't know.
fn is_off(switch: &bool) -> bool {
    !switch
}

/// A time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RestTime"))]
#[serde(untagged)]
pub enum When {
    /// Minutes after midnight UTC. In order of time among themselves.
    At(u16),
    Daylight(Daylight),
}

/// Some minutes after sunrise or sunset where the station is, or before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Daylight {
    pub sun: Edge,
    #[serde(default)]
    pub offset: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SunEdge"))]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Rise,
    Set,
}

impl When {
    /// The minute it falls on today. While the sun stays up it counts as risen
    /// at midnight and never sets, and the other way round. `None` when it
    /// doesn't come today, or nobody knows where the station is.
    pub fn today(self, sun: Option<Sun>) -> Option<u16> {
        let d = match self {
            When::At(minute) => return Some(minute),
            When::Daylight(d) => d,
        };
        match sun? {
            Sun::Usual { rise, set } => {
                let from = if d.sun == Edge::Rise { rise } else { set };
                Some((i32::from(from) + i32::from(d.offset)).rem_euclid(1440) as u16)
            }
            Sun::AlwaysLight => (d.sun == Edge::Rise).then_some(0),
            Sun::AlwaysDark => (d.sun == Edge::Set).then_some(0),
        }
    }
}

/// Only the SDRplay has been tried with a real radio. The others are set up as
/// their makers and drivers describe them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Sdrplay,
    RtlSdr,
    /// Airspy R2 and Mini.
    Airspy,
    AirspyHf,
    HackRf,
    LimeSdr,
    PlutoSdr,
    Other,
}

impl Kind {
    /// From and to in Hz, as the makers say.
    pub fn tunes(self) -> &'static [(f64, f64)] {
        match self {
            Kind::Sdrplay => &[(1e3, 2e9)],
            Kind::RtlSdr => &[(24e6, 1.766e9)],
            Kind::Airspy => &[(24e6, 1.7e9)],
            Kind::AirspyHf => &[(1e3, 31e6), (60e6, 260e6)],
            Kind::HackRf => &[(1e6, 6e9)],
            Kind::LimeSdr => &[(100e3, 3.8e9)],
            // As it is sold. Some owners stretch it to 70 MHz to 6 GHz.
            Kind::PlutoSdr => &[(325e6, 3.8e9)],
            Kind::Other => &[(1e3, 6e9)],
        }
    }

    pub fn covers(self, hz: f64) -> bool {
        self.tunes().iter().any(|(low, high)| (*low..=*high).contains(&hz))
    }

    pub fn rates(self) -> RangeInclusive<u32> {
        match self {
            Kind::Sdrplay => 62_500..=MOST_RATE,
            Kind::RtlSdr => 900_100..=3_200_000,
            Kind::Airspy => 2_500_000..=MOST_RATE,
            Kind::AirspyHf => 192_000..=912_000,
            Kind::HackRf => 2_000_000..=MOST_RATE,
            Kind::LimeSdr => 100_000..=MOST_RATE,
            Kind::PlutoSdr => 521_000..=MOST_RATE,
            Kind::Other => 50_000..=MOST_RATE,
        }
    }

    /// The ones to offer. An Airspy can do only these.
    pub fn usual_rates(self) -> &'static [u32] {
        match self {
            Kind::Sdrplay => &[
                250_000, 500_000, 1_000_000, 2_000_000, 3_000_000, 4_000_000, 5_000_000, 6_000_000, 8_000_000,
                10_000_000,
            ],
            Kind::RtlSdr => &[1_024_000, 1_800_000, 2_048_000, 2_400_000, 2_560_000, 3_200_000],
            // The R2 has the first and the last, the Mini those between.
            Kind::Airspy => &[2_500_000, 3_000_000, 6_000_000, 10_000_000],
            Kind::AirspyHf => &[192_000, 256_000, 384_000, 456_000, 768_000, 912_000],
            Kind::HackRf => &[2_000_000, 4_000_000, 6_000_000, 8_000_000, 10_000_000],
            Kind::LimeSdr | Kind::Other => {
                &[250_000, 500_000, 1_000_000, 2_000_000, 4_000_000, 6_000_000, 8_000_000, 10_000_000]
            }
            Kind::PlutoSdr => &[1_000_000, 2_000_000, 3_000_000, 4_000_000, 6_000_000, 8_000_000, 10_000_000],
        }
    }

    pub fn takes(self, rate: u32) -> bool {
        let any = !matches!(self, Kind::Airspy | Kind::AirspyHf);
        rate.is_multiple_of(100) && self.rates().contains(&rate) && (any || self.usual_rates().contains(&rate))
    }

    /// What SoapySDR calls its driver.
    pub fn driver(self) -> Option<&'static str> {
        Some(match self {
            Kind::Sdrplay => "sdrplay",
            Kind::RtlSdr => "rtlsdr",
            Kind::Airspy => "airspy",
            Kind::AirspyHf => "airspyhf",
            Kind::HackRf => "hackrf",
            Kind::LimeSdr => "lime",
            Kind::PlutoSdr => "plutosdr",
            Kind::Other => return None,
        })
    }

    /// The one whose driver is called this. Drivers nobody here knows are of another kind.
    pub fn of_driver(driver: &str) -> Self {
        let known =
            [Self::Sdrplay, Self::RtlSdr, Self::Airspy, Self::AirspyHf, Self::HackRf, Self::LimeSdr, Self::PlutoSdr];
        known.into_iter().find(|k| k.driver() == Some(driver)).unwrap_or(Self::Other)
    }

    /// For the kinds that have no automatic gain of their own, or none that is good enough.
    fn steps(self) -> Vec<String> {
        match self {
            Kind::AirspyHf | Kind::PlutoSdr | Kind::Other => Vec::new(),
            _ => (0..=20).map(|n| self.gain(Some(n * 5))).collect(),
        }
    }

    /// Gain in the driver's own terms. The SDRplay counts what it takes away, in
    /// two places; its first stage has fewer steps on shortwave, so use only those.
    fn gain(self, gain: Option<u8>) -> String {
        let Some(gain) = gain else { return "auto".into() };
        let part = f64::from(gain) / 100.0;
        let less = 1.0 - part;
        match self {
            Kind::Sdrplay => format!("RFGR={:.0},IFGR={:.0}", less * 6.0, 20.0 + less * 39.0),
            // Three stages of 15 steps.
            Kind::Airspy => format!("LNA={0:.0},MIX={0:.0},VGA={0:.0}", part * 15.0),
            // An attenuator of 48 dB in steps of 6, and an amplifier for the last 6.
            Kind::AirspyHf => {
                let step = (part * 9.0).round();
                format!("RF={:.0},LNA={}", (step * 6.0 - 48.0).min(0.0), if step > 8.0 { 6 } else { 0 })
            }
            // The amplifier in front stays off: strong signals can destroy it.
            Kind::HackRf => {
                format!("AMP=0,LNA={:.0},VGA={:.0}", (part * 5.0).round() * 8.0, (part * 31.0).round() * 2.0)
            }
            Kind::LimeSdr => format!("{:.0}", part * 73.0 - 12.0),
            Kind::PlutoSdr => format!("{:.0}", part * 71.0),
            Kind::RtlSdr | Kind::Other => format!("{:.1}", f64::from(gain) / 2.0),
        }
    }
}

/// A band a radio can be put on, and what the server does there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "BandProfile"))]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub low_hz: f64,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub high_hz: f64,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub center_hz: f64,
    pub rate: u32,
    /// Only the owner may put the radio here, and only the owner sees the button.
    #[serde(default)]
    pub owner_only: bool,
    /// What a first-time listener hears. The strongest signals when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, as = "Option<(cq_proto::types::Hz, Mode)>"))]
    pub opens_with: Option<(f64, Mode)>,
    /// When it has to differ from the radio's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub gain: Option<u8>,
    /// Where each named part begins. When left out they come from the band plan; an empty list
    /// stays empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, as = "Option<Vec<(cq_proto::types::Hz, String)>>"))]
    pub segments: Option<Vec<(f64, String)>>,
    /// Text decoders that always run while the radio is here, with the
    /// frequency to tune each to.
    #[serde(default)]
    #[cfg_attr(test, ts(as = "Vec<(String, cq_proto::types::Hz)>"))]
    pub background: Vec<(String, f64)>,
    /// Where each transmission is recorded for the owner, and in which mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional = nullable, as = "Vec<(cq_proto::types::Hz, Mode)>"))]
    pub recorders: Vec<(f64, Mode)>,
}

impl Profile {
    pub fn band(&self) -> Band {
        let Self {
            id,
            name,
            low_hz,
            high_hz,
            center_hz,
            rate,
            owner_only,
            opens_with,
            gain: _,
            segments,
            background: _,
            recorders: _,
        } = self.clone();
        let segments = segments.unwrap_or_default();
        Band { id, name, low_hz, high_hz, center_hz, rate, segments, opens_with, owner_only, on: false }
    }

    fn check(&self, device: &Device) -> anyhow::Result<()> {
        let kind = device.kind;
        check_id(&self.id)?;
        check_name(&self.name)?;
        ensure!(self.id != RECORDING, "a band can't be called {RECORDING}");
        let mhz = |hz: f64| hz / 1e6;
        if !kind.takes(self.rate) {
            let rates = kind.rates();
            ensure!(rates.contains(&self.rate), "the sample rate must be from {} to {}", rates.start(), rates.end());
            let possible: Vec<_> = kind.usual_rates().iter().map(u32::to_string).collect();
            ensure!(!self.rate.is_multiple_of(100), "the sample rate has to be one of {}", possible.join(", "));
            bail!("the sample rate must be a round number");
        }
        if !device.covers(self.center_hz) {
            let all: Vec<_> = device.tunes().iter().map(|(a, b)| format!("{} to {}", mhz(*a), mhz(*b))).collect();
            let (all, center) = (all.join(" and "), mhz(self.center_hz));
            ensure!(
                kind != Kind::RtlSdr || device.stick.is_some() || self.center_hz >= Stick::TUNER_HZ.0,
                "this stick covers {all} MHz, and the center is {center} MHz. An RTL-SDR Blog V4, direct sampling or \
                 an upconverter goes lower: choose it for the radio, under “Below 24 MHz”"
            );
            bail!("this radio covers {all} MHz, and the center is {center} MHz");
        }
        ensure!(
            self.low_hz > 0.0 && self.low_hz < self.high_hz && self.high_hz < 1e11,
            "check where it begins and ends"
        );
        let reach = f64::from(self.rate) * cq_proto::usable_part(self.rate);
        ensure!(
            self.low_hz < self.center_hz + reach && self.high_hz > self.center_hz - reach,
            "the radio would not hear any of it with this center and sample rate"
        );
        let inside = |hz: f64| (self.low_hz..=self.high_hz).contains(&hz);
        if let Some((hz, _)) = self.opens_with {
            ensure!(inside(hz), "it opens at {} MHz, which is outside it", mhz(hz));
        }
        ensure!(self.gain.is_none_or(|g| g <= 100), "gain goes from 0 to 100");
        let segments = self.segments.as_deref().unwrap_or_default();
        ensure!(segments.len() <= MOST_PARTS, "it has too many named parts");
        for (hz, name) in segments {
            check_name(name)?;
            ensure!(hz.is_finite(), "a named part has no frequency");
        }
        ensure!(self.background.len() <= MOST_BACKGROUND, "it has too many decoders");
        for (decoder, hz) in &self.background {
            check_id(decoder)?;
            ensure!(inside(*hz), "{decoder} at {} MHz is outside it", mhz(*hz));
        }
        ensure!(self.recorders.len() <= MOST_RECORDERS, "it can have {MOST_RECORDERS} recorders");
        for (hz, mode) in &self.recorders {
            ensure!(recorder::input(*mode).is_some(), "the recorder can't keep that mode");
            ensure!(inside(*hz), "the recorder at {} MHz is outside it", mhz(*hz));
        }
        Ok(())
    }
}

impl Device {
    /// From and to in Hz.
    pub fn tunes(&self) -> Vec<(f64, f64)> {
        if self.kind == Kind::RtlSdr { vec![Stick::covers(self.stick)] } else { self.kind.tunes().to_vec() }
    }

    fn covers(&self, hz: f64) -> bool {
        self.tunes().iter().any(|(low, high)| (*low..=*high).contains(&hz))
    }

    /// What only `rtl_tcp` can be told to do, if it has to.
    pub fn needs_rtl_tcp(&self) -> Option<&'static str> {
        match self.stick {
            _ if self.bias_tee => Some("the bias tee"),
            Some(Stick::Direct) => Some("direct sampling"),
            _ => None,
        }
    }

    fn check_stick(&self) -> anyhow::Result<()> {
        if self.kind != Kind::RtlSdr {
            ensure!(self.stick.is_none() && !self.bias_tee, "only an RTL-SDR stick has “Below 24 MHz” and a bias tee");
        }
        if let Some(Stick::Upconverter(offset)) = self.stick {
            let (low, high) = Stick::OFFSETS_HZ;
            ensure!(
                (low..=high).contains(&offset),
                "an upconverter's frequency is from {} to {} MHz",
                low / 1e6,
                high / 1e6
            );
        }
        if let (Some(what), Some(Runs::Here { program, .. } | Runs::There { program, .. })) =
            (self.needs_rtl_tcp(), &self.runs)
        {
            ensure!(
                *program == Program::RtlTcp,
                "{what} needs rtl_tcp, and this radio uses {}: choose it under “Its program”",
                program.name()
            );
        }
        Ok(())
    }

    /// What to tell the driver before it goes to this band.
    pub fn setup(&self, band: Option<&Profile>) -> Setup {
        // A filter must not block the very band it is set for.
        let clear =
            |blocked: std::ops::Range<f64>| band.is_none_or(|b| b.high_hz <= blocked.start || b.low_hz >= blocked.end);
        let fm = self.block_fm && clear(530e3..1.71e6) && clear(80e6..115e6);
        let filters = format!("rfnotch_ctrl={fm},dabnotch_ctrl={}", self.block_dab && clear(155e6..235e6));
        let gain = band.and_then(|b| b.gain).or(self.gain);
        Setup {
            antenna: self.antenna.clone(),
            gain: self.kind.gain(gain),
            steps: if gain.is_none() { self.kind.steps() } else { Vec::new() },
            ppm: self.ppm,
            settings: (self.kind == Kind::Sdrplay).then_some(filters),
            stick: self.stick,
            bias_tee: self.bias_tee,
        }
    }

    /// The band to rest on at this time.
    pub fn rests_on(&self, now_ms: u64, place: Option<Place>) -> Option<&Profile> {
        let minute = (now_ms / 60_000 % 1440) as u16;
        let sun = place.map(|p| p.sun(now_ms));
        let today = self.rest.iter().filter_map(|(when, id)| Some((when.today(sun)?, id)));
        let mut today: Vec<_> = today.collect();
        today.sort_by_key(|(from, _)| *from);
        let (_, id) = today.iter().rev().find(|(from, _)| *from <= minute).or(today.last())?;
        self.band(id)
    }

    pub fn bands(&self) -> Vec<Band> {
        self.bands.iter().map(Profile::band).collect()
    }

    pub fn band(&self, id: &str) -> Option<&Profile> {
        self.bands.iter().find(|b| b.id == id)
    }
}

impl Device {
    /// No radio at all, for those who wait for one. Nothing in the settings can have this id.
    pub fn waiting() -> Self {
        let (id, name) = ("~waiting".to_owned(), "Waiting".to_owned());
        let band = Profile {
            id: id.clone(),
            name: name.clone(),
            low_hz: 950e3,
            high_hz: 1.05e6,
            center_hz: 1e6,
            rate: 250_000,
            owner_only: false,
            opens_with: None,
            gain: None,
            segments: None,
            background: Vec::new(),
            recorders: Vec::new(),
        };
        let usual = Radios::default().running().clone();
        Self { id, name, on: true, runs: None, rest: Vec::new(), bands: vec![band], ..usual }
    }
}

impl Radios {
    /// The bands a radio of this kind begins with, on the first start with one.
    pub fn prepare(dir: &Path, kind: Kind) -> anyhow::Result<()> {
        if dir.join(FILE).exists() {
            return Ok(());
        }
        Self::beginning(kind)?.save(dir)
    }

    fn beginning(kind: Kind) -> anyhow::Result<Self> {
        match kind {
            Kind::Sdrplay => Self::parse(DEFAULTS),
            Kind::RtlSdr => Self::parse(RTL_DEFAULTS),
            _ => Ok(finding::first_radio(kind, plan::here())),
        }
    }

    /// Read them, or start with the bands an older `config.toml` has, or with a few usual ones.
    pub fn open(dir: &Path, config: &Config) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                if !config.bands.is_empty() {
                    tracing::warn!("the bands in config.toml are no longer used; they are in {FILE}");
                }
                Self::parse(&text).with_context(|| format!("mistake in {}", path.display()))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let radios = Self::first(config)?;
                radios.save(dir)?;
                Ok(radios)
            }
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Those a station begins with.
    fn first(config: &Config) -> anyhow::Result<Self> {
        let mut radios = Self::default();
        if !config.bands.is_empty() {
            radios.radios[0].bands.clone_from(&config.bands);
            radios.check().context("mistake in the bands in config.toml")?;
        }
        Ok(radios)
    }

    /// What [`Radios::open`] would give, without writing anything. `first` is for
    /// [`Radios::prepare`].
    pub fn look(dir: &Path, config: &Config, first: Option<Kind>) -> anyhow::Result<Self> {
        match fs::read_to_string(dir.join(FILE)) {
            Ok(text) => Self::parse(&text).with_context(|| format!("mistake in {FILE}")),
            Err(e) if e.kind() == ErrorKind::NotFound => first.map_or_else(|| Self::first(config), Self::beginning),
            Err(e) => Err(e).with_context(|| format!("cannot read {FILE}")),
        }
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let radios: Self = toml::from_str(text)?;
        radios.check()?;
        Ok(radios)
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        files::replace(dir, FILE, format!("{NOTE}{}", toml::to_string(self)?).as_bytes())
    }

    pub fn on(&self) -> impl Iterator<Item = &Device> {
        self.radios.iter().filter(|r| r.on)
    }

    /// The first radio in use. [`Radios::check`] makes sure there is one, with a band.
    pub fn running(&self) -> &Device {
        self.radios.iter().find(|r| r.on).unwrap_or(&self.radios[0])
    }

    /// Mistakes are explained to the owner.
    pub fn check(&self) -> anyhow::Result<()> {
        ensure!(self.radios.len() <= MOST_RADIOS, "there can be {MOST_RADIOS} radios");
        ensure!(self.on().next().is_some(), "at least one radio has to be on");
        for r in self.on() {
            ensure!(!r.bands.is_empty(), "{} needs at least one band", r.name);
        }
        let (mut ids, mut bands) = (HashSet::new(), HashSet::new());
        for r in &self.radios {
            check_id(&r.id)?;
            check_name(&r.name)?;
            ensure!(ids.insert(&r.id), "two radios have the id {}", r.id);
            ensure!(r.bands.len() <= MOST_BANDS, "{} can have {MOST_BANDS} bands", r.name);
            ensure!(r.gain.is_none_or(|g| g <= 100), "{}: gain goes from 0 to 100", r.name);
            ensure!((-1000.0..=1000.0).contains(&r.ppm), "{}: check the frequency correction", r.name);
            // It is sent to the driver on a line of its own.
            let plain = |a: &String| {
                (1..=LONGEST_NAME).contains(&a.len())
                    && a.chars().all(|c| c.is_ascii_alphanumeric() || " -_/.()".contains(c))
            };
            ensure!(r.antenna.as_ref().is_none_or(plain), "{}: check the antenna's name", r.name);
            ensure!(r.rest.len() <= MOST_RESTS, "{} can change bands by itself {MOST_RESTS} times a day", r.name);
            let (mut fixed, mut daylight) = (Vec::new(), Vec::new());
            for (when, _) in &r.rest {
                match when {
                    When::At(minute) => fixed.push(*minute),
                    When::Daylight(d) => daylight.push(*d),
                }
            }
            ensure!(fixed.iter().all(|m| *m < 1440), "a day has 24 hours");
            let near = daylight.iter().all(|d| (-MOST_OFFSET..=MOST_OFFSET).contains(&d.offset));
            ensure!(near, "a band can begin up to {} hours before or after sunrise or sunset", MOST_OFFSET / 60);
            let twice = daylight.iter().enumerate().any(|(i, d)| daylight[..i].contains(d));
            ensure!(fixed.is_sorted_by(|a, b| a < b) && !twice, "two bands can't begin at the same time");
            r.check_stick().with_context(|| r.name.clone())?;
            if let Some(runs) = &r.runs {
                runs.check(r.kind).with_context(|| r.name.clone())?;
            }
            for (_, id) in &r.rest {
                ensure!(r.band(id).is_some(), "{} can't rest on a band it doesn't have", r.name);
            }
            for b in &r.bands {
                b.check(r).with_context(|| b.name.clone())?;
                ensure!(bands.insert(&b.id), "two bands have the id {}", b.id);
            }
        }
        Ok(())
    }

    /// Name the parts of bands that don't say theirs, where the amateur band plan does.
    pub fn name_parts(&mut self) {
        for b in self.radios.iter_mut().flat_map(|r| &mut r.bands) {
            b.segments.get_or_insert_with(|| plan::parts(b.low_hz, b.high_hz));
        }
    }

    /// The same for bands without any, as files from before have them. Only when the server starts:
    /// later that would add to what the owner changes, and stay when it is undone.
    pub fn name_all_parts(&mut self) {
        for b in self.radios.iter_mut().flat_map(|r| &mut r.bands) {
            b.segments = b.segments.take().filter(|s| !s.is_empty());
        }
        self.name_parts();
    }

    /// An id that is still free, made from a name.
    pub fn new_id(&self, name: &str) -> String {
        let mut base: String = name.to_lowercase().chars().filter(char::is_ascii_alphanumeric).take(24).collect();
        if base.is_empty() || base == RECORDING {
            base = "band".into();
        }
        let taken: HashSet<&str> =
            self.radios.iter().flat_map(|r| r.bands.iter().map(|b| &*b.id).chain([&*r.id])).collect();
        let numbered = (2..).map(|n| format!("{base}-{n}"));
        [base.clone()].into_iter().chain(numbered).find(|id| !taken.contains(id.as_str())).unwrap_or(base)
    }
}

fn check_id(id: &str) -> anyhow::Result<()> {
    let plain = id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ensure!(plain && (1..=LONGEST_NAME).contains(&id.len()), "an id is made of letters, digits and -");
    Ok(())
}

fn check_name(name: &str) -> anyhow::Result<()> {
    let count = name.chars().count();
    ensure!(!name.trim().is_empty(), "something has no name");
    ensure!(count <= LONGEST_NAME && !name.chars().any(char::is_control), "names have at most {LONGEST_NAME} letters");
    Ok(())
}

impl Default for Radios {
    fn default() -> Self {
        Self::parse(DEFAULTS).expect("the built-in radios are checked by a test")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_radios_survive_saving() {
        let radios = Radios::default();
        assert_eq!(Radios::parse(&toml::to_string(&radios).expect("writes")).expect("reads"), radios);
        assert_eq!(radios.running().bands[0].id, "80m");
    }

    #[test]
    fn a_stick_begins_with_bands_it_can_hear() {
        let dir = tempfile::tempdir().expect("a folder");
        Radios::prepare(dir.path(), Kind::RtlSdr).expect("written");
        let radios = Radios::open(dir.path(), &Config::default()).expect("valid");
        assert_eq!((radios.running().kind, radios.running().bands.len()), (Kind::RtlSdr, 6));
        assert_eq!(radios.running().setup(None).steps.len(), 21);
        // What the owner has made of them stays.
        Radios::default().save(dir.path()).expect("written");
        Radios::prepare(dir.path(), Kind::RtlSdr).expect("nothing to do");
        assert_eq!(Radios::open(dir.path(), &Config::default()).expect("valid"), Radios::default());
    }

    #[test]
    fn another_radio_begins_with_bands_it_can_hear() {
        for driver in ["hackrf", "airspyhf", "bladerf"] {
            let dir = tempfile::tempdir().expect("a folder");
            let kind = Kind::of_driver(driver);
            let seen = Radios::look(dir.path(), &Config::default(), Some(kind)).expect("valid");
            Radios::prepare(dir.path(), kind).expect("written");
            let radios = Radios::open(dir.path(), &Config::default()).expect("valid");
            assert_eq!(radios, seen, "a check says what the server will do");
            let radio = radios.running();
            assert!(radio.kind == kind && radio.runs.is_none() && !radio.bands.is_empty(), "{driver}");
        }
        assert_eq!(Kind::of_driver("bladerf"), Kind::Other);
    }

    #[test]
    fn parts_are_named_once_and_not_again_by_every_change() {
        let mut radios = Radios::default();
        let named = radios.radios[0].bands[0].segments.clone();
        assert!(named.as_ref().is_some_and(|s| !s.is_empty()));
        // Somebody who wants none keeps none, and a band that doesn't say gets them.
        radios.radios[0].bands[0].segments = Some(Vec::new());
        radios.radios[0].bands[1].segments = None;
        radios.name_parts();
        assert_eq!(radios.radios[0].bands[0].segments, Some(Vec::new()));
        assert_eq!(radios.radios[0].bands[1].segments, Radios::default().radios[0].bands[1].segments);
        // Files from before have them empty without anybody having wanted that.
        radios.name_all_parts();
        assert_eq!(radios.radios[0].bands[0].segments, named);
    }

    #[test]
    fn recorders_survive_saving() {
        let mut radios = Radios::default();
        radios.radios[0].bands[0].recorders = vec![(3_905_000.0, Mode::Lsb)];
        assert_eq!(Radios::parse(&toml::to_string(&radios).expect("writes")).expect("reads"), radios);
    }

    #[test]
    fn rests_by_the_clock() {
        let mut radios = Radios::default();
        let r = &mut radios.radios[0];
        assert!(r.rests_on(0, None).is_none());
        r.rest = vec![(When::At(60), "80m".into()), (When::At(780), "20m".into())];
        let at = |minute: u64| r.rests_on(minute * 60_000, None).map(|b| b.id.clone()).expect("a band");
        assert_eq!([at(0), at(60), at(779), at(780), at(1439)], ["20m", "80m", "80m", "20m", "20m"]);
        radios.check().expect("valid");
        assert_eq!(Radios::parse(&toml::to_string(&radios).expect("writes")).expect("reads"), radios);
        for bad in [vec![(1440, "80m".into())], vec![(5, "80m".into()), (5, "20m".into())], vec![(1, "gone".into())]] {
            radios.radios[0].rest = bad.into_iter().map(|(m, id)| (When::At(m), id)).collect();
            assert!(radios.check().is_err());
        }
    }

    #[test]
    fn rests_by_the_sun() {
        let mut radios = Radios::default();
        let sun = |sun, offset| When::Daylight(Daylight { sun, offset });
        radios.radios[0].rest = vec![
            (When::At(720), "40m".into()),
            (sun(Edge::Rise, -30), "20m".into()),
            (sun(Edge::Set, 45), "80m".into()),
        ];
        radios.check().expect("valid");
        assert_eq!(Radios::parse(&toml::to_string(&radios).expect("writes")).expect("reads"), radios);
        let json = serde_json::to_string(&radios).expect("writes");
        assert!(json.contains(r#"[[720,"40m"],[{"sun":"rise","offset":-30},"20m"]"#), "{json}");
        assert_eq!(serde_json::from_str::<Radios>(&json).expect("reads"), radios);

        const JUNE_21: u64 = 20_625 * 86_400_000;
        let r = &radios.radios[0];
        let at =
            |minute: u64, lat, lon| r.rests_on(JUNE_21 + minute * 60_000, Place::new(lat, lon)).map(|b| b.id.as_str());
        // At Greenwich it rises at 03:43 and sets at 20:21.
        let greenwich = |minute| at(minute, 51.48, 0.0);
        assert_eq!([greenwich(0), greenwich(185), greenwich(200)], [Some("80m"), Some("80m"), Some("20m")]);
        assert_eq!([greenwich(730), greenwich(1255), greenwich(1275)], [Some("40m"), Some("40m"), Some("80m")]);
        // In Denver sunset is at 02:31 the next day in UTC.
        assert_eq!([at(170, 39.7, -105.0), at(200, 39.7, -105.0)], [Some("40m"), Some("80m")]);
        // Where the sun never sets it is always day, and where it never rises always night.
        assert_eq!(
            [at(5, 78.0, 15.0), at(700, 78.0, 15.0), at(1439, 78.0, 15.0)],
            [Some("20m"), Some("20m"), Some("40m")]
        );
        assert_eq!(at(5, -78.0, 15.0), Some("80m"));
        // Without a place only the clock counts.
        assert_eq!(r.rests_on(0, None).map(|b| b.id.as_str()), Some("40m"));

        for bad in [
            vec![(sun(Edge::Rise, 361), "80m".into())],
            vec![(sun(Edge::Rise, 5), "80m".into()), (sun(Edge::Rise, 5), "20m".into())],
        ] {
            radios.radios[0].rest = bad;
            assert!(radios.check().is_err());
        }
        assert!(serde_json::from_str::<When>(r#"{"sun":"noon"}"#).is_err());
    }

    #[test]
    fn other_kinds_know_their_limits() {
        let mut radios = Radios::default();
        let mut with = |kind, center_hz: f64, rate| {
            let r = &mut radios.radios[0];
            r.kind = kind;
            r.bands.truncate(1);
            r.bands[0] = Profile {
                low_hz: center_hz - 50e3,
                high_hz: center_hz + 50e3,
                center_hz,
                rate,
                background: vec![],
                ..r.bands[0].clone()
            };
            radios.check().map_err(|e| format!("{e:#}"))
        };
        assert!(with(Kind::AirspyHf, 7e6, 768_000).is_ok());
        assert!(with(Kind::AirspyHf, 45e6, 768_000).expect_err("a hole").contains("0.001 to 31 and 60 to 260 MHz"));
        assert!(with(Kind::AirspyHf, 7e6, 500_000).expect_err("a fixed list").contains("192000, 256000"));
        assert!(with(Kind::Airspy, 146e6, 2_500_000).is_ok() && with(Kind::Airspy, 7e6, 2_500_000).is_err());
        assert!(with(Kind::HackRf, 146e6, 1_000_000).is_err());
        assert!(with(Kind::PlutoSdr, 146e6, 1_000_000).is_err() && with(Kind::PlutoSdr, 435e6, 1_000_000).is_ok());
        assert!(with(Kind::LimeSdr, 7e6, 250_050).expect_err("not round").contains("round number"));
        for kind in
            [Kind::Sdrplay, Kind::RtlSdr, Kind::Airspy, Kind::AirspyHf, Kind::HackRf, Kind::LimeSdr, Kind::PlutoSdr]
        {
            assert!(kind.usual_rates().iter().all(|r| kind.takes(*r)), "{kind:?}");
            let r = Device { kind, gain: None, ..Radios::default().radios.remove(0) };
            let setup = r.setup(None);
            // Either it finds its gain by itself or we do.
            assert!(setup.steps.is_empty() == matches!(kind, Kind::AirspyHf | Kind::PlutoSdr), "{kind:?}");
            assert_eq!(setup.settings.is_some(), kind == Kind::Sdrplay);
        }
        let ends = |kind: Kind| [kind.gain(Some(0)), kind.gain(Some(100))];
        assert_eq!(ends(Kind::Airspy), ["LNA=0,MIX=0,VGA=0", "LNA=15,MIX=15,VGA=15"]);
        assert_eq!(ends(Kind::AirspyHf), ["RF=-48,LNA=0", "RF=0,LNA=6"]);
        assert_eq!(ends(Kind::HackRf), ["AMP=0,LNA=0,VGA=0", "AMP=0,LNA=40,VGA=62"]);
        assert_eq!(ends(Kind::LimeSdr), ["-12", "61"]);
        assert_eq!(ends(Kind::PlutoSdr), ["0", "71"]);
    }

    /// A stick with one band of this center.
    fn stick(stick: Option<Stick>, center_hz: f64) -> Radios {
        let mut radios = Radios::default();
        let r = &mut radios.radios[0];
        (r.kind, r.stick) = (Kind::RtlSdr, stick);
        let band = Profile { center_hz, rate: 1_024_000, background: vec![], opens_with: None, ..r.bands[0].clone() };
        r.bands = vec![Profile { low_hz: center_hz - 100e3, high_hz: center_hz + 100e3, ..band }];
        radios
    }

    #[test]
    fn a_stick_goes_as_low_as_its_owner_says() {
        let why = |s, hz| format!("{:#}", stick(s, hz).check().expect_err("too low"));
        let usual = why(None, 7.15e6);
        assert!(
            usual.contains("covers 24 to 1766 MHz") && usual.contains("7.15 MHz") && usual.contains("V4"),
            "{usual}"
        );
        assert!(why(None, 1.8e9).ends_with("this radio covers 24 to 1766 MHz, and the center is 1800 MHz"));
        assert!(why(Some(Stick::Direct), 400e3).contains("0.5 to 1766"));
        for s in [Stick::V4, Stick::Direct, Stick::Upconverter(125e6)] {
            for hz in [7.15e6, 146e6] {
                let radios = stick(Some(s), hz);
                radios.check().expect("covered");
                let text = toml::to_string(&radios).expect("writes");
                assert_eq!(Radios::parse(&text).expect("reads"), radios, "{text}");
                let setup = radios.radios[0].setup(None);
                assert_eq!((setup.stick, setup.bias_tee), (Some(s), false));
            }
        }
        for offset in [f64::NAN, f64::INFINITY, -125e6, 0.0, 23e6, 1.8e9] {
            assert!(why(Some(Stick::Upconverter(offset)), 7.15e6).contains("from 24 to 1700 MHz"));
        }
        for bad in [r#""v5""#, r#"{"upconverter":"x"}"#, r#"{"v4":1}"#, r#"{"upconverter":1e8,"v4":1}"#, "{}"] {
            assert!(serde_json::from_str::<Stick>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_only_a_stick_has_is_refused_elsewhere() {
        let why = |change: fn(&mut Device)| {
            let mut radios = stick(Some(Stick::V4), 7.15e6);
            change(&mut radios.radios[0]);
            format!("{:#}", radios.check().expect_err("a mistake"))
        };
        let there = |program| Some(Runs::There { program, host: "shack".into(), port: 1234, control: None });
        assert!(why(|r| r.kind = Kind::Sdrplay).contains("only an RTL-SDR stick"));
        assert!(why(|r| (r.kind, r.stick, r.bias_tee) = (Kind::HackRf, None, true)).contains("only an RTL-SDR stick"));
        let mut radios = stick(Some(Stick::Direct), 7.15e6);
        radios.radios[0].runs = there(Program::RtlConnector);
        let text = format!("{:#}", radios.check().expect_err("it can't be told"));
        assert!(text.contains("direct sampling needs rtl_tcp") && text.contains("uses rtl_connector"), "{text}");
        radios.radios[0].runs = there(Program::RtlTcp);
        radios.check().expect("this one can");
        (radios.radios[0].stick, radios.radios[0].bias_tee) = (Some(Stick::Upconverter(125e6)), true);
        radios.check().expect("and the bias tee");
        radios.radios[0].runs = there(Program::SoapyConnector);
        assert!(format!("{:#}", radios.check().expect_err("it can't")).contains("the bias tee needs rtl_tcp"));
    }

    #[test]
    fn a_file_without_these_choices_is_written_as_before() {
        let text = toml::to_string(&stick(None, 146e6)).expect("writes");
        assert!(!text.contains("stick") && !text.contains("bias"), "an older version can read it: {text}");
        let radios = Radios::parse(RTL_DEFAULTS).expect("reads");
        assert_eq!((radios.radios[0].stick, radios.radios[0].bias_tee), (None, false));
    }

    #[test]
    fn a_filter_never_blocks_its_own_band() {
        let radios = Radios::default();
        let r = radios.running();
        let filters = |low_hz, high_hz| {
            r.setup(Some(&Profile { low_hz, high_hz, ..r.bands[0].clone() })).settings.expect("an SDRplay has them")
        };
        assert_eq!(filters(91e6, 93e6), "rfnotch_ctrl=false,dabnotch_ctrl=true");
        assert_eq!(filters(1e6, 1.4e6), "rfnotch_ctrl=false,dabnotch_ctrl=true");
        assert_eq!(filters(162e6, 163e6), "rfnotch_ctrl=true,dabnotch_ctrl=false");
        assert_eq!(filters(7e6, 7.3e6), "rfnotch_ctrl=true,dabnotch_ctrl=true");
    }

    #[test]
    fn mistakes_are_explained() {
        let wrong = |change: fn(&mut Device)| {
            let mut radios = Radios::default();
            change(&mut radios.radios[0]);
            format!("{:#}", radios.check().expect_err("a mistake"))
        };
        assert!(wrong(|r| r.on = false).contains("one radio has to be on"));
        assert!(wrong(|r| r.bands.clear()).contains("at least one band"));
        assert!(wrong(|r| r.bands[1].id = "80m".into()).contains("two bands"));
        assert!(wrong(|r| r.bands[0].rate = 1).starts_with("80 m: the sample rate"));
        assert!(wrong(|r| r.bands[0].center_hz = f64::NAN).contains("covers"));
        assert!(wrong(|r| r.bands[0].low_hz = f64::NAN).contains("begins and ends"));
        assert!(wrong(|r| r.bands[0].center_hz = 9e6).contains("not hear any"));
        assert!(wrong(|r| r.bands[0].opens_with = Some((1.0, Mode::Am))).contains("outside"));
        assert!(wrong(|r| r.bands[0].name = "a\nb".into()).contains("names"));
        assert!(wrong(|r| r.antenna = Some("A\nrf_gain:1".into())).contains("antenna"));
        assert!(wrong(|r| r.ppm = f64::INFINITY).contains("correction"));
        assert!(wrong(|r| r.bands[0].recorders = vec![(1.0, Mode::Lsb)]).contains("outside"));
        assert!(wrong(|r| r.bands[0].recorders = vec![(f64::NAN, Mode::Lsb)]).contains("outside"));
        assert!(wrong(|r| r.bands[0].recorders = vec![(3.9e6, Mode::Dmr)]).contains("can't keep"));
        assert!(wrong(|r| r.bands[0].recorders = vec![(3.9e6, Mode::Lsb); 9]).contains("8 recorders"));
    }

    #[test]
    fn several_can_be_on_and_older_files_stay_valid() {
        let mut radios = Radios::default();
        let mut second = radios.radios[0].clone();
        (second.id, second.name) = ("stick".into(), "Stick".into());
        let program = crate::programs::Program::SoapyConnector;
        second.runs = Some(Runs::There { program, host: "shack".into(), port: 1234, control: None });
        second.bands.truncate(1);
        second.bands[0].id = "80m-2".into();
        radios.radios.push(second);
        radios.check().expect("two may be on");
        assert_eq!(radios.on().count(), 2);
        let text = toml::to_string(&radios).expect("writes");
        assert_eq!(Radios::parse(&text).expect("reads"), radios);
        assert!(!DEFAULTS.contains("runs"), "a file from before that could be chosen");
        radios.radios[1].bands[0].id = "80m".into();
        assert!(radios.check().is_err(), "ids are unique over all radios");
        radios.radios[1].bands.clear();
        assert!(format!("{:#}", radios.check().expect_err("nothing to do")).contains("Stick needs"));
    }

    #[test]
    fn gain_is_told_in_the_drivers_terms() {
        let mut r = Radios::default().radios.remove(0);
        assert_eq!(r.setup(None).gain, "auto");
        let steps = r.setup(None).steps;
        assert_eq!((steps[0].as_str(), steps[20].as_str()), ("RFGR=6,IFGR=59", "RFGR=0,IFGR=20"));
        r.gain = Some(100);
        assert_eq!(r.setup(None).gain, "RFGR=0,IFGR=20");
        assert!(r.setup(None).steps.is_empty(), "set by hand");
        let band = Profile { gain: Some(0), ..r.bands[0].clone() };
        assert_eq!(r.setup(Some(&band)).gain, "RFGR=6,IFGR=59");
        assert_eq!(r.setup(None).settings.as_deref(), Some("rfnotch_ctrl=true,dabnotch_ctrl=true"));
        r.kind = Kind::RtlSdr;
        assert_eq!((r.setup(None).gain.as_str(), r.setup(None).settings), ("50.0", None));
    }

    #[test]
    fn ids_are_never_used_twice() {
        let radios = Radios::default();
        assert_eq!(radios.new_id("40 m"), "40m-2");
        assert_eq!(radios.new_id("15 m"), "15m");
        assert_eq!(radios.new_id("Ünï / *"), "n");
        assert_eq!(radios.new_id("***"), "band");
        assert_eq!(radios.new_id("Recording"), "band");
    }
}
