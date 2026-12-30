//! Traces for Conversations, checked through the bytes a browser would get.

mod common;

use common::*;
use cq_dsp::{Block, CloseUp, Traces};
use cq_proto::{
    Iq, Mode, RxSpec,
    frame::{DB_FLOOR, DB_SCALE, HEADER, Header, Kind, TRACE_COLUMNS},
    message::TraceSpot,
};
use std::{f64::consts::TAU, sync::Arc, time::Instant};

const RATE: u32 = 500_000;

fn spot(freq_hz: f64, width_hz: f32) -> TraceSpot {
    TraceSpot { freq_hz, width_hz }
}

fn db(byte: u8) -> f32 {
    f32::from(byte) / DB_SCALE + DB_FLOOR
}

fn rows(rate: u32, blocks: &[Arc<Block>], spots: &[TraceSpot]) -> Vec<(Header, Vec<u8>)> {
    let mut traces = Traces::new(&epoch(rate)).expect("a good rate");
    traces.want(5, 77, spots);
    let mut rows = Vec::new();
    for block in blocks {
        traces.process(block, |who, frame| {
            let header = Header::read(&frame).expect("a header");
            assert_eq!((who, header.kind, header.codec, header.stream), (5, Kind::Trace, 0, 77));
            assert_eq!(usize::from(header.count), spots.len() * TRACE_COLUMNS);
            assert_eq!(frame.len(), HEADER + usize::from(header.count));
            rows.push((header, frame[HEADER..].to_vec()));
        });
    }
    rows
}

fn hiss(rate: u32, seconds: f64, size: f64) -> Vec<Iq> {
    let mut noise = Noise(99);
    (0..(seconds * f64::from(rate)) as usize).map(|_| noise.iq(size)).collect()
}

#[test]
fn a_tone_lands_in_its_column_at_its_level_with_every_radio() {
    for rate in [48_000, 250_000, 2_400_000, 10_000_000] {
        // One in the middle slab, and one on the border of two where the radio is wide enough.
        for offset in [1_234.0, if rate > 200_000 { 48_010.0 } else { -20_000.0 }] {
            let seen = blocks(rate, &tone(rate, 0.6, CENTER + offset, 0.01));
            for width in [50.0_f32, 100.0, 500.0, 4000.0] {
                for column in [0, 7, 12, 23] {
                    let one = f64::from(width) / TRACE_COLUMNS as f64;
                    let middle = CENTER + offset - (column as f64 + 0.5 - TRACE_COLUMNS as f64 / 2.0) * one;
                    let rows = rows(rate, &seen, &[spot(middle, width)]);
                    let row = &rows.last().expect("rows").1;
                    let most = row.iter().max().expect("columns");
                    assert!((-42.5..-39.3).contains(&db(*most)), "{rate} {width}: {} dB", db(*most));
                    // Below 12.5 Hz a line is wider than its column.
                    let near = (12.5 / one).ceil() as usize;
                    let place = (0..TRACE_COLUMNS).filter(|c| row[*c] == *most);
                    assert!(place.clone().all(|c| c.abs_diff(column) <= near.min(2)), "{rate} {width}: {column}");
                    assert!(row[column] + 4 >= *most, "{rate} {offset} {width}: {column} in {row:?}");
                }
            }
        }
    }
}

#[test]
fn eight_a_second_with_true_positions() {
    // The line appears after a second.
    let mut iq = vec![Iq::default(); RATE as usize];
    iq.extend(&tone(RATE, 3.0, CENTER + 5000.0, 0.1)[RATE as usize..]);
    let rows = rows(RATE, &blocks(RATE, &iq), &[spot(CENTER + 5000.0, 200.0)]);
    assert!((21..=23).contains(&rows.len()), "{} rows in 3 s", rows.len());
    assert!(rows.windows(2).all(|r| r[1].0.at.sample > r[0].0.at.sample));
    let first = rows.iter().find(|r| r.1.iter().any(|b| db(*b) > -26.0)).expect("the line shows up");
    let late = first.0.at.sample as f64 / f64::from(RATE) - 1.0;
    assert!((-0.08..0.13).contains(&late), "appears at {late} s");
}

