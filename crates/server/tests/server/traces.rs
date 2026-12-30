use super::*;
use cq_proto::{MOST_TRACES, TraceSpot, frame::TRACE_COLUMNS, message::ClientMsg::Traces};

/// With the real signal processing, on the stand-in's two tones.
async fn station() -> Server {
    let radio = SimRadio::tones(ONE, RATE, &[1000.0, 5000.0], Duration::from_secs(60));
    let (setups, stand) = (radio.setups.clone(), stand_in::parts(radio));
    let dsp = cq_server::connect::parts(stand.opener.clone()).dsp;
    Server::start_on(SETTINGS, "", Parts { dsp, ..stand }, setups).await
}

fn spot(freq_hz: f64) -> TraceSpot {
    TraceSpot { freq_hz, width_hz: 240.0 }
}

/// Serial, position and levels of each frame of traces.
fn traces(all: Vec<Got>) -> Vec<(u32, u64, Vec<u8>)> {
    let one = |got| match got {
        Got::Frame(h, body) if h.kind == Kind::Trace => {
            assert_eq!((h.codec, usize::from(h.count)), (0, body.len()));
            Some((h.stream, h.at.sample, body))
        }
        _ => None,
    };
    all.into_iter().filter_map(one).collect()
}

fn shows_the_tone(body: &[u8]) -> bool {
    let most = body[..TRACE_COLUMNS].iter().max().expect("columns");
    // -20 dB in the middle, between two columns.
    (200..=204).contains(most) && body[11].max(body[12]) == *most && body[..6].iter().all(|b| b + 60 < *most)
}

#[tokio::test]
async fn traces_come_eight_a_second_until_they_are_ended() {
    let server = station().await;
    let (mut me, mut other) = (server.visitor(1).await, server.visitor(2).await);
    me.send(Traces { serial: 41, spots: vec![spot(ONE + 1000.0), spot(ONE + 9e6)] }).await;
    other.send(Traces { serial: 9, spots: vec![spot(ONE + 5000.0)] }).await;
    let got = traces(me.collect(2.0).await);
    assert!((11..=17).contains(&got.len()), "{} in 2 s", got.len());
    assert!(got.windows(2).all(|w| w[1].1 > w[0].1));
    for (serial, _, body) in &got {
        assert_eq!((*serial, body.len()), (41, 2 * TRACE_COLUMNS));
        assert!(shows_the_tone(body), "{body:?}");
        assert!(body[TRACE_COLUMNS..].iter().all(|b| *b == 0), "beyond the band");
    }
    // The next takes its place, and what makes no sense changes nothing.
    me.send(Traces { serial: 42, spots: vec![spot(ONE + 1000.0)] }).await;
    me.send(Traces { serial: 43, spots: vec![spot(ONE); MOST_TRACES + 1] }).await;
    assert_eq!(me.error().await, "33 traces were asked for; at most 32 are drawn at once.");
    me.send(Traces { serial: 44, spots: vec![TraceSpot { freq_hz: ONE, width_hz: 10.0 }] }).await;
    assert_eq!(me.error().await, "Trace 1 is 10 Hz wide; it must be from 50 to 4000 Hz.");
    me.collect(0.3).await;
    let got = traces(me.collect(1.0).await);
    assert!(got.len() >= 5 && got.iter().all(|t| t.0 == 42), "{} frames", got.len());
    me.send(Traces { serial: 45, spots: vec![] }).await;
    me.collect(0.3).await;
    assert!(traces(me.collect(0.7).await).is_empty());
    let theirs = traces(other.collect(0.5).await);
    assert!(!theirs.is_empty() && theirs.iter().all(|t| t.0 == 9));
}

#[tokio::test]
async fn traces_follow_the_playhead() {
    let server = station().await;
    let mut me = server.visitor(1).await;
    sleep(Duration::from_secs(4)).await;
    me.send(Traces { serial: 1, spots: vec![spot(ONE + 1000.0)] }).await;
    me.send(ClientMsg::Seek { seconds_ago: 3.0 }).await;
    let ServerMsg::Playhead { at, live: false, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await else {
        panic!("should be in the past")
    };
    let got = traces(me.collect(1.0).await);
    let near = |sample: u64| sample + u64::from(RATE) / 4 > at.sample && sample < at.sample + 2 * u64::from(RATE);
    assert!(got.len() >= 5 && got.iter().all(|t| near(t.1) && shows_the_tone(&t.2)), "{} frames", got.len());

    me.send(ClientMsg::Pause { on: true }).await;
    let ServerMsg::Playhead { at, paused: true, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await
    else {
        panic!("should pause")
    };
    me.collect(0.3).await;
    assert!(traces(me.collect(0.5).await).is_empty(), "time stands still");
    // Others are drawn once, up to this moment.
    me.send(Traces { serial: 2, spots: vec![spot(ONE + 5000.0)] }).await;
    let got = traces(me.collect(2.0).await);
    assert!(got.len() >= 7 && got.iter().all(|t| t.0 == 2 && t.1 <= at.sample && shows_the_tone(&t.2)));
    assert!(at.sample - got[got.len() - 1].1 < u64::from(RATE) / 3);
    assert!(traces(me.collect(0.5).await).is_empty());
    // They go on by themselves.
    me.send(ClientMsg::Pause { on: false }).await;
    let got = traces(me.collect(1.0).await);
    assert!(got.len() >= 4 && got.iter().all(|t| t.0 == 2), "{} frames", got.len());
}

#[tokio::test]
async fn another_band_ends_traces() {
    let server = station().await;
    let mut me = server.visitor(1).await;
    me.send(Traces { serial: 1, spots: vec![spot(ONE + 1000.0)] }).await;
    assert!(!traces(me.collect(0.7).await).is_empty());
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    me.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    me.collect(0.2).await;
    assert!(traces(me.collect(0.7).await).is_empty());
    me.send(Traces { serial: 2, spots: vec![spot(TWO + 1000.0)] }).await;
    let got = traces(me.collect(1.0).await);
    assert!(got.len() >= 4 && got.iter().all(|t| t.0 == 2 && shows_the_tone(&t.2)), "{} frames", got.len());
}
