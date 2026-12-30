use super::{COLUMNS, DOTS};
use crate::testkit::*;
use cq_proto::{Iq, Payload};
use std::f64::consts::PI;

const IDS: [&str; 4] = ["hellfeld", "hellfm105", "hellfm245", "hell80"];

/// An L, a gap and an I, in columns from the bottom to the top.
const LETTERS: [&str; 7] = [
    "..##########..",
    "..##..........",
    "..##..........",
    "..............",
    "..##########..",
    "..............",
    "..............",
];

fn send(id: &str, times: usize) -> Vec<Iq> {
    let (columns_per_s, shift) = match id {
        "hellfeld" => (17.5, 0.0),
        "hellfm105" => (17.5, 55.0),
        "hellfm245" => (17.5, 122.5),
        _ => (35.0, 300.0),
    };
    let per_dot = f64::from(RATE) / (columns_per_s * DOTS as f64);
    let ink: Vec<bool> = LETTERS.repeat(times).concat().chars().map(|c| c == '#').collect();
    let mut phase = 0.0;
    (0..(ink.len() as f64 * per_dot) as usize)
        .map(|n| {
            let ink = ink[(n as f64 / per_dot) as usize];
            phase += if ink { -shift } else { shift } / 2.0 / f64::from(RATE);
            let level = if shift > 0.0 || ink { 1.0 } else { 0.0 };
            Iq::from_polar(level, (2.0 * PI * phase.fract()) as f32)
        })
        .collect()
}

fn columns(id: &str, signal: &[Iq]) -> Vec<(u32, u16, Vec<u8>)> {
    let mut decoder = crate::create(id, 14_070_000.0).expect("known mode");
    let found = run(&mut *decoder, signal).into_iter().map(|d| match d.payload {
        Payload::Picture { id, width, line, rgb } => {
            assert_eq!((usize::from(width), rgb.len()), (2 * DOTS, 6 * DOTS));
            (id, line, rgb)
        }
        other => panic!("{other:?}"),
    });
    found.collect()
}

/// Share of dots that are as they were sent, where the beginning of a column and of the text fit best.
fn alike(got: &[(u32, u16, Vec<u8>)], late: usize) -> f32 {
    // Back to one dot after the other, as they came.
    let dots: Vec<bool> =
        got.iter().flat_map(|(_, _, rgb)| (0..DOTS).rev().map(|dot| rgb[dot * 3] < 128).collect::<Vec<_>>()).collect();
    let sent: Vec<bool> = LETTERS.concat().chars().map(|c| c == '#').collect();
    let dots = &dots[late..];
    let fits = |begin: usize| {
        dots.iter().enumerate().filter(|(n, d)| **d == sent[(n + begin) % sent.len()]).count() as f32
            / dots.len() as f32
    };
    (0..sent.len()).map(fits).fold(0.0, f32::max)
}

fn on_air(id: &str, hz: f32, snr: f32) -> Vec<(u32, u16, Vec<u8>)> {
    let mut signal = send(id, 50);
    shift(&mut signal, hz);
    add_noise(&mut signal, snr, &mut Rng(3));
    columns(id, &signal)
}

#[test]
fn draws_letters_anywhere_in_tuning_range() {
    for (id, reach) in IDS.into_iter().zip([20.0, 20.0, 35.0, 50.0]) {
        for hz in [-reach, 0.0, reach] {
            let got = on_air(id, hz, 12.0);
            let good = alike(&got, 60 * DOTS);
            assert!(got.len() > 200 && good > 0.93, "{id} {hz} Hz off: {good} of {}", got.len());
        }
    }
}

#[test]
fn noise_draws_almost_nothing() {
    for id in IDS {
        let got = columns(id, &noise(120.0, &mut Rng(5)));
        let dark = got.iter().flat_map(|(.., rgb)| rgb).filter(|v| **v < 128).count();
        assert!(got.len() < 1000 && dark < 6 * DOTS * 20, "{id}: {} columns, {dark}", got.len());
    }
}

#[test]
fn stops_when_the_signal_ends_and_begins_a_new_picture_in_time() {
    let mut signal = send("hell80", 560);
    signal.extend(vec![Iq::default(); 20 * RATE as usize]);
    add_noise(&mut signal, 20.0, &mut Rng(3));
    let got = columns("hell80", &signal);
    let sent = 560 * LETTERS.len();
    assert!((sent - 60..sent + 150).contains(&got.len()), "{} of {sent}", got.len());
    assert!(got.iter().all(|(_, line, _)| *line < COLUMNS));
    assert_eq!(got.last().map(|g| g.0), Some(got[0].0 + 1));
    assert!(got.is_sorted_by_key(|(id, line, _)| (*id, *line)));
}

/// Letters as fldigi sends them, each kind the same text: the pictures are alike.
#[test]
fn draws_what_fldigi_sends() {
    let Some(folder) = samples("more") else { return };
    for id in IDS {
        let got = columns(id, &wav(&folder.join(format!("fldigi-{id}.wav")), 1500.0));
        let ink =
            got.iter().flat_map(|(.., rgb)| rgb).filter(|v| **v < 100).count() as f32 / (got.len() * 6 * DOTS) as f32;
        let sharp = got.iter().flat_map(|(.., rgb)| rgb).filter(|v| **v < 60 || **v > 195).count() as f32;
        println!("{id}: {} columns, {ink:.3} ink", got.len());
        if let Some(folder) = std::env::var_os("CQ_DRAW") {
            let mut file = format!("P5 {} {} 255\n", got.len(), 2 * DOTS).into_bytes();
            file.extend((0..2 * DOTS).flat_map(|y| got.iter().map(move |g| g.2[y * 3])));
            std::fs::write(std::path::Path::new(&folder).join(format!("{id}.pgm")), file).expect("written");
        }
        assert!((0.12..0.35).contains(&ink) && sharp > 0.7 * (got.len() * 6 * DOTS) as f32, "{id}");
        assert!((1000..1300).contains(&got.len()), "{id}: {}", got.len());
    }
}
