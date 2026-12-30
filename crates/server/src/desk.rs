//! Who listens to what at one playhead. Equal receivers are worked out once
//! and sent to everyone who asked for them.

use crate::{
    audio::{self, Frame, Framer},
    bands::Bands,
    bands::fits,
    connect::is_amateur_talk,
    decoding::{Job, Output, TextReader, TextReaders, Worker},
    gallery::Gallery,
    limits::{Full, RadioSlots, Who},
    lock,
    memory::Memory,
    outbox::Tap,
    parts::{Channel, Decoders, Dsp, PathOutput, SignalPath, Want},
    reports::Reports,
    traces::Spots,
    view::View,
    voices::{CAPTIONS, Heard, Voices},
    votes::ListenerId,
};
use axum::body::Bytes;
use cq_decoders::{
    recorder,
    voice::{Caught, Talker},
};
use cq_proto::{
    At, Decoded, DecoderInfo, Epoch, Input, Mode, Payload, RxSpec, Samples, ServerMsg, Signal,
    message::{Level, RxId},
    privacy::Topic,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

/// Amateurs use the lower sideband below this, for pictures as for voices.
const LOWER_BELOW_HZ: f64 = 10e6;

/// What a decoder wants to be fed here.
fn needs(info: &DecoderInfo, freq_hz: f64) -> Input {
    match info.input {
        Input::Audio { mode: Mode::Usb, rate, low_hz, high_hz } if info.id == "sstv" && freq_hz < LOWER_BELOW_HZ => {
            Input::Audio { mode: Mode::Lsb, rate, low_hz: -high_hz, high_hz: -low_hz }
        }
        input => input,
    }
}

/// A decoder that always runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub decoder: String,
    pub freq_hz: f64,
    /// Only the recorder is told; the others know what they need.
    pub mode: Option<Mode>,
}

impl Standing {
    fn input(&self, decoders: &dyn Decoders) -> Option<Input> {
        if self.decoder == recorder::ID {
            return self.mode.and_then(recorder::input);
        }
        decoders.info(&self.decoder).map(|info| needs(&info, self.freq_hz))
    }
}

pub struct Desk {
    dsp: Arc<dyn Dsp>,
    decoders: Arc<dyn Decoders>,
    decoder_slots: RadioSlots,
    epoch: Epoch,
    last_channel: Channel,
    people: HashMap<ListenerId, Person>,
    receivers: Vec<Receiver>,
    texts: Vec<Text>,
    /// Only the live desk has one; the past was remembered when it was live.
    memory: Option<Arc<Memory>>,
    /// Goes with the memory: the past was reported when it was live.
    reports: Option<Arc<Reports>>,
    /// The same: only what is received now is kept.
    gallery: Option<Arc<Gallery>>,
    /// Those of the radio, for the same reason.
    bands: Option<Arc<Bands>>,
    voices: Arc<Voices>,
}

struct Person {
    tap: Tap,
    view: Option<View>,
}

/// One receiver and everyone listening to it.
struct Receiver {
    channel: Channel,
    /// In stereo if anyone here wants it. The others get the middle.
    spec: RxSpec,
    /// False while the radio is on another band.
    running: bool,
    framer: Framer,
    ears: Vec<Ear>,
}

impl Receiver {
    /// Whether the owner hears it now, and not a replay in its place.
    fn is_owners(&self) -> bool {
        self.ears.iter().any(|e| e.owner && e.held.is_none())
    }
}

struct Ear {
    who: ListenerId,
    rx: RxId,
    stream: u32,
    tap: Tap,
    /// Wants both channels, while there are two.
    stereo: bool,
    /// Belongs to whoever runs the station.
    owner: bool,
    /// What this listener is hearing instead, if anything.
    held: Option<Held>,
}

/// A replay in place of the live sound.
struct Held {
    replay: u64,
    /// The latest live frames and where they start, to join up with its end.
    missed: VecDeque<(u64, Bytes)>,
}

/// About a third of a second; a replay stops closer than that to live.
const MISSED: usize = 8;

/// One decoder and everyone reading it.
struct Text {
    channel: Channel,
    decoder: String,
    freq_hz: f64,
    readers: TextReaders,
    /// Runs whether anyone reads it or not, and tells everyone.
    background: bool,
    /// What to feed it, and in which mode.
    input: Input,
    /// `None` while the radio is on another band or the decoder could not start.
    worker: Option<Worker>,
}

