//! Modes that outside programs read from a steady stream: aircraft, APRS,
//! station names, sensors, weather balloons and more.

mod adsb;
mod ais;
mod aprs;
mod data;
mod lora;
mod raw;
mod satellite;

pub use raw::aprs_packet;

use crate::host::{Feed, Format, ProcessDecoder, Program, Read, Reply, find_program};
use cq_proto::{
    DecoderInfo, Epoch, Input, Mode,
    decoder::{Payload, Position},
    privacy::Topic,
};
use std::{path::PathBuf, time::Instant};

pub struct Outside {
    pub info: DecoderInfo,
    program: &'static str,
    args: &'static [&'static str],
    files: &'static [(&'static str, &'static str)],
    format: Format,
    read: Read,
}

const fn info(id: &'static str, name: &'static str, about: &'static str, topic: Topic, input: Input) -> DecoderInfo {
    DecoderInfo { id, name, about, topic, input }
}

const fn iq(rate: u32) -> Input {
    Input::Iq { rate }
}

/// Listens to nothing but its input, and sends nothing anywhere.
const PACKET: &str = "ADEVICE stdin null\nACHANNELS 1\nCHANNEL 0\nMYCALL N0CALL\nAGWPORT 0\nKISSPORT 0\n";
const PACKET_FILES: &[(&str, &str)] = &[("packet.conf", PACKET)];
const JSON_OUT: &str = "decoded:json:file:path=-";
const BALLOON: &[&str] = &["--json", "--ptu2", "-", "48000", "32", "--IQ", "0"];

/// Where FANET is twice as wide as in Europe: the Americas and Australia.
const FANET_WIDE_HZ: std::ops::Range<f64> = 902e6..923e6;

