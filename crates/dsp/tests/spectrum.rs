//! Waterfall rows, checked through the bytes a browser would get.

mod common;

use common::*;
use cq_dsp::{Block, Spectrum};
use cq_proto::{
    Iq,
    frame::{DB_FLOOR, DB_SCALE, HEADER, Header, Kind},
};
use std::sync::Arc;

struct Row {
    header: Header,
    bytes: Vec<u8>,
}

impl Row {
    fn peak(&self) -> (usize, f32) {
        let (i, b) = self.bytes.iter().enumerate().max_by_key(|(_, b)| **b).expect("not empty");
        (i, f32::from(*b) / DB_SCALE + DB_FLOOR)
    }
}

fn rows(rate: u32, blocks: &[Arc<Block>], low: f64, high: f64, columns: u16) -> Vec<Row> {
    let mut spectrum = Spectrum::new(&epoch(rate), low, high, columns).expect("a good view");
    let mut rows = Vec::new();
    for b in blocks {
        let mut frame = Vec::new();
        if spectrum.process(b, &mut frame) {
            let header = Header::read(&frame).expect("a good header");
            assert_eq!((header.kind, header.codec, header.stream), (Kind::Spectrum, 0, 0));
            assert_eq!(header.count, columns);
            let edges = &frame[HEADER + usize::from(columns)..];
            assert_eq!(edges[..8], low.to_le_bytes());
            assert_eq!(edges[8..], high.to_le_bytes());
            rows.push(Row { header, bytes: frame[HEADER..HEADER + usize::from(columns)].to_vec() });
        } else {
            assert!(frame.is_empty());
        }
    }
    rows
}

#[test]
fn a_thin_line_shows_at_full_strength_in_any_view() {
    for rate in [250_000, 6_000_000] {
        let freq = CENTER + 40_012.3;
        let seen = blocks(rate, &tone(rate, 0.5, freq, 0.01));
        let half = f64::from(rate) / 2.0;
        let views = [
            (CENTER - half, CENTER + half),
            (freq - 30_000.0, freq + 50_000.0),
            (freq - 1500.0, freq + 2500.0),
            (freq - 300.0, freq + 100.0),
        ];
        for (low, high) in views {
            for columns in [1, 37, 1000, 4096] {
                let rows = rows(rate, &seen, low, high, columns);
                let (column, db) = rows.last().expect("some rows").peak();
                // -40 dB; between two bins the line may read a little lower.
                assert!((-42.0..-39.3).contains(&db), "{rate} {low} {high} {columns}: {db} dB");
                let width = (high - low) / f64::from(columns);
                let hz = low + (column as f64 + 0.5) * width;
                assert!((hz - freq).abs() <= width / 2.0 + 13.0, "{rate} {columns}: line at {hz}");
            }
        }
    }
}

#[test]
fn zooming_in_separates_close_signals() {
    let rate = 500_000;
    let mut iq = tone(rate, 1.0, CENTER + 1000.0, 0.01);
    add(&mut iq, &tone(rate, 1.0, CENTER + 1030.0, 0.01));
    let rows = rows(rate, &blocks(rate, &iq), CENTER + 900.0, CENTER + 1100.0, 200);
    let row = &rows.last().expect("some rows").bytes;
    let (a, dip, b) = (row[100], row[115], row[130]);
    assert!(dip + 25 < a.min(b), "{a} {dip} {b}");
}

#[test]
fn rows_come_twenty_times_a_second_with_true_positions() {
    let rate = 500_000;
    // The line appears halfway through.
    let mut iq = vec![Iq::default(); rate as usize];
    let late = tone(rate, 2.0, CENTER + 5000.0, 0.1);
    iq.extend(&late[rate as usize..]);
    for (low, high) in [(CENTER - 200_000.0, CENTER + 200_000.0), (CENTER + 4000.0, CENTER + 6000.0)] {
        let rows = rows(rate, &blocks(rate, &iq), low, high, 800);
        assert!((35..=40).contains(&rows.len()), "{}", rows.len());
        assert!(rows.windows(2).all(|r| r[1].header.at.sample > r[0].header.at.sample));
        let first = rows.iter().find(|r| r.peak().1 > -30.0).expect("the line shows up");
        let late_s = first.header.at.sample as f64 / f64::from(rate) - 1.0;
        assert!((-0.08..0.09).contains(&late_s), "appears at {late_s} s");
    }
}

#[test]
fn a_view_may_stick_out_but_must_make_sense() {
    let rate = 250_000;
    let iq = tone(rate, 0.3, CENTER, 0.1);
    let rows = rows(rate, &blocks(rate, &iq), CENTER - 200_000.0, CENTER + 200_000.0, 400);
    assert!(rows[0].bytes[..74].iter().all(|b| *b == 0));
    let bad = [
        (f64::NAN, CENTER, 100),
        (CENTER, CENTER - 1.0, 100),
        (CENTER, CENTER, 100),
        (0.0, 1.0e300, 100),
        (1.0e6, 1.1e6, 100),
        (CENTER, CENTER + 1000.0, 0),
        (CENTER, CENTER + 1000.0, u16::MAX),
    ];
    for (low, high, columns) in bad {
        assert!(Spectrum::new(&epoch(rate), low, high, columns).is_err(), "{low} {high} {columns}");
    }
}
