//! Many listeners at once, each with its own receivers and waterfall. Fails if
//! anyone's sound has a gap or arrives late.

use anyhow::{Context, bail, ensure};
use cq_proto::{
    Clarity, ClientMsg, Epoch, Mode, PROTOCOL_VERSION, RxSpec, ServerMsg, TraceSpot,
    frame::{Header, Kind},
};
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::{collections::HashMap, time::Duration};
use tokio::net::{TcpSocket, lookup_host};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

const HELP: &str =
    "Usage: load [--url ws://127.0.0.1:8095/ws] [--clients 20] [--receivers 4] [--seconds 60] [--traces 0]";
/// A browser keeps a few tenths of a second in reserve.
const LATE: f64 = 0.5;

#[derive(Default)]
struct Heard {
    frames: u64,
    gaps: u64,
    rows: u64,
    /// Longest time a frame came after it was due, by the stream's own pace.
    latest: f64,
    skipped_streams: usize,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (mut url, mut clients, mut receivers, mut seconds) = ("ws://127.0.0.1:8095/ws".to_owned(), 20, 4, 60);
    let mut traces = 0;
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let value = args.next().context(HELP)?;
        match name.as_str() {
            "--url" => url = value,
            "--clients" => clients = value.parse()?,
            "--receivers" => receivers = value.parse()?,
            "--seconds" => seconds = value.parse()?,
            "--traces" => traces = value.parse()?,
            _ => bail!(HELP),
        }
    }
    let tasks: Vec<_> =
        (0..clients).map(|n| tokio::spawn(listen(url.clone(), n, clients, receivers, seconds, traces))).collect();
    let mut all = Heard::default();
    for task in tasks {
        let one = task.await??;
        all.frames += one.frames;
        all.gaps += one.gaps;
        all.rows += one.rows;
        all.latest = all.latest.max(one.latest);
        all.skipped_streams += one.skipped_streams;
    }
    let expected = u64::from(clients * receivers) * seconds * 25;
    println!(
        "{clients} listeners with {receivers} receivers for {seconds} s: {} of about {expected} sound frames, {} gaps, \
         {} silent receivers, latest frame {:.0} ms late, {} pictures",
        all.frames,
        all.gaps,
        all.skipped_streams,
        all.latest * 1000.0,
        all.rows
    );
    ensure!(all.gaps == 0 && all.skipped_streams == 0 && all.latest < LATE, "someone's sound was not whole");
    ensure!(all.frames * 100 >= expected * 98, "sound is missing");
    Ok(())
}

async fn listen(
    url: String,
    number: u32,
    clients: u32,
    receivers: u32,
    seconds: u64,
    traces: u32,
) -> anyhow::Result<Heard> {
    let mut request = url.as_str().into_client_request()?;
    let host = request.uri().authority().context("the URL has no host")?.to_string();
    request.headers_mut().insert("origin", format!("http://{host}").parse()?);
    let server = lookup_host(&host).await?.find(SocketAddr::is_ipv4).context("the server has no IPv4 address")?;
    let line = TcpSocket::new_v4()?;
    if server.ip().is_loopback() {
        // Everyone gets an address of their own, as in real life, so the usual limits apply.
        line.bind(([127, 0, 1, (number % 250) as u8 + 1], 0).into())?;
    }
    let line = line.connect(server).await.context("cannot connect")?;
    let (mut socket, _) = tokio_tungstenite::client_async(request, line).await.context("cannot connect")?;
    let say = |m: &ClientMsg| serde_json::to_string(m).map(Message::text);
    socket.send(say(&ClientMsg::Hello { protocol: PROTOCOL_VERSION })?).await?;
    let epoch = loop {
        let message = timeout(Duration::from_secs(10), socket.next()).await?.context("hung up")??;
        if let Message::Text(text) = message
            && let ServerMsg::Welcome { epoch, .. } = serde_json::from_str(&text)?
        {
            break epoch;
        }
    };
    let (low_hz, high_hz) = epoch.usable_hz();
    socket.send(say(&ClientMsg::View { low_hz, high_hz, columns: 1400 })?).await?;
    if traces > 0 {
        let place = |n: u32| low_hz + (high_hz - low_hz) * (f64::from(n) + 0.5) / f64::from(traces);
        let spots = (0..traces).map(|n| TraceSpot { freq_hz: place(n), width_hz: 3000.0 }).collect();
        socket.send(say(&ClientMsg::Traces { serial: 1, spots })?).await?;
    }
    // Every receiver is different, so nothing can be shared.
    for id in 0..receivers {
        let place = f64::from(number * receivers + id) / f64::from(clients * receivers);
        let mode = [Mode::Lsb, Mode::Usb, Mode::Am, Mode::Lsb][id as usize % 4];
        let clarity = Clarity { noise: 60, tone: 36, level: 54, whistle: true };
        let freq_hz = low_hz + 10_000.0 + place * (high_hz - low_hz - 20_000.0);
        let spec = RxSpec { clarity, ..RxSpec::new(freq_hz.round(), mode) };
        socket.send(say(&ClientMsg::Open { id, spec, decoder: None })?).await?;
    }

    let mut heard = Heard::default();
    let mut streams: HashMap<u32, Stream> = HashMap::new();
    let end = Instant::now() + Duration::from_secs(seconds);
    while let Ok(message) = timeout_at(end, socket.next()).await {
        match message.context("the server hung up")?? {
            Message::Text(text) => {
                if let ServerMsg::Closed { why, .. } = serde_json::from_str(&text)? {
                    bail!("refused: {why}");
                }
            }
            Message::Binary(bytes) => match Header::read(&bytes) {
                Some(h) if h.kind != Kind::Audio => heard.rows += 1,
                Some(h) => {
                    heard.frames += 1;
                    streams.entry(h.stream).or_default().add(&h, &epoch, &mut heard);
                }
                None => bail!("a frame without a header"),
            },
            Message::Close(why) => bail!("the server hung up: {why:?}"),
            _ => {}
        }
    }
    heard.skipped_streams = (receivers as usize).saturating_sub(streams.len());
    Ok(heard)
}

/// Compares when frames arrive with the time they carry.
#[derive(Default)]
struct Stream {
    next: Option<u64>,
    first: Option<(Instant, u64)>,
}

impl Stream {
    fn add(&mut self, h: &Header, epoch: &Epoch, heard: &mut Heard) {
        let now = Instant::now();
        // All of these modes send 12,000 samples per second.
        let length = u64::from(h.count) * u64::from(epoch.rate) / 12_000;
        if self.next.is_some_and(|next| next.abs_diff(h.at.sample) > length / 100) {
            heard.gaps += 1;
        }
        self.next = Some(h.at.sample + length);
        let (start, sample) = *self.first.get_or_insert((now, h.at.sample));
        let due = h.at.sample.saturating_sub(sample) as f64 / f64::from(epoch.rate);
        heard.latest = heard.latest.max((now - start).as_secs_f64() - due);
    }
}
