//! A made-up OpenWebRX+ site on this computer, to try things by hand. It listens on
//! 127.0.0.1 only and sends a tone to whoever comes. Tell it what to do, a line at a time.

use anyhow::{Context, bail};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, BufReader};

#[allow(dead_code)]
#[path = "../src/elsewhere/owrx/made_up.rs"]
mod made_up;
use made_up::{Do, Door, Plan, Site};

const HELP: &str = "\
Usage: made_up_receiver [--port 8899] [--center 7200000] [--rate 1000000] [--compression adpcm|none]
                        [--tone 700] [--late SECONDS] [--speed 1.0] [--full]
Then, on lines of their own: band CENTER RATE, full, silent, dead, skip SECONDS, close, break, said, quit";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (mut port, mut plan, mut tone, mut late) = (8899, Plan::default(), 700.0, 0.0);
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        if name == "--full" {
            plan.door = Door::Full("Too many users".into());
            continue;
        }
        let value = args.next().context(HELP)?;
        match (name.as_str(), value.as_str()) {
            ("--port", _) => port = value.parse()?,
            ("--center", _) => plan.center_hz = value.parse()?,
            ("--rate", _) => plan.rate_hz = value.parse()?,
            ("--compression", "adpcm") => plan.compression = "adpcm",
            ("--compression", "none") => plan.compression = "none",
            ("--tone", _) => tone = value.parse()?,
            ("--late", _) => late = value.parse()?,
            ("--speed", _) => plan.speed = value.parse()?,
            _ => bail!(HELP),
        }
    }
    // Comes and goes twice a second, so that a delay can be heard.
    plan.voice = Arc::new(move |n, _| {
        let time: f64 = n as f64 / 12_000.0 - late;
        let on = if time.rem_euclid(0.5) < 0.25 { 0.3 } else { 0.0 };
        (on * (std::f64::consts::TAU * tone * time).sin()) as f32
    });
    let site = Site::open(port, plan).await?;
    println!("ws://127.0.0.1:{}/ws/", site.port);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let words: Vec<_> = line.split_whitespace().collect();
        let order = match words[..] {
            ["band", center, rate] => match (center.parse(), rate.parse()) {
                (Ok(center_hz), Ok(rate_hz)) => Do::Band { center_hz, rate_hz },
                _ => continue,
            },
            ["full"] => Do::Backoff("Too many users".into()),
            ["silent"] => Do::NoSound,
            ["dead"] => Do::Nothing,
            ["skip", time] => match time.parse().ok().and_then(|t| Duration::try_from_secs_f64(t).ok()) {
                Some(time) => Do::Skip(time),
                None => continue,
            },
            ["close"] => Do::Close,
            ["break"] => Do::Break,
            ["said"] => {
                println!("{} visits, {} here now", site.visits(), site.here());
                site.said().iter().for_each(|text| println!("{text}"));
                println!("{} tried to move the radio", site.moves().len());
                continue;
            }
            ["quit"] => return Ok(()),
            _ => {
                println!("{HELP}");
                continue;
            }
        };
        site.order(order);
    }
    // Without a keyboard it goes on until it is stopped.
    std::future::pending().await
}