pub struct Opening {
    pub who: ListenerId,
    pub rx: RxId,
    pub stream: u32,
    pub spec: RxSpec,
    pub decoder: Option<String>,
    pub tap: Tap,
    pub payer: Who,
}

impl Desk {
    pub fn new(
        dsp: Arc<dyn Dsp>,
        decoders: Arc<dyn Decoders>,
        decoder_slots: RadioSlots,
        voices: Arc<Voices>,
        epoch: Epoch,
    ) -> Self {
        Self {
            dsp,
            decoders,
            decoder_slots,
            epoch,
            last_channel: 0,
            people: HashMap::new(),
            receivers: Vec::new(),
            texts: Vec::new(),
            memory: None,
            reports: None,
            gallery: None,
            bands: None,
            voices,
        }
    }

    /// Keep what is decoded here, and always run these decoders. They start
    /// with the next look at the band, wherever the radio can hear them.
    pub fn remember(
        &mut self,
        memory: Arc<Memory>,
        reports: Arc<Reports>,
        gallery: Arc<Gallery>,
        bands: Arc<Bands>,
        background: &[Standing],
    ) {
        self.memory = Some(memory);
        self.reports = Some(reports);
        self.gallery = Some(gallery);
        self.bands = Some(bands);
        for one in background {
            if let Some(input) = one.input(&*self.decoders) {
                self.new_text(&one.decoder, one.freq_hz, input, true);
            }
        }
    }

    /// Run these all the time instead of the ones until now. Listeners who
    /// opened one of those keep theirs.
    pub fn always_decode(&mut self, path: &mut dyn SignalPath, wanted: &[Standing]) {
        let decoders = self.decoders.clone();
        let is = |t: &Text, w: &Standing| {
            t.decoder == w.decoder && t.freq_hz == w.freq_hz && Some(t.input) == w.input(&*decoders)
        };
        for index in 0..self.texts.len() {
            let text = &mut self.texts[index];
            if !text.background || wanted.iter().any(|w| is(text, w)) {
                continue;
            }
            // What runs tells everyone, so it can't simply go on for its readers.
            text.background = false;
            if text.worker.take().is_some() {
                path.close(text.channel);
            }
            if !lock(&text.readers).is_empty() {
                let _ = self.start_text(path, index);
            }
        }
        self.remove_readers(path, |_| false);
        for one in wanted {
            if !self.texts.iter().any(|t| t.background && is(t, one))
                && let Some(input) = one.input(&*decoders)
            {
                self.new_text(&one.decoder, one.freq_hz, input, true);
            }
        }
    }

    fn new_text(&mut self, decoder: &str, freq_hz: f64, input: Input, background: bool) -> usize {
        let channel = self.new_channel();
        let readers = TextReaders::default();
        self.texts.push(Text { channel, decoder: decoder.into(), freq_hz, readers, background, input, worker: None });
        self.texts.len() - 1
    }

    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// Receivers and decoder feeds being worked out right now.
    pub fn running(&self) -> usize {
        self.receivers.iter().filter(|r| r.running).count() + self.texts.iter().filter(|t| t.worker.is_some()).count()
    }

    pub fn join(&mut self, path: &mut dyn SignalPath, who: ListenerId, tap: Tap, view: Option<View>) {
        path.view(who, view.as_ref());
        self.people.insert(who, Person { tap, view });
    }

    /// The listener's playhead jumped while staying at this desk.
    pub fn renew(&mut self, who: ListenerId, tap: &Tap) {
        for ear in self.receivers.iter_mut().flat_map(|r| &mut r.ears).filter(|e| e.who == who) {
            ear.tap = tap.clone();
        }
        if let Some(person) = self.people.get_mut(&who) {
            person.tap = tap.clone();
        }
    }

    pub fn leave(&mut self, path: &mut dyn SignalPath, who: ListenerId) {
        self.people.remove(&who);
        path.view(who, None);
        path.traces(who, None);
        self.remove_ears(path, |e| e.who == who);
        self.remove_readers(path, |r| r.who == who);
    }

    pub fn view(&mut self, path: &mut dyn SignalPath, who: ListenerId, view: View) {
        if let Some(person) = self.people.get_mut(&who) {
            path.view(who, Some(&view));
            person.view = Some(view);
        }
    }

