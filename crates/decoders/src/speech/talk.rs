//! Made-up sound for tests, with pauses of known length, and a Whisper server that isn't
//! one: it writes a word for each burst of sound.

use super::{Captions, RATE, Server, whisper::Heard};
use cq_proto::{At, Decoded, Decoder, Epoch, Payload, Samples, decoder::Word};
use std::{
    f32::consts::TAU,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Mutex, MutexGuard, Once, PoisonError},
    thread,
};

pub fn noise(seconds: f32, level: f32) -> Vec<f32> {
    let mut state = 1u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 8_388_608.0 - 1.0
    };
    (0..(seconds * RATE as f32) as usize).map(|_| next() * level).collect()
}

pub fn quiet(seconds: f32) -> Vec<f32> {
    noise(seconds, 0.004)
}

/// Words of 0.3 s with 0.1 s between them.
pub fn words(n: usize) -> Vec<f32> {
    let mut sound = quiet(0.4 * n as f32 - 0.1);
    for (i, x) in sound.iter_mut().enumerate().filter(|(i, _)| i % 6400 < 4800) {
        let t = i as f32 / RATE as f32;
        *x += [350.0, 700.0, 1300.0, 2100.0].iter().map(|hz| 0.08 * (TAU * hz * t).sin()).sum::<f32>();
    }
    sound
}

/// What the server gets wrong.
#[derive(Default, Clone, Copy)]
pub struct Mood {
    /// Words start and end so much too early, in seconds.
    pub early: f64,
    /// It finds no words in anything with fewer bursts than this.
    pub least: usize,
}

static MOOD: Mutex<Mood> = Mutex::new(Mood { early: 0.0, least: 0 });

/// Captions of sound that comes 20 ms at a time.
pub struct Station {
    captions: Captions,
    at: u64,
    _alone: MutexGuard<'static, ()>,
}

impl Station {
    pub fn new(mood: Mood) -> Self {
        static ALONE: Mutex<()> = Mutex::new(());
        static STARTED: Once = Once::new();
        static SPEECH: Server = Server::new();
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        STARTED.call_once(|| {
            let socket = TcpListener::bind("127.0.0.1:0").expect("a port");
            SPEECH.set(socket.local_addr().ok());
            thread::spawn(move || socket.incoming().flatten().for_each(answer));
        });
        *MOOD.lock().expect("a mood") = mood;
        let epoch = Epoch { id: 1, center_hz: 1e6, rate: RATE, started_ms: 0 };
        let captions = Captions::with(&SPEECH, &crate::CAPTIONS, 1e6, epoch).expect("a server");
        Self { captions, at: 0, _alone: alone }
    }

    /// The final words and the drafts.
    pub fn hear(&mut self, sound: &[f32]) -> (Vec<Word>, Vec<Vec<Word>>) {
        let (mut finals, mut drafts) = (Vec::new(), Vec::new());
        for block in sound.chunks(320) {
            let mut out: Vec<Decoded> = Vec::new();
            self.captions.push(Samples::Audio(block), At { epoch: 1, sample: self.at }, &mut out);
            self.at += block.len() as u64;
            for decoded in out {
                match decoded.payload {
                    Payload::Words { words, draft: true } => drafts.push(words),
                    Payload::Words { words, .. } => finals.extend(words),
                    other => panic!("{other:?}"),
                }
            }
        }
        (finals, drafts)
    }

    pub fn reset(&mut self) {
        self.captions.reset();
    }
}

fn answer(mut client: TcpStream) {
    let mut asked = Vec::new();
    let mut some = [0; 65536];
    while !asked.ends_with(b"--\r\n") {
        match client.read(&mut some) {
            Ok(n) if n > 0 => asked.extend(&some[..n]),
            // Somebody only looked whether it answers.
            _ => return,
        }
    }
    let wav = asked.windows(4).position(|w| w == b"RIFF").expect("a sound file") + 44;
    let end = asked.windows(4).rposition(|w| w == b"\r\n--").expect("an end");
    let sound: Vec<f32> =
        asked[wav..end].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    let mood = *MOOD.lock().expect("a mood");
    let loudest = sound.iter().copied().fold(0.0, f32::max);
    let is_loud = |c: &[f32]| c.iter().any(|x| *x > loudest / 4.0);
    let loud: Vec<bool> = sound.chunks(320).map(is_loud).collect();
    let mut found = Vec::new();
    for (n, _) in loud.iter().enumerate().filter(|(n, l)| **l && (*n == 0 || !loud[n - 1])) {
        let long = loud[n..].iter().take_while(|l| **l).count();
        let time = |n: usize| (n as f64 * 0.02 - mood.early).max(0.0);
        found.push(serde_json::json!({"word": " so", "start": time(n), "end": time(n + long), "probability": 0.9}));
    }
    if found.len() < mood.least {
        found.clear();
    }
    let body = serde_json::json!({"segments": [{"text": " so", "words": found}]}).to_string();
    let _ = write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
}