pub static ALL: [Outside; 25] = [
    Outside {
        info: info(
            "meshtastic",
            "Meshtastic",
            "Hikers and hobbyists texting without a phone network",
            Topic::Neighborhood,
            iq(500_000),
        ),
        program: "lorarx",
        args: &[
            "-i",
            "/dev/stdin",
            "-f",
            "f32",
            "-r",
            "500000",
            "-j",
            "/dev/stdout",
            "-W",
            "50",
            "-b",
            "8",
            "-s",
            "11",
            "-s",
            "10",
            "-s",
            "9",
            "-s",
            "8",
            "-s",
            "7",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::meshtastic),
    },
    Outside {
        info: info("meshcore", "MeshCore", "A similar network with repeaters", Topic::Neighborhood, iq(250_000)),
        program: "lorarx",
        args: &[
            "-i",
            "/dev/stdin",
            "-f",
            "f32",
            "-r",
            "250000",
            "-j",
            "/dev/stdout",
            "-W",
            "50",
            "-b",
            "6",
            "-s",
            "7",
            "-s",
            "8",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::meshcore),
    },
    Outside {
        info: info("lorawan", "LoRaWAN", "Meters and sensors calling their network", Topic::Neighborhood, iq(250_000)),
        program: "lorarx",
        args: &[
            "-i",
            "/dev/stdin",
            "-f",
            "f32",
            "-r",
            "250000",
            "-j",
            "/dev/stdout",
            "-b",
            "7",
            "-s",
            "12",
            "-s",
            "11",
            "-s",
            "10",
            "-s",
            "9",
            "-s",
            "8",
            "-s",
            "7",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::lorawan),
    },
    Outside {
        info: info(
            "loraaprs",
            "LoRa APRS",
            "Places and messages from amateurs, over long distances",
            Topic::PositionReport,
            iq(250_000),
        ),
        program: "lorarx",
        args: &[
            "-i",
            "/dev/stdin",
            "-f",
            "f32",
            "-r",
            "250000",
            "-j",
            "/dev/stdout",
            "-W",
            "50",
            "-b",
            "7",
            "-s",
            "12",
            "-s",
            "9",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::lora_aprs),
    },
    Outside {
        info: info("fanet", "FANET", "Paragliders and their weather stations", Topic::Aircraft, iq(500_000)),
        program: "lorarx",
        args: &["-i", "/dev/stdin", "-f", "f32", "-r", "500000", "-j", "/dev/stdout", "-s", "7", "-b", "8"],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::fanet),
    },
    Outside {
        info: info(
            "wmbus",
            "Meters",
            "Water, heat and gas meters, mostly in Europe",
            Topic::Neighborhood,
            iq(1_200_000),
        ),
        program: "rtl_433",
        args: &[
            "-r", "cf32:-", "-s", "1200000", "-R", "104", "-R", "105", "-R", "106", "-R", "107", "-F", "json", "-M",
            "level",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::sensor),
    },
    Outside {
        info: info(
            "mts01",
            "Weather balloon MTS01",
            "The same for balloons made by Meteosis",
            Topic::PublicService,
            iq(48_000),
        ),
        program: "mts01mod",
        args: &["--json", "-", "48000", "32", "--IQ", "0"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::balloon),
    },
    Outside {
        info: info("hfdl", "HFDL", "Airliners far out over the ocean, on shortwave", Topic::Aircraft, iq(12_000)),
        program: "dumphfdl",
        args: &[
            "--iq-file",
            "-",
            "--sample-format",
            "CF32",
            "--sample-rate",
            "12000",
            "--centerfreq",
            "0",
            "--output",
            JSON_OUT,
            "0",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::hfdl),
    },
    Outside {
        info: info(
            "acars",
            "ACARS",
            "Short messages between airliners and their company",
            Topic::Aircraft,
            Input::Audio { mode: Mode::Am, rate: 12_000, low_hz: -5000.0, high_hz: 5000.0 },
        ),
        program: "acarsdec",
        args: &["--sndfile", "/dev/stdin,subtype=6", "--output", "json:file"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::acars),
    },
    Outside {
        info: info("vdl2", "VDL2", "Like ACARS but faster, near airports", Topic::Aircraft, iq(105_000)),
        program: "dumpvdl2",
        args: &["--iq-file", "-", "--oversample", "1", "--sample-format", "S16_LE", "--output", JSON_OUT],
        files: &[],
        format: Format::Louder(4),
        read: Read::Json(data::vdl2),
    },
    Outside {
        info: info("adsb", "ADS-B", "Where aircraft are, how high and how fast", Topic::Aircraft, iq(2_400_000)),
        program: "dump1090",
        args: &["--ifile", "-", "--iformat", "SC16", "--raw"],
        files: &[],
        format: Format::Louder(4),
        read: Read::Own(|| {
            let mut sky = adsb::Sky::default();
            Box::new(move |line| sky.read(line, Instant::now()))
        }),
    },
    Outside {
        info: info("uat", "UAT", "Small aircraft in the United States, on 978 MHz", Topic::Aircraft, iq(2_083_300)),
        program: "dump978",
        args: &["--stdin", "--format", "CF32H", "--json-stdout"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::uat),
    },
    Outside {
        info: info(
            "aprs",
            "APRS",
            "Places, weather and short messages from amateurs",
            Topic::PositionReport,
            Input::Audio { mode: Mode::Fm, rate: 48_000, low_hz: -6500.0, high_hz: 6500.0 },
        ),
        program: "direwolf",
        args: &["-r", "48000", "-b", "16", "-B", "1200", "-t", "0", "-q", "hd", "-c", "packet.conf", "-"],
        files: PACKET_FILES,
        format: Format::I16,
        read: Read::Lines(aprs::read),
    },
    Outside {
        info: info(
            "packet",
            "Packet",
            "The same on shortwave, much slower",
            Topic::PositionReport,
            Input::Audio { mode: Mode::Usb, rate: 48_000, low_hz: 1000.0, high_hz: 2400.0 },
        ),
        program: "direwolf",
        args: &["-r", "48000", "-b", "16", "-B", "300", "-t", "0", "-q", "hd", "-c", "packet.conf", "-"],
        files: PACKET_FILES,
        format: Format::I16,
        read: Read::Lines(aprs::read),
    },
    Outside {
        info: info(
            "rds",
            "Station names",
            "What an FM station calls itself and what it is playing",
            Topic::PublicService,
            iq(192_000),
        ),
        program: "redsea",
        args: &["-r", "192000", "--rbds"],
        files: &[],
        format: Format::Fm,
        read: Read::Own(|| {
            let mut station = data::Station::default();
            Box::new(move |line| station.read(line))
        }),
    },
    Outside {
        info: info(
            "ism",
            "Sensors",
            "Thermometers, tires and switches in the neighborhood",
            Topic::Neighborhood,
            iq(250_000),
        ),
        program: "rtl_433",
        args: &["-r", "cf32:-", "-s", "250000", "-F", "json", "-M", "level", "-Y", "autolevel"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::sensor),
    },
    Outside {
        info: info(
            "msk144",
            "MSK144",
            "Contacts bounced off the trails of meteors",
            Topic::HamContact,
            Input::Audio { mode: Mode::Usb, rate: 12_000, low_hz: 100.0, high_hz: 3000.0 },
        ),
        program: "msk144decoder",
        args: &[],
        files: &[],
        format: Format::I16,
        read: Read::Lines(data::msk144),
    },
    Outside {
        info: info(
            "rs41",
            "Weather balloon RS41",
            "Where a weather balloon is and what it measures",
            Topic::PublicService,
            iq(48_000),
        ),
        program: "rs41mod",
        args: BALLOON,
        files: &[],
        format: Format::F32,
        read: Read::Json(data::balloon),
    },
    Outside {
        info: info(
            "dfm",
            "Weather balloon DFM",
            "The same for balloons made by Graw",
            Topic::PublicService,
            iq(48_000),
        ),
        program: "dfm09mod",
        args: &["--json", "--ptu", "--auto", "-", "48000", "32", "--IQ", "0"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::balloon),
    },
    Outside {
        info: info(
            "m10",
            "Weather balloon M10",
            "The same for balloons made by Meteomodem",
            Topic::PublicService,
            iq(48_000),
        ),
        program: "m10mod",
        args: &["--json", "--ptu", "-", "48000", "32", "--IQ", "0"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::balloon),
    },
    Outside {
        info: info(
            "m20",
            "Weather balloon M20",
            "The same for the newer ones by Meteomodem",
            Topic::PublicService,
            iq(48_000),
        ),
        program: "m20mod",
        args: &["--json", "--ptu", "-", "48000", "32", "--IQ", "0"],
        files: &[],
        format: Format::F32,
        read: Read::Json(data::balloon),
    },
    Outside {
        info: info(
            "meshcom",
            "MeshCom",
            "Amateurs texting and telling where they are, mostly in Europe",
            Topic::PositionReport,
            iq(500_000),
        ),
        program: "lorarx",
        args: &[
            "-i",
            "/dev/stdin",
            "-f",
            "f32",
            "-r",
            "500000",
            "-j",
            "/dev/stdout",
            "-W",
            "50",
            "-b",
            "8",
            "-s",
            "11",
        ],
        files: &[],
        format: Format::F32,
        read: Read::Json(lora::meshcom),
    },
    Outside {
        info: info("ais", "Ships", "Where ships are, how fast and where to", Topic::PositionReport, iq(48_000)),
        program: "direwolf",
        args: &["-r", "48000", "-b", "16", "-B", "AIS", "-t", "0", "-q", "hd", "-c", "packet.conf", "-"],
        files: PACKET_FILES,
        format: Format::Fm,
        read: Read::Own(|| {
            let mut fleet = ais::Fleet::default();
            Box::new(move |line| fleet.read(line))
        }),
    },
    Outside {
        info: info(
            "meteor",
            "Meteor",
            "Pictures from the Russian weather satellites Meteor-M2, line by line as they pass",
            Topic::PublicService,
            iq(144_000),
        ),
        program: "satellite-pictures",
        args: &["meteor"],
        files: &[],
        format: Format::F32,
        read: Read::Json(satellite::line),
    },
    Outside {
        info: info(
            "elektro",
            "Elektro",
            "The whole Earth, from the Russian weather satellites Elektro-L that stand still in the sky",
            Topic::PublicService,
            iq(600_000),
        ),
        program: "satellite-pictures",
        args: &["elektro"],
        files: &[],
        format: Format::F32,
        read: Read::Json(satellite::line),
    },
];

impl Outside {
    pub fn program(&self) -> Result<PathBuf, String> {
        find_program(self.program.as_ref())
    }

    pub fn open(&'static self, freq_hz: f64, epoch: Option<Epoch>) -> Result<ProcessDecoder, String> {
        let mut args: Vec<String> = self.args.iter().map(|a| (*a).to_owned()).collect();
        if self.info.id == "fanet"
            && FANET_WIDE_HZ.contains(&freq_hz)
            && let Some(width) = args.last_mut()
        {
            *width = "9".into();
        }
        let program = Program { path: self.program()?, args, files: self.files, time_limit: None };
        Ok(ProcessDecoder::new(&self.info, freq_hz, epoch, program, Feed::Stream(self.format), self.read))
    }
}

/// A complete message on the tuned frequency, received just now.
fn message(text: String, from: Option<String>, to: Option<String>, position: Option<Position>) -> Reply {
    Reply {
        seconds: None,
        offset_hz: 0.0,
        snr_db: None,
        drift: None,
        payload: Payload::Message { text, from, to, position },
    }
}