#[test]
fn nothing_where_the_radio_does_not_hear() {
    let seen = blocks(RATE, &hiss(RATE, 0.5, 0.01));
    let edge = CENTER + f64::from(RATE) / 2.0;
    let far = [spot(edge, 2400.0), spot(1.0, 100.0), spot(1e11, 4000.0), spot(CENTER, 100.0), spot(f64::NAN, 100.0)];
    let rows = rows(RATE, &seen, &far);
    let row: Vec<&[u8]> = rows[0].1.chunks(TRACE_COLUMNS).collect();
    assert!(row[0][..11].iter().all(|b| *b > 0) && row[0][12..].iter().all(|b| *b == 0), "{:?}", row[0]);
    assert!(row[1].iter().chain(row[2]).chain(row[4]).all(|b| *b == 0));
    assert!(row[3].iter().all(|b| *b > 0));
}

/// The two tones of radioteletype, 45.45 a second, as they come.
fn teletype(seconds: f64, freq_hz: f64, size: f64) -> Vec<Iq> {
    let mut phase = 0.0;
    (0..(seconds * f64::from(RATE)) as u64)
        .map(|n| {
            let bit = (n as f64 / f64::from(RATE) * 45.45) as u64;
            let high = (bit.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) & 1 == 1;
            phase += (freq_hz - CENTER + if high { 85.0 } else { -85.0 }) / f64::from(RATE);
            Iq::from_polar(size as f32, (phase.fract() * TAU) as f32)
        })
        .collect()
}

/// The mean of each column over all rows.
fn means(rows: &[(Header, Vec<u8>)]) -> Vec<f32> {
    let mean = |c: usize| rows.iter().map(|r| db(r.1[c])).sum::<f32>() / rows.len() as f32;
    (0..rows[0].1.len()).map(mean).collect()
}

#[test]
fn narrow_digital_signals_stand_out() {
    // Noise reads about -88 dB in a bin of 6.25 Hz here.
    let mut iq = hiss(RATE, 4.0, 0.01);
    let (psk, rtty) = (CENTER + 20_000.0, CENTER + 60_000.0);
    // PSK31: 31.25 a second, a dip of the envelope at each change of phase, 10 dB in 2.5 kHz.
    let size = 0.01 * (2500.0 / f64::from(RATE)).sqrt() * 10f64.powf(0.5);
    let sent = signal(RATE, 4.0, |t| {
        let (bit, part) = ((t * 31.25) as u64, (t * 31.25).fract());
        let flip = |b: u64| (b.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) & 1 == 1;
        let turns = (0..bit).filter(|b| flip(*b)).count() as f64 * 0.5;
        let dip = if flip(bit) { (part * TAU / 2.0).cos() } else { 1.0 };
        (size * dip, turns + (psk - CENTER) * t)
    });
    add(&mut iq, &sent);
    add(&mut iq, &teletype(4.0, rtty, size));
    let rows = rows(RATE, &blocks(RATE, &iq), &[spot(psk, 100.0), spot(rtty, 400.0), spot(CENTER - 50_000.0, 100.0)]);
    let mean = means(&rows);
    let (psk, rtty, none) = (&mean[..24], &mean[24..48], &mean[48..]);
    let part = |m: &[f32]| m.iter().sum::<f32>() / m.len() as f32;
    // 31 Hz in the middle against the edges, and against a place with noise only.
    let noise = part(none);
    assert!(part(&psk[8..16]) > noise + 12.0, "{psk:?} over {noise}");
    assert!(part(&psk[..3]).max(part(&psk[21..])) < noise + 6.0, "{psk:?} over {noise}");
    // 16.7 Hz a column: the tones are 5.1 columns to each side of the middle.
    let (low, dip, high) = (rtty[6].max(rtty[7]), part(&rtty[11..13]), rtty[16].max(rtty[17]));
    assert!(low.min(high) > dip + 6.0 && low.min(high) > noise + 15.0, "{low} {dip} {high} over {noise}");
}