    pub fn traces(&mut self, path: &mut dyn SignalPath, who: ListenerId, wanted: Option<&Spots>) {
        if self.people.contains_key(&who) {
            path.traces(who, wanted);
        }
    }

    pub fn open(&mut self, path: &mut dyn SignalPath, new: Opening) {
        if let Some(decoder) = new.decoder {
            self.read(
                path,
                &decoder,
                &new.spec,
                TextReader { who: new.who, rx: new.rx, out: new.tap.out.clone(), payer: new.payer },
            );
        }
        let ear = Ear {
            who: new.who,
            rx: new.rx,
            stream: new.stream,
            tap: new.tap,
            stereo: new.spec.stereo,
            owner: new.payer == Who::Owner,
            held: None,
        };
        self.listen(path, new.spec, ear);
    }

    pub fn change(&mut self, path: &mut dyn SignalPath, who: ListenerId, rx: RxId, stream: u32, spec: RxSpec) {
        let same = |e: &Ear| e.who == who && e.rx == rx;
        let Some(index) = self.receivers.iter().position(|r| r.ears.iter().any(same)) else { return };
        let taken = self.receivers.iter().any(|r| r.spec.is_like(&spec));
        let receiver = &mut self.receivers[index];
        let alone = receiver.ears.len() == 1;
        let same_rate = receiver.spec.mode.audio_rate() == spec.mode.audio_rate();
        if alone && !taken && same_rate && receiver.running && fits(&spec, &self.epoch) {
            path.change(receiver.channel, &spec);
            receiver.spec = spec;
            receiver.ears[0].stereo = spec.stereo;
        } else if let Some(at) = receiver.ears.iter().position(same) {
            let ear = receiver.ears.remove(at);
            self.listen(path, spec, Ear { stream, stereo: spec.stereo, ..ear });
            self.remove_ears(path, |_| false);
        }

        let mine = |r: &TextReader| r.who == who && r.rx == rx;
        let moved = self.texts.iter().find(|t| t.freq_hz != spec.freq_hz && lock(&t.readers).iter().any(mine));
        if let Some(text) = moved {
            let decoder = text.decoder.clone();
            let reader = lock(&text.readers).iter().find(|r| mine(r)).cloned();
            self.remove_readers(path, mine);
            if let Some(reader) = reader {
                self.read(path, &decoder, &spec, reader);
            }
        }
    }

    pub fn close(&mut self, path: &mut dyn SignalPath, who: ListenerId, rx: RxId) {
        self.remove_ears(path, |e| e.who == who && e.rx == rx);
        self.remove_readers(path, |r| r.who == who && r.rx == rx);
    }

    /// Send nothing to this receiver while `replay` plays there instead.
    pub fn hold(&mut self, who: ListenerId, rx: RxId, replay: u64) {
        if let Some(ear) = self.ear(who, rx) {
            ear.held = Some(Held { replay, missed: VecDeque::new() });
        }
    }

    /// Go on with the live sound, from the frame nearest to `end` if the replay
    /// got that far.
    pub fn release(&mut self, who: ListenerId, rx: RxId, replay: u64, end: Option<u64>) {
        let half_frame = u64::from(self.epoch.rate / audio::PER_SECOND / 2);
        if let Some(ear) = self.ear(who, rx)
            && let Some(held) = ear.held.take_if(|h| h.replay == replay)
            && let Some(end) = end
        {
            for (_, frame) in held.missed.into_iter().filter(|(start, _)| start + half_frame >= end) {
                ear.tap.frame(frame);
            }
        }
    }

    /// The radio moved. Start what fits the new band on a fresh path and keep
    /// the rest for when its band returns. Only traces are forgotten: they were
    /// of what was on the old band.
    pub fn moved(&mut self, path: &mut dyn SignalPath, epoch: Epoch) {
        self.epoch = epoch;
        for (who, person) in &self.people {
            path.view(*who, person.view.as_ref());
        }
        for r in &mut self.receivers {
            r.framer = Framer::new(&*self.dsp, r.spec.mode.audio_rate(), epoch.rate);
            r.running = fits(&r.spec, &epoch);
            if r.running {
                path.open(r.channel, &Want::Listen(r.spec));
            }
        }
        for text in &mut self.texts {
            text.worker = None;
        }
        for index in 0..self.texts.len() {
            if let Err(why) = self.start_text(path, index) {
                complain(&lock(&self.texts[index].readers), why);
            }
        }
    }

