//! Listen like a browser does and save what arrives.
//!
//! Opens one receiver, optionally goes back in time first, writes the sound to
//! a WAV file and prints decoded text. Lost frames become silence, so times in
//! the file stay right.

use anyhow::{Context, bail, ensure};
use cq_proto::{
    ClientMsg, Epoch, Mode, PROTOCOL_VERSION, Payload, RxSpec, ServerMsg,
    frame::{Header, Kind},
};
use futures_util::{SinkExt, StreamExt};
use std::{path::PathBuf, time::Duration};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

const HELP: &str = "\
Usage: client --freq HZ --mode MODE --out FILE.wav [options]

  --url URL          default ws://127.0.0.1:8095/ws
  --band ID          go to this band first
  --seconds N        how much sound to save (default 10)
  --ago N            go back N seconds first
  --again N          once running, replay the last N seconds
  --passband LOW:HIGH  filter edges in Hz from the frequency
  --decoder ID       also print this decoder's text; whole messages come with
                     the time they were sent, in ms since 1970";

struct Options {
    url: String,
    band: Option<String>,
    spec: RxSpec,
    out: PathBuf,
    seconds: f64,
    ago: Option<f32>,
    again: Option<f32>,
    decoder: Option<String>,
}

fn options() -> anyhow::Result<Options> {
    let mut args = std::env::args().skip(1);
    let (mut freq, mut mode, mut out, mut passband, mut band) = (None, None, None, None, None);
    let mut url = "ws://127.0.0.1:8095/ws".to_owned();
    let (mut seconds, mut ago, mut again, mut decoder) = (10.0, None, None, None);
    while let Some(name) = args.next() {
        let value = args.next().with_context(|| format!("{name} needs a value\n\n{HELP}"))?;
        match name.as_str() {
            "--url" => url = value,
            "--band" => band = Some(value),
            "--freq" => freq = Some(value.parse()?),
            "--mode" => mode = Some(serde_json::from_value::<Mode>(value.into()).context("unknown mode")?),
            "--out" => out = Some(value.into()),
            "--seconds" => seconds = value.parse()?,
            "--ago" => ago = Some(value.parse()?),
            "--again" => again = Some(value.parse()?),
            "--decoder" => decoder = Some(value),
            "--passband" => {
                let (low, high) = value.split_once(':').context("--passband is LOW:HIGH")?;
                passband = Some((low.parse()?, high.parse()?));
            }
            _ => bail!("unknown option {name}\n\n{HELP}"),
        }
    }
    let (Some(freq), Some(mode), Some(out)) = (freq, mode, out) else { bail!("{HELP}") };
    let mut spec = RxSpec::new(freq, mode);
    if let Some((low, high)) = passband {
        (spec.low_hz, spec.high_hz) = (low, high);
    }
    Ok(Options { url, band, spec, out, seconds, ago, again, decoder })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let options = options()?;
    let mut request = options.url.as_str().into_client_request()?;
    let host = request.uri().authority().context("the URL has no host")?.to_string();
    request.headers_mut().insert("origin", format!("http://{host}").parse()?);
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.context("cannot connect")?;

    let mut wishes: Vec<ClientMsg> =
        options.ago.map(|seconds_ago| ClientMsg::Seek { seconds_ago }).into_iter().collect();
    wishes.push(ClientMsg::Open { id: 1, spec: options.spec, decoder: options.decoder });
    let say = |message: &ClientMsg| serde_json::to_string(message).map(Message::text);
    socket.send(say(&ClientMsg::Hello { protocol: PROTOCOL_VERSION })?).await?;

    let rate = options.spec.mode.audio_rate();
    let wanted = (options.seconds * f64::from(rate)) as usize;
    let mut again = options.again;
    let mut asked = false;
    let mut epoch: Option<Epoch> = None;
    let mut stream = None;
    let mut next: Option<f64> = None;
    let mut sound: Vec<i16> = Vec::with_capacity(wanted);
    let (mut frames, mut filled) = (0, 0);
    while sound.len() < wanted {
        let message = tokio::time::timeout(Duration::from_secs(15), socket.next()).await.context("nothing arrives")?;
        match message.context("the server hung up")?? {
            Message::Text(text) => match serde_json::from_str(&text)? {
                ServerMsg::Welcome { epoch: e, band, .. } | ServerMsg::BandChanged { epoch: e, band, .. } => {
                    epoch = Some(e);
                    // Everything else can wait until we are there.
                    match options.band.as_ref().filter(|b| **b != band && !wishes.is_empty() && !asked) {
                        Some(band) => {
                            asked = true;
                            socket.send(say(&ClientMsg::AskBand { band: band.clone() })?).await?;
                        }
                        None => {
                            for wish in wishes.drain(..) {
                                socket.send(say(&wish)?).await?;
                            }
                        }
                    }
                }
                ServerMsg::Opened { audio, audio_rate, .. } => {
                    ensure!(audio_rate == rate, "unexpected audio rate {audio_rate}");
                    stream = Some(audio);
                }
                ServerMsg::Closed { why, .. } => bail!("refused: {why}"),
                ServerMsg::Error { message, .. } => eprintln!("server: {message}"),
                ServerMsg::Decoded { id: Some(_), item } => match item.payload {
                    Payload::Stream { text } => print!("{text}"),
                    Payload::Message { text, .. } => {
                        let ms = epoch.filter(|e| e.id == item.at.epoch).map_or(0, |e| e.time_ms(item.at.sample));
                        println!("{ms} {text}");
                    }
                    Payload::Words { draft: true, .. } => {}
                    Payload::Words { words, .. } => {
                        println!("{}", words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
                    }
                    other => println!("{other:?}"),
                },
                _ => {}
            },
            Message::Binary(bytes) => {
                let Some(header) = Header::read(&bytes) else { bail!("a frame without a header") };
                if header.kind != Kind::Audio || Some(header.stream) != stream {
                    continue;
                }
                let Some(epoch) = epoch.filter(|e| e.id == header.at.epoch) else { continue };
                let (_, samples) = cq_dsp::adpcm::decode(&bytes).context("a damaged sound frame")?;
                let start = header.at.sample as f64;
                if frames == 0 {
                    println!("first sample at {} ms since 1970", epoch.time_ms(header.at.sample));
                }
                // Replays run faster than the clock, so only fill gaps without one.
                let missing = next.map_or(0.0, |n| (start - n) * f64::from(rate) / f64::from(epoch.rate));
                if options.again.is_none() && missing > 100.0 {
                    let missing = (missing as usize).min(wanted - sound.len());
                    sound.resize(sound.len() + missing, 0);
                    filled += missing;
                }
                next = Some(start + samples.len() as f64 * f64::from(epoch.rate) / f64::from(rate));
                sound.extend(samples);
                frames += 1;
                if frames == 50
                    && let Some(seconds) = again.take()
                {
                    socket.send(say(&ClientMsg::Again { id: 1, seconds })?).await?;
                }
            }
            Message::Close(why) => bail!("the server hung up: {why:?}"),
            _ => {}
        }
    }
    sound.truncate(wanted);
    write_wav(&options.out, rate, &sound)?;
    println!("wrote {} samples from {frames} frames, {filled} of them silence for lost frames", sound.len());
    let _ = socket.close(None).await;
    Ok(())
}

fn write_wav(path: &std::path::Path, rate: u32, samples: &[i16]) -> std::io::Result<()> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // one channel
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, out)
}