#[test]
fn levels_are_those_of_a_close_up() {
    for rate in [250_000, 2_000_000] {
        // As much in each hertz.
        let seen = blocks(rate, &hiss(rate, 2.0, 0.01 * (f64::from(rate) / 250_000.0).sqrt()));
        let spec = RxSpec::new(CENTER, Mode::Cw);
        let mut close_up = CloseUp::new(&epoch(rate), &spec).expect("on the band");
        let (mut fine, mut count) = (0.0, 0);
        for block in &seen {
            let mut frame = Vec::new();
            if close_up.process(block, &mut frame) {
                fine += frame[HEADER..HEADER + 512].iter().map(|b| db(*b)).sum::<f32>() / 512.0;
                count += 1;
            }
        }
        // As wide a column as there.
        let rows = rows(rate, &seen, &[spot(CENTER, 281.0), spot(CENTER + 9000.0, 281.0)]);
        let traces = means(&rows).iter().sum::<f32>() / 48.0;
        assert!((traces - fine / count as f32).abs() < 1.0, "{rate}: {traces} and {}", fine / count as f32);
    }
}

#[test]
fn everyone_has_their_own_and_the_last_one_counts() {
    let seen = blocks(RATE, &tone(RATE, 1.0, CENTER, 0.1));
    let mut traces = Traces::new(&epoch(RATE)).expect("a good rate");
    let serials = |traces: &mut Traces, blocks: &[Arc<Block>]| {
        let mut got = Vec::new();
        blocks.iter().for_each(|b| traces.process(b, |who, f| got.push((who, Header::read(&f).expect("one").stream))));
        got.sort_unstable();
        got.dedup();
        got
    };
    traces.want(1, 10, &[spot(CENTER, 100.0)]);
    traces.want(2, 20, &[spot(CENTER, 100.0), spot(CENTER + 200_000.0, 100.0)]);
    traces.want(1, 11, &[spot(CENTER, 100.0)]);
    assert_eq!(serials(&mut traces, &seen[..20]), [(1, 11), (2, 20)]);
    traces.want(2, 21, &[]);
    assert_eq!(serials(&mut traces, &seen[20..30]), [(1, 11)]);
    traces.want(1, 12, &[]);
    assert!(traces.is_empty());
    assert_eq!(serials(&mut traces, &seen[30..]), []);
}

/// How much of a core they take: `cargo test --release -p cq-dsp --test traces -- --ignored --nocapture`.
#[test]
#[ignore = "only its numbers matter, on a quiet machine"]
fn cost() {
    for rate in [500_000, 2_400_000, 10_000_000, 20_000_000] {
        let seen = blocks(rate, &hiss(rate, 1.0, 0.01));
        for (listeners, same) in [(0u32, true), (1, true), (20, true), (20, false)] {
            let mut traces = Traces::new(&epoch(rate)).expect("a good rate");
            let usable = f64::from(rate) * 0.96;
            let places = if same { 32 } else { 32 * listeners };
            for who in 0..listeners {
                let first = if same { 0 } else { who * 32 };
                let place = |n| CENTER - usable / 2.0 + usable * (f64::from(n) + 0.5) / f64::from(places);
                let spots: Vec<_> = (first..first + 32).map(|n| spot(place(n), 3000.0)).collect();
                traces.want(u64::from(who), 1, &spots);
            }
            let (mut all, mut longest) = (f64::MAX, f64::MAX);
            for _ in 0..5 {
                let (began, mut most) = (Instant::now(), 0.0_f64);
                for block in &seen {
                    let one = Instant::now();
                    traces.process(block, |_, frame| assert!(frame.len() > HEADER));
                    most = most.max(one.elapsed().as_secs_f64());
                }
                all = all.min(began.elapsed().as_secs_f64() / (seen.len() as f64 / 50.0));
                longest = longest.min(most);
            }
            println!(
                "{rate}/s, {listeners} listeners, same places {same}: {:.2} % of a core, longest {:.2} ms",
                all * 100.0,
                longest * 1000.0
            );
        }
    }
}