    /// Try again to start the decoders there was no room for.
    pub fn start_waiting_texts(&mut self, path: &mut dyn SignalPath) {
        for index in 0..self.texts.len() {
            // Their readers know already that they have to wait.
            let _ = self.start_text(path, index);
        }
    }

    /// The next samples do not follow the last ones.
    pub fn jumped(&mut self) {
        for r in &mut self.receivers {
            r.framer.reset();
            for held in r.ears.iter_mut().filter_map(|e| e.held.as_mut()) {
                held.missed.clear();
            }
        }
        for worker in self.texts.iter_mut().filter_map(|t| t.worker.as_mut()) {
            worker.reset();
        }
    }

    pub fn signals(&self, at: At, signals: &[Signal]) {
        for person in self.people.values() {
            person.tap.text(ServerMsg::Signals { at, signals: signals.to_vec() });
        }
    }

    /// Tell everyone how strong their receivers' signals are.
    pub fn levels(&self, path: &dyn SignalPath) {
        let mut found: HashMap<ListenerId, Vec<Level>> = HashMap::new();
        for r in self.receivers.iter().filter(|r| r.running) {
            let Some((snr_db, active)) = path.level(r.channel) else { continue };
            for ear in &r.ears {
                found.entry(ear.who).or_default().push(Level { id: ear.rx, snr_db, active });
            }
        }
        if let Some(reports) = &self.reports
            && !self.is_hidden()
        {
            for r in self.receivers.iter().filter(|r| r.running && r.is_owners()) {
                reports.listens(r.spec.mode, r.spec.freq_hz);
            }
        }
        for (who, levels) in found {
            if let Some(person) = self.people.get(&who) {
                person.tap.text(ServerMsg::Levels { levels });
            }
        }
    }

    /// Whether this band is only for the owner.
    fn is_hidden(&self) -> bool {
        self.bands.as_ref().is_some_and(|b| b.is_hidden(&self.epoch))
    }

    fn new_channel(&mut self) -> Channel {
        self.last_channel = self.last_channel.wrapping_add(1);
        self.last_channel
    }

    fn ear(&mut self, who: ListenerId, rx: RxId) -> Option<&mut Ear> {
        self.receivers.iter_mut().flat_map(|r| &mut r.ears).find(|e| e.who == who && e.rx == rx)
    }

    fn listen(&mut self, path: &mut dyn SignalPath, spec: RxSpec, ear: Ear) {
        if let Some(receiver) = self.receivers.iter_mut().find(|r| r.spec.is_like(&spec)) {
            receiver.ears.push(ear);
            return self.settle_stereo(path);
        }
        let channel = self.new_channel();
        let running = fits(&spec, &self.epoch);
        if running {
            path.open(channel, &Want::Listen(spec));
        }
        let framer = Framer::new(&*self.dsp, spec.mode.audio_rate(), self.epoch.rate);
        self.receivers.push(Receiver { channel, spec, running, framer, ears: vec![ear] });
    }

    fn read(&mut self, path: &mut dyn SignalPath, decoder: &str, spec: &RxSpec, reader: TextReader) {
        let Some(info) = self.decoders.info(decoder) else { return };
        let input = match needs(&info, spec.freq_hz) {
            // Captions hear what the listener hears; other decoders know what they need.
            Input::Audio { rate, .. } if decoder == CAPTIONS => {
                Input::Audio { mode: spec.mode, rate, low_hz: spec.low_hz, high_hz: spec.high_hz }
            }
            other => other,
        };
        // Two filters on one frequency can hear different people.
        let freq_hz = spec.freq_hz;
        let same = |t: &Text| t.decoder == decoder && t.freq_hz == freq_hz && t.input == input;
        let known = self.texts.iter().position(same);
        let index = known.unwrap_or_else(|| self.new_text(decoder, freq_hz, input, false));
        lock(&self.texts[index].readers).push(reader.clone());
        if fits(spec, &self.epoch) && !can_feed(decoder, &input, freq_hz, &self.epoch) {
            complain(
                &[reader],
                "This mode needs more room than the band has here. Tune nearer its middle, or use a wider band.",
            );
            return;
        }
        if let Err(why) = self.start_text(path, index) {
            complain(&[reader], why);
        }
    }

