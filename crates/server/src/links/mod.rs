//! Other programs on the owner's network: control of one receiver (`rigctl`),
//! the raw signal (`raw`) and live sound ([`sound`]). All of it is off until the
//! owner switches it on, under Connections in the settings or in `config.toml`.
//!
//! The two protocols know no passwords, so they listen on ports of their own and
//! never answer an address from the internet. The sound is part of the web server
//! and needs a token.

pub mod ears;
mod feed;
mod level;
mod net;
mod raw;
mod rigctl;
pub mod sound;
pub mod web;

use crate::{
    auth::secret,
    bands::check,
    hub::Hub,
    limits::{RadioNumber, Slot, Slots, Who},
    lock,
};
use anyhow::{Context, ensure};
use cq_proto::RxSpec;
use ears::{Ear, Ears};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    net::SocketAddr,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, sync::watch, task::JoinHandle};

const CONTROLLERS: usize = 8;
/// Each takes up to 6.4 MB a second.
const RAW_CLIENTS: usize = 4;
const SOUND_CLIENTS: usize = 4;

/// The part of `config.toml` about this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksSettings"))]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    pub control: Option<SocketAddr>,
    pub raw: Option<SocketAddr>,
    pub sound: bool,
}

impl Settings {
    pub fn check(&self) -> anyhow::Result<()> {
        // Port 0 means any that is free.
        let same = self.control.is_some_and(|at| at.port() != 0) && self.control == self.raw;
        ensure!(!same, "links: control and raw need different ports");
        Ok(())
    }
}

/// The receiver that other programs steer and hear.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksChosen"))]
pub struct Chosen {
    /// Made up by the page that has the receiver.
    pub id: String,
    pub spec: RxSpec,
    /// A program asked for a data mode, and wants to hear that it got one.
    #[serde(skip)]
    pub data: bool,
    /// The radio that hears it.
    #[serde(skip)]
    pub radio: RadioNumber,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksState"))]
pub struct State {
    pub chosen: Option<Chosen>,
    /// Goes up when a program changes something, so that a page can't undo it
    /// with settings from before.
    pub steered: u64,
}

pub struct Links {
    settings: Mutex<Settings>,
    state: watch::Sender<State>,
    pub ears: Arc<Ears>,
    controllers: Arc<Slots>,
    raw: Arc<Slots>,
    sound: Arc<Slots>,
    listening: Mutex<Listening>,
    /// Those that wait for programs, and all that came.
    tasks: Mutex<[Option<JoinHandle<()>>; 2]>,
    token: Mutex<String>,
    token_file: PathBuf,
    /// Everything that goes on without end stops when this changes.
    streams: watch::Sender<u32>,
}

/// Where the two protocols ended up, or why they couldn't start.
#[derive(Default)]
struct Listening {
    control: Option<Result<SocketAddr, String>>,
    raw: Option<Result<SocketAddr, String>>,
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// A program was faster. The page has to take over what that one did.
    Outdated,
    NothingChosen,
    /// In words for the owner.
    Impossible(String),
}

impl Links {
    pub fn open(settings: Settings, data: &Path) -> anyhow::Result<Self> {
        let token_file = data.join("sound-token");
        let token = if settings.sound { open_token(&token_file)? } else { String::new() };
        Ok(Self {
            settings: Mutex::new(settings),
            state: watch::Sender::default(),
            ears: Arc::default(),
            controllers: Slots::new(CONTROLLERS, CONTROLLERS / 2),
            raw: Slots::new(RAW_CLIENTS, RAW_CLIENTS),
            sound: Slots::new(SOUND_CLIENTS, SOUND_CLIENTS),
            listening: Mutex::default(),
            tasks: Mutex::default(),
            token: Mutex::new(token),
            token_file,
            streams: watch::Sender::default(),
        })
    }

    pub fn settings(&self) -> Settings {
        *lock(&self.settings)
    }

    /// Whether choosing a receiver has any use.
    pub fn wants_receiver(&self) -> bool {
        let settings = self.settings();
        settings.control.is_some() || settings.sound
    }

