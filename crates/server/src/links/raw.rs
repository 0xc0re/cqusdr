//! The raw signal for programs that know `rtl_tcp`, as if a stick were on the network.
//! It is the station's signal, moved to where the program wants it; the radio itself
//! never hears of the program.

use super::feed::{self, Client, Wish};
use crate::{hub::Hub, limits::Pace};
use axum::body::Bytes;
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, tcp::OwnedReadHalf},
    sync::mpsc,
    time::{sleep, timeout},
};

/// What programs for these sticks offer to choose from. Any other rate is ignored, as
/// a stick does with one it can't do.
const RATES: [u32; 20] = [
    240_000, 250_000, 256_000, 288_000, 300_000, 960_000, 1_000_000, 1_024_000, 1_200_000, 1_440_000, 1_536_000,
    1_800_000, 1_920_000, 2_000_000, 2_048_000, 2_160_000, 2_400_000, 2_560_000, 2_880_000, 3_200_000,
];
/// What a stick starts with.
const FIRST_RATE: u32 = 2_048_000;
/// Pieces of 20 ms that may wait for a slow line. Later ones are lost.
const WAITING: usize = 25;
const SEND_TIME: Duration = Duration::from_secs(20);
/// Turning a knob quickly sends this many.
const COMMANDS_PER_SECOND: u32 = 200;
/// "RTL0", the most common tuner (R820T) and its 29 steps of gain.
const GREETING: [u8; 12] = *b"RTL0\0\0\0\x05\0\0\0\x1d";

pub async fn serve(stream: TcpStream, hub: Arc<Hub>) {
    let links = &hub.links;
    // It begins where the receiver is that the owner chose. Then its frequency says which radio it hears.
    let chosen = links.state().chosen.and_then(|c| links.ear_of(&c));
    let Some(ear) = chosen.or_else(|| links.ears.best(None, None)) else { return };
    let center = ear.radio.epoch().center_hz.clamp(0.0, f64::from(u32::MAX)) as u32;
    let wish = Arc::new(Wish { freq_hz: center.into(), rate: FIRST_RATE.into() });
    let (out, sound) = mpsc::channel(WAITING);
    if let Err(e) = feed::start(links.ears.clone(), Client::Raw { wish: wish.clone(), out }) {
        return tracing::error!("cannot start the raw signal: {e}");
    }
    let (orders, sink) = stream.into_split();
    // Whichever ends first ends the other.
    tokio::select! {
        () = send(sink, sound) => {}
        () = obey(orders, &wish) => {}
    }
}

async fn send(mut sink: impl AsyncWriteExt + Unpin, mut signal: mpsc::Receiver<Bytes>) {
    let mut next = Some(Bytes::from_static(&GREETING));
    while let Some(piece) = next {
        if !matches!(timeout(SEND_TIME, sink.write_all(&piece)).await, Ok(Ok(()))) {
            return;
        }
        next = signal.recv().await;
    }
}

/// Five bytes each: what, and a number. Only frequency and rate mean anything here;
/// gain, correction and the rest belong to the station's own radio.
async fn obey(mut orders: OwnedReadHalf, wish: &Wish) {
    let mut pace = Pace::new(COMMANDS_PER_SECOND, Instant::now());
    let mut order = [0; 5];
    while orders.read_exact(&mut order).await.is_ok() {
        let [what, a, b, c, d] = order;
        let number = u32::from_be_bytes([a, b, c, d]);
        match what {
            0x01 => wish.freq_hz.store(number, Relaxed),
            0x02 if RATES.contains(&number) => wish.rate.store(number, Relaxed),
            _ => {}
        }
        sleep(pace.wait(Instant::now())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_dsp::ShiftedIq;

    #[test]
    fn every_rate_can_be_made() {
        assert!(RATES.contains(&FIRST_RATE));
        for rate in RATES {
            assert!(ShiftedIq::new(7e6, 7e6, rate).is_ok(), "{rate}");
        }
    }
}