    /// Start a decoder that is not running, if it can hear its signal now. The
    /// error is why there is no room for it.
    fn start_text(&mut self, path: &mut dyn SignalPath, index: usize) -> Result<(), &'static str> {
        let hidden = self.is_hidden();
        let text = &mut self.texts[index];
        if text.worker.is_some() {
            return Ok(());
        }
        if !can_feed(&text.decoder, &text.input, text.freq_hz, &self.epoch) {
            return Ok(());
        }
        let readers = lock(&text.readers).iter().map(|r| r.payer).collect();
        let payers: Vec<Who> = if text.background { vec![Who::Server] } else { readers };
        let mut full = Full::Everyone;
        let slot = payers.into_iter().find_map(|who| self.decoder_slots.take(who).map_err(|f| full = f).ok());
        let slot = slot.ok_or(match full {
            Full::Everyone => "All text decoders are busy. Yours starts when one is free. You can still listen.",
            Full::Address => "Too many text decoders are open from your address. You can still listen.",
        })?;
        let output = Output {
            readers: text.readers.clone(),
            memory: self.memory.clone(),
            for_everyone: text.background,
            reports: self.reports.clone().filter(|_| text.background),
            gallery: self.gallery.clone(),
            hidden,
            voices: self.voices.clone(),
            heard: Heard::by(text.freq_hz, &text.input),
        };
        let job = Job { decoder: text.decoder.clone(), freq_hz: text.freq_hz, epoch: self.epoch, output };
        let worker = Worker::start(self.decoders.clone(), job, slot);
        text.worker = Some(worker.map_err(|_| "The text decoder could not be started. You can still listen.")?);
        path.open(text.channel, &wanted(text));
        Ok(())
    }

    /// Remove matching ears, and receivers nobody listens to any more.
    fn remove_ears(&mut self, path: &mut dyn SignalPath, gone: impl Fn(&Ear) -> bool) {
        self.receivers.retain_mut(|r| {
            r.ears.retain(|e| !gone(e));
            if r.ears.is_empty() && r.running {
                path.close(r.channel);
            }
            !r.ears.is_empty()
        });
        self.settle_stereo(path);
    }

    /// Work out the second channel of those receivers where somebody wants it.
    fn settle_stereo(&mut self, path: &mut dyn SignalPath) {
        for r in self.receivers.iter_mut().filter(|r| !r.ears.is_empty()) {
            let wanted = r.ears.iter().any(|e| e.stereo);
            if r.spec.stereo != wanted {
                r.spec.stereo = wanted;
                if r.running {
                    path.change(r.channel, &r.spec);
                }
            }
        }
    }

    fn remove_readers(&mut self, path: &mut dyn SignalPath, gone: impl Fn(&TextReader) -> bool) {
        self.texts.retain(|t| {
            let mut readers = lock(&t.readers);
            readers.retain(|r| !gone(r));
            let needed = t.background || !readers.is_empty();
            if !needed && t.worker.is_some() {
                path.close(t.channel);
            }
            needed
        });
    }
}

/// The recorder keeps what people would hear, with the gaps silenced.
fn wanted(text: &Text) -> Want {
    match text.input {
        Input::Audio { mode, low_hz, high_hz, .. } if text.decoder == recorder::ID => {
            Want::Record(RxSpec { low_hz, high_hz, quiet_gaps: true, ..RxSpec::new(text.freq_hz, mode) })
        }
        input => Want::Decode { freq_hz: text.freq_hz, input },
    }
}

fn complain(readers: &[TextReader], why: &str) {
    for r in readers {
        r.out.send(ServerMsg::Error { about: Some(r.rx), message: why.into() });
    }
}

/// Whether a decoder gets what it needs. One that reads many signals side by side still
/// reads those that are inside when a part of its window is beyond the capture, where it
/// finds silence. Bands often begin with Morse at their very edge.
fn can_feed(decoder: &str, input: &Input, freq_hz: f64, epoch: &Epoch) -> bool {
    let (low, high) = match *input {
        Input::Iq { .. } if decoder.ends_with("skim") => (0.0, 0.0),
        Input::Audio { low_hz, high_hz, .. } => (f64::from(low_hz), f64::from(high_hz)),
        Input::Iq { rate } => (f64::from(rate) * -0.4, f64::from(rate) * 0.4),
    };
    let usable = epoch.usable_hz();
    freq_hz + low >= usable.0 && freq_hz + high <= usable.1
}