    /// Offer the sound or stop it. The address it has stays for the next time.
    fn offer_sound(&self, on: bool) -> anyhow::Result<()> {
        *lock(&self.token) = if on { open_token(&self.token_file)? } else { String::new() };
        if !on {
            self.end_streams();
        }
        Ok(())
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<State> {
        self.state.subscribe()
    }

    /// The page chose this receiver, or changed the one it chose. `near` are the
    /// radios whoever did it listens to.
    pub fn choose(&self, id: &str, spec: RxSpec, seen: u64, near: &[RadioNumber]) -> Result<(), Refused> {
        let good = (8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !good || !self.wants_receiver() {
            return Err(Refused::Impossible("That receiver can't be controlled.".into()));
        }
        let ears = self.ears.from(near);
        let mut tried = ears.iter().map(|e| check(&spec, &e.bands.now()).map(|()| e.number));
        let first = tried.next().unwrap_or(Err("No radio is on.".into()));
        let radio = first.or_else(|why| tried.find_map(Result::ok).ok_or(why)).map_err(Refused::Impossible)?;
        let mut result = Ok(());
        self.state.send_if_modified(|state| {
            let same = state.chosen.as_ref().filter(|c| c.id == id);
            if same.is_some() && seen < state.steered {
                result = Err(Refused::Outdated);
                return false;
            }
            let data = same.is_some_and(|c| c.data && c.spec.mode == spec.mode);
            let new = Some(Chosen { id: id.into(), spec, data, radio });
            let changed = state.chosen != new;
            state.chosen = new;
            changed
        });
        result
    }

    pub fn release(&self, id: &str) {
        self.state.send_if_modified(|state| state.chosen.take_if(|c| c.id == id).is_some());
    }

    /// A program wants something else. The band stays where it is.
    fn steer(&self, change: impl FnOnce(&mut Chosen)) -> Result<(), Refused> {
        let mut result = Err(Refused::NothingChosen);
        self.state.send_if_modified(|state| {
            let Some(mut new) = state.chosen.clone() else { return false };
            // Another one, if its own was turned off or started again.
            let Some(ear) = self.ear_of(&new) else { return false };
            new.radio = ear.number;
            change(&mut new);
            result = check(&new.spec, &ear.bands.now()).map_err(Refused::Impossible);
            if result.is_err() || state.chosen.as_ref() == Some(&new) {
                return false;
            }
            state.steered += u64::from(state.chosen.as_ref().is_some_and(|c| c.spec != new.spec));
            state.chosen = Some(new);
            true
        });
        result
    }

    fn ear_of(&self, chosen: &Chosen) -> Option<Ear> {
        let own = self.ears.from(&[chosen.radio]).into_iter().next().filter(|e| e.number == chosen.radio);
        own.or_else(|| self.ears.best(Some(chosen.spec.freq_hz), None))
    }

    fn token_is(&self, given: &str) -> bool {
        let token = lock(&self.token);
        !token.is_empty() && bool::from(subtle::ConstantTimeEq::ct_eq(given.as_bytes(), token.as_bytes()))
    }

    /// Nobody who has the old one hears anything from now on.
    pub fn renew_token(&self) -> anyhow::Result<()> {
        let mut token = lock(&self.token);
        *token = write_token(&self.token_file)?;
        drop(token);
        self.end_streams();
        Ok(())
    }

    /// Sound and news that would otherwise go on for ever.
    pub fn end_streams(&self) {
        self.streams.send_modify(|turn| *turn = turn.wrapping_add(1));
    }

    /// Returns when the port is free again.
    async fn stop(&self, which: usize) {
        let task = lock(&self.tasks)[which].take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }

    fn sound_slot(&self) -> Option<Slot> {
        self.sound.take(Who::Server).ok()
    }

    pub fn control_at(&self) -> Option<SocketAddr> {
        lock(&self.listening).control.as_ref().and_then(|r| r.as_ref().ok().copied())
    }

    pub fn raw_at(&self) -> Option<SocketAddr> {
        lock(&self.listening).raw.as_ref().and_then(|r| r.as_ref().ok().copied())
    }
}

/// Open the ports the owner wants. A port that is taken is reported, and does not
/// keep the station from starting.
pub async fn listen(hub: &Arc<Hub>) {
    let settings = hub.links.settings();
    control(hub, settings.control).await;
    raw(hub, settings.raw).await;
}

/// The owner wants something else now. Programs on what is switched off or moved are cut off.
pub async fn change(hub: &Arc<Hub>, new: Settings) -> anyhow::Result<()> {
    let links = &hub.links;
    let old = links.settings();
    if new.sound != old.sound {
        links.offer_sound(new.sound)?;
    }
    *lock(&links.settings) = new;
    if new.control != old.control {
        control(hub, new.control).await;
    }
    if new.raw != old.raw {
        raw(hub, new.raw).await;
    }
    if !links.wants_receiver() {
        links.state.send_if_modified(|state| state.chosen.take().is_some());
    }
    Ok(())
}

async fn control(hub: &Arc<Hub>, at: Option<SocketAddr>) {
    let links = &hub.links;
    links.stop(0).await;
    let socket = open(at, "control by other programs").await;
    lock(&links.listening).control = socket.as_ref().map(|s| s.as_ref().map(|(_, at)| *at).map_err(String::clone));
    if let Some(Ok((socket, _))) = socket {
        let hub = hub.clone();
        let serve = move |stream| rigctl::serve(stream, hub.clone());
        lock(&links.tasks)[0] = Some(tokio::spawn(net::accept(socket, links.controllers.clone(), serve)));
    }
}

async fn raw(hub: &Arc<Hub>, at: Option<SocketAddr>) {
    let links = &hub.links;
    links.stop(1).await;
    let socket = open(at, "the raw signal").await;
    lock(&links.listening).raw = socket.as_ref().map(|s| s.as_ref().map(|(_, at)| *at).map_err(String::clone));
    if let Some(Ok((socket, _))) = socket {
        let hub = hub.clone();
        let serve = move |stream| raw::serve(stream, hub.clone());
        lock(&links.tasks)[1] = Some(tokio::spawn(net::accept(socket, links.raw.clone(), serve)));
    }
}

/// Nothing if it is off.
async fn open(at: Option<SocketAddr>, what: &str) -> Option<Result<(TcpListener, SocketAddr), String>> {
    Some(bind(at?, what).await)
}

async fn bind(at: SocketAddr, what: &str) -> Result<(TcpListener, SocketAddr), String> {
    let opened = async {
        let socket = TcpListener::bind(at).await?;
        let at = socket.local_addr()?;
        Ok::<_, std::io::Error>((socket, at))
    };
    let (socket, at) = opened.await.map_err(|e| {
        tracing::error!("cannot offer {what} on {at}: {e}");
        e.to_string()
    })?;
    tracing::info!("offering {what} on {at}");
    if !at.ip().is_loopback() {
        tracing::warn!("{what} on {at} has no password: everyone on that network can use it");
    }
    Ok((socket, at))
}

fn open_token(file: &Path) -> anyhow::Result<String> {
    match fs::read_to_string(file) {
        Ok(token) if token.trim().len() >= 32 => Ok(token.trim().into()),
        Ok(_) => write_token(file),
        Err(e) if e.kind() == ErrorKind::NotFound => write_token(file),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", file.display())),
    }
}

fn write_token(file: &Path) -> anyhow::Result<String> {
    let (token, new) = (secret()?, file.with_extension("new"));
    let _ = fs::remove_file(&new);
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    writeln!(out, "{token}")?;
    out.sync_all()?;
    fs::rename(&new, file).with_context(|| format!("cannot write {}", file.display()))?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Mode;
    use ears::tests::ear;
    use std::os::unix::fs::PermissionsExt;

    const HERE: f64 = 7_100_000.0;

    fn links(data: &Path) -> Links {
        let settings = Settings { sound: true, ..Settings::default() };
        let links = Links::open(settings, data).expect("opens");
        links.ears.set(vec![ear(1, HERE), ear(2, 3.7e6), ear(3, HERE)]);
        links
    }

    #[test]
    fn the_page_and_a_program_take_turns() {
        let dir = tempfile::tempdir().expect("a folder");
        let links = links(dir.path());
        let spec = RxSpec::new(HERE, Mode::Usb);
        assert_eq!(links.steer(|_| {}), Err(Refused::NothingChosen));
        links.choose("receiver-1", spec, 0, &[]).expect("chosen");
        links.steer(|c| c.spec.freq_hz = HERE + 1000.0).expect("moves");
        assert_eq!(links.state().steered, 1);
        // Sent before the page heard of it.
        assert_eq!(links.choose("receiver-1", spec, 0, &[]), Err(Refused::Outdated));
        assert_eq!(links.state().chosen.expect("kept").spec.freq_hz, HERE + 1000.0);
        links.choose("receiver-1", spec, 1, &[]).expect("knows it now");
        // Another receiver starts afresh, and only its own page can let go of it.
        links.choose("receiver-2", spec, 0, &[]).expect("chosen");
        links.release("receiver-1");
        assert_eq!(links.state().chosen.expect("kept").id, "receiver-2");
        links.release("receiver-2");
        assert_eq!(links.state().chosen, None);
    }

    #[test]
    fn nothing_leaves_the_band() {
        let dir = tempfile::tempdir().expect("a folder");
        let links = links(dir.path());
        links.choose("receiver-1", RxSpec::new(HERE, Mode::Usb), 0, &[]).expect("chosen");
        for hz in [14e6, 0.0, -1.0, f64::NAN, f64::INFINITY, HERE + 47_000.0] {
            assert!(matches!(links.steer(|c| c.spec.freq_hz = hz), Err(Refused::Impossible(_))), "{hz}");
        }
        assert_eq!(links.state().steered, 0);
        for id in ["", "short", "<script>alert(1)</script>", &"x".repeat(41)] {
            assert!(links.choose(id, RxSpec::new(HERE, Mode::Usb), 9, &[]).is_err(), "{id}");
        }
    }

    #[test]
    fn a_receiver_stays_with_its_radio() {
        let dir = tempfile::tempdir().expect("a folder");
        let links = links(dir.path());
        let radio = || links.state().chosen.expect("chosen").radio;
        let choose = |hz, near: &[RadioNumber]| links.choose("receiver-1", RxSpec::new(hz, Mode::Usb), 0, near);
        choose(HERE, &[3]).expect("the one its owner listens to");
        assert_eq!(radio(), 3);
        choose(3.7e6, &[3]).expect("on another radio");
        assert_eq!(radio(), 2);
        // A program can't take it to the band of another radio.
        assert!(links.steer(|c| c.spec.freq_hz = HERE).is_err());
        links.steer(|c| c.spec.freq_hz = 3.71e6).expect("moves");
        // Its radio was started again, and then turned off.
        links.ears.set(vec![ear(1, HERE), ear(4, 3.7e6)]);
        links.steer(|c| c.spec.freq_hz = 3.72e6).expect("moves");
        assert_eq!(radio(), 4);
        links.ears.set(vec![ear(1, HERE)]);
        assert!(links.steer(|c| c.spec.freq_hz = 3.73e6).is_err());
        links.ears.set(vec![]);
        assert_eq!(links.steer(|_| {}), Err(Refused::NothingChosen));
        assert!(choose(HERE, &[]).is_err());
    }

    #[test]
    fn the_token_is_private_stays_and_can_be_renewed() {
        let dir = tempfile::tempdir().expect("a folder");
        let (links, file) = (links(dir.path()), dir.path().join("sound-token"));
        assert_eq!(fs::metadata(&file).expect("kept").permissions().mode() & 0o777, 0o600);
        let first = fs::read_to_string(&file).expect("kept").trim().to_owned();
        assert!(links.token_is(&first) && !links.token_is("") && !links.token_is(&first[1..]));
        assert!(self::links(dir.path()).token_is(&first), "after a restart");
        links.renew_token().expect("renewed");
        assert!(!links.token_is(&first));
        let off = Links { token: Mutex::default(), ..links };
        assert!(!off.token_is(""), "switched off");
    }
}