fn pauses(words: &[Word]) -> Vec<(usize, f32)> {
    words.iter().map(|w| w.pause).enumerate().filter(|(_, p)| *p > 0.0).collect()
}

fn are(found: &[(usize, f32)], expected: &[(usize, f32)]) {
    let fits = |((m, a), (n, b)): (&(usize, f32), &(usize, f32))| m == n && (a - b).abs() < 0.11;
    assert!(found.len() == expected.len() && found.iter().zip(expected).all(fits), "{found:?}, not {expected:?}");
}

#[test]
fn a_pause_is_measured_inside_a_piece_and_between_two() {
    let sound = [quiet(1.0), words(4), quiet(0.7), words(3), quiet(1.5), words(9), quiet(2.0)].concat();
    let (finals, _) = Station::new(Mood::default()).hear(&sound);
    assert_eq!(finals.len(), 16);
    are(&pauses(&finals), &[(4, 0.7), (7, 1.5)]);
}

#[test]
fn a_long_wait_is_as_long_as_it_was() {
    // Static crackles in between, and is no voice.
    let mut wait = quiet(60.0);
    for (n, crackle) in [(20, 0.06), (40, 0.4)] {
        let from = n * RATE as usize;
        wait[from..].iter_mut().zip(noise(crackle, 0.1)).for_each(|(x, y)| *x += y);
    }
    let sound = [words(9), wait, words(9), quiet(1.0)].concat();
    let (finals, _) = Station::new(Mood { least: 3, ..Mood::default() }).hear(&sound);
    are(&pauses(&finals), &[(9, 60.0)]);
}

#[test]
fn what_has_no_words_counts_as_a_pause() {
    let sound = [words(9), quiet(5.0), words(2), quiet(5.0), words(9), quiet(1.0)].concat();
    let (finals, _) = Station::new(Mood { least: 3, ..Mood::default() }).hear(&sound);
    are(&pauses(&finals), &[(9, 10.7)]);
}

#[test]
fn nobody_was_waited_for_after_a_start_or_a_reset() {
    let mut station = Station::new(Mood::default());
    let sound = [quiet(8.0), words(9), quiet(1.0)].concat();
    for _ in 0..2 {
        let (finals, drafts) = station.hear(&sound);
        assert_eq!(finals.len(), 9);
        assert!(!drafts.is_empty());
        are(&pauses(&finals), &[]);
        are(&pauses(&drafts.concat()), &[]);
        station.reset();
    }
}

#[test]
fn a_draft_has_the_pauses_of_the_final_words() {
    let sound = [words(9), quiet(3.0), words(4), quiet(0.6), words(7), quiet(1.0)].concat();
    let (finals, drafts) = Station::new(Mood::default()).hear(&sound);
    let later: Vec<_> = drafts.iter().filter(|d| d[0].at.sample > 5 * u64::from(RATE)).collect();
    assert!(later.len() >= 2 && later.iter().any(|d| d.len() > 5));
    for draft in later {
        let expected: Vec<f32> = finals[9..].iter().map(|w| w.pause).take(draft.len()).collect();
        assert_eq!(draft.iter().map(|w| w.pause).collect::<Vec<_>>(), expected);
    }
    are(&pauses(&finals), &[(9, 3.0), (13, 0.6)]);
}

#[test]
fn a_word_with_the_wrong_time_still_gets_its_pause() {
    for early in [0.2, -0.2, 0.4] {
        let sound = [words(5), quiet(0.8), words(6), quiet(1.0)].concat();
        let (finals, _) = Station::new(Mood { early, ..Mood::default() }).hear(&sound);
        assert_eq!(finals.len(), 11);
        are(&pauses(&finals), &[(5, 0.8)]);
    }
}

#[test]
fn a_pause_goes_after_the_sentence_when_the_times_leave_it_open() {
    let word = |start, end, text: &str| Heard { start, end, text: text.into(), sure: 1.0 };
    // Whisper lets words reach into a pause from both sides.
    let heard = [word(0.0, 0.5, "It"), word(0.5, 1.2, "is."), word(1.2, 1.9, "Yes"), word(1.9, 2.4, "it")];
    assert_eq!(super::pauses::before(&heard, &[0.0..1.0, 1.8..2.4], Some(0.0)), [0.0, 0.0, 0.8, 0.0]);
    assert_eq!(super::pauses::before(&heard, &[], Some(-9.0)), [0.0; 4]);
    assert!(super::pauses::before(&[], &[0.0..1.0], Some(-9.0)).is_empty());
    assert_eq!(super::pauses::before(&heard, &[0.0..2.4], Some(-9e9))[0], 3600.0);
}