impl PathOutput for Desk {
    fn row(&mut self, who: ListenerId, frame: Vec<u8>) {
        if let Some(person) = self.people.get(&who) {
            person.tap.frame(frame.into());
        }
    }

    fn traces(&mut self, who: ListenerId, frame: Vec<u8>) {
        self.row(who, frame);
    }

    fn close_up(&mut self, channel: Channel, frame: Vec<u8>) {
        let frame = Frame::from(frame);
        for ear in self.receivers.iter().filter(|r| r.channel == channel).flat_map(|r| &r.ears) {
            ear.tap.frame(frame.for_stream(ear.stream, false));
        }
    }

    fn talker(&mut self, channel: Channel, sample: u64, talker: Talker) {
        let Some(receiver) = self.receivers.iter().find(|r| r.channel == channel) else { return };
        let freq_hz = receiver.spec.freq_hz;
        let item = Decoded {
            decoder: "voice".into(),
            at: At { epoch: self.epoch.id, sample },
            freq_hz,
            snr_db: None,
            drift: None,
            // Outside the amateur bands these are taxis, hospitals and the police.
            topic: match receiver.spec.mode {
                broadcast if broadcast.is_hd_radio() || matches!(broadcast, Mode::Drm | Mode::Dab) => {
                    Topic::PublicService
                }
                _ if is_amateur_talk(&receiver.spec) => Topic::HamContact,
                _ => Topic::Neighborhood,
            },
            payload: Payload::Message { text: talker.text, from: talker.from, to: talker.to, position: None },
        };
        for ear in &receiver.ears {
            ear.tap.out.send(ServerMsg::Decoded { id: Some(ear.rx), item: item.clone() });
        }
        if let Some(memory) = &self.memory {
            memory.keep(&item, self.epoch.rate);
        }
    }

    fn caught(&mut self, channel: Channel, caught: Caught) {
        let Some(reports) = self.reports.as_ref().filter(|_| !self.is_hidden()) else { return };
        if let Some(r) = self.receivers.iter().find(|r| r.channel == channel && r.is_owners()) {
            reports.catches(r.spec.mode, r.spec.freq_hz, caught);
        }
    }

    fn sound(&mut self, channel: Channel, sample: u64, audio: &[f32], side: &[f32]) {
        let Some(Receiver { framer, ears, .. }) = self.receivers.iter_mut().find(|r| r.channel == channel) else {
            return self.feed(channel, sample, Samples::Audio(audio));
        };
        framer.push(At { epoch: self.epoch.id, sample }, audio, side, |frame| {
            for ear in ears.iter_mut() {
                let both = ear.stereo && frame.has_two() && ear.tap.takes_stereo();
                let bytes = frame.for_stream(ear.stream, both);
                let Some(held) = &mut ear.held else {
                    ear.tap.frame(bytes);
                    continue;
                };
                if held.missed.len() == MISSED {
                    held.missed.pop_front();
                }
                held.missed.push_back((frame.start(), bytes));
            }
        });
    }

    fn channel(&mut self, channel: Channel, sample: u64, samples: Samples<'_>) {
        match samples {
            Samples::Audio(audio) => self.sound(channel, sample, audio, &[]),
            Samples::Iq(_) => self.feed(channel, sample, samples),
        }
    }
}

impl Desk {
    /// Give a decoder what it asked for.
    fn feed(&mut self, channel: Channel, sample: u64, samples: Samples<'_>) {
        let at = At { epoch: self.epoch.id, sample };
        if let Some(text) = self.texts.iter_mut().find(|t| t.channel == channel)
            && let Some(worker) = &mut text.worker
        {
            worker.push(at, samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_signals_are_read_up_to_the_edge_of_a_band_and_single_ones_need_their_room() {
        let epoch = Epoch { id: 1, center_hz: 3.75e6, rate: 500_000, started_ms: 0 };
        let iq = Input::Iq { rate: 48_000 };
        for (decoder, freq_hz, can) in [
            ("cwskim", 3.51e6, true),
            ("cwskim", 3.53e6, true),
            ("pskskim", 3.99e6, true),
            ("cwskim", 3.499e6, false),
            ("cwskim", 4.01e6, false),
            ("ais", 3.51e6, false),
            ("ais", 3.53e6, true),
        ] {
            assert_eq!(can_feed(decoder, &iq, freq_hz, &epoch), can, "{decoder} at {freq_hz}");
        }
    }
}
