//! Accepting connections, no more than can be served. Browsers behind a slow
//! line get time; someone who opens connections and says nothing does not.

use crate::{
    address::is_near,
    http,
    hub::Hub,
    limits::{Slots, Who},
    lock, session,
};
use axum::{Extension, extract::ConnectInfo};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use socket2::SockRef;
use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::watch,
    time::{Instant, sleep, sleep_until},
};

/// Time for a request's first lines, and between two requests.
const HEADER_TIME: Duration = Duration::from_secs(10);
/// Longest life of a connection that is not a websocket. Browsers open another.
/// Answers without an end ask for more; see [`Stay`].
const LONGEST: Duration = Duration::from_secs(120);
/// Connections that are not websockets; those have limits of their own.
const PLAIN: usize = 1000;
const PLAIN_PER_ADDRESS: usize = 48;
/// The same for an address of this computer or of a network at home. That may be a proxy the
/// owner hasn't listed yet, and it asks for every file of the page at once, about 140.
const PLAIN_PER_NEAR_ADDRESS: usize = 250;
/// Behind a proxy. A browser may ask for every file of the page at once there, and
/// several people may share an address.
const REQUESTS_PER_ADDRESS: usize = 120;
/// What one address may have at once, when there is room for so many connections in all.
#[derive(Debug, PartialEq, Eq)]
struct Most {
    /// Connections of an address on the internet, and of one nearby.
    far: usize,
    near: usize,
    requests: usize,
}

impl Most {
    /// Nobody gets more than half of the room, however few open files there are. Through a proxy that
    /// isn't listed everybody has one address. So its requests can't fill its connections, or any
    /// stranger could keep the owner out.
    fn of(room: usize) -> Self {
        let near = PLAIN_PER_NEAR_ADDRESS.min(room / 2);
        Self { far: PLAIN_PER_ADDRESS.min(room / 2), near, requests: REQUESTS_PER_ADDRESS.min(near * 3 / 4) }
    }
}

/// Open files wanted besides connections: decoder programs, settings, pages.
const OTHER_FILES: usize = 300;
const WANTED_FILES: u64 = 16_384;
/// Bytes the system may hold for a websocket before they are on their way. Left
/// alone it takes megabytes, which on a slow line is half a minute of sound. What
/// is on its way doesn't count, so this takes nothing from someone far away.
const HELD: u32 = 16 << 10;

/// How long the server puts up with those who take a place and do nothing with it.
#[derive(Clone, Copy)]
pub struct Patience {
    /// The longest life of a connection that is not a websocket.
    pub plain: Duration,
    /// A websocket that says nothing and answers nothing.
    pub silence: Duration,
    /// One that doesn't take a single message.
    pub send: Duration,
    /// Back in time without doing anything, with a receiver that plays and without one.
    pub past_playing: Duration,
    pub past_silent: Duration,
}

/// Set only by tests, before they start a server, because nobody waits minutes for them.
pub static HURRY: OnceLock<Patience> = OnceLock::new();

pub(crate) fn patience() -> Patience {
    HURRY.get().copied().unwrap_or(Patience {
        plain: LONGEST,
        silence: session::SILENCE,
        send: session::SEND_TIME,
        past_playing: session::IDLE_IN_THE_PAST,
        past_silent: session::SILENT_IN_THE_PAST,
    })
}

/// Lets an answer that goes on for ever, such as live sound, keep its connection for as
/// long as the other end takes what it gets.
#[derive(Clone)]
pub struct Stay(Arc<Mutex<Instant>>);

impl Stay {
    const LONGER: Duration = Duration::from_secs(30);

    /// Call this with every piece.
    pub fn longer(&self) {
        let mut until = lock(&self.0);
        *until = (*until).max(Instant::now() + Self::LONGER);
    }

    async fn over(&self) {
        loop {
            let until = *lock(&self.0);
            if until <= Instant::now() {
                return;
            }
            sleep_until(until).await;
        }
    }
}

/// Makes the system pass on what is written to this connection instead of
/// collecting it. For websockets; files travel better without.
#[derive(Clone, Default)]
pub struct Prompt(Arc<AtomicBool>);

impl Prompt {
    pub fn on(&self) {
        self.0.store(true, Relaxed);
    }
}

/// A connection that heeds its [`Prompt`].
struct Connection {
    stream: TcpStream,
    prompt: Prompt,
    done: bool,
}

impl Connection {
    fn stream(self: Pin<&mut Self>) -> Pin<&mut TcpStream> {
        let me = self.get_mut();
        if !me.done && me.prompt.0.load(Relaxed) {
            me.done = true;
            let socket = SockRef::from(&me.stream);
            if let Err(e) = socket.set_tcp_notsent_lowat(HELD).and_then(|()| socket.set_tcp_nodelay(true)) {
                tracing::warn!("cannot keep a connection prompt: {e}");
            }
        }
        Pin::new(&mut me.stream)
    }
}

impl AsyncRead for Connection {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.stream().poll_read(cx, buf)
    }
}

impl AsyncWrite for Connection {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.stream().poll_write(cx, buf)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.stream().poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.stream().poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.stream().poll_shutdown(cx)
    }
}

/// Serve until `stop`, then say goodbye to everyone.
pub async fn serve(socket: TcpListener, hub: Arc<Hub>, stop: impl Future<Output = ()>) {
    if let Ok(at) = socket.local_addr() {
        hub.check.listens_at(at);
    }
    let plain = plain_connections(hub.config.limits.listeners);
    let most = Most::of(plain);
    let room = Slots::new(plain, most.far);
    let app = http::router(hub.clone(), Slots::new(plain, most.requests));
    let (leave, leaving) = watch::channel(());
    tokio::pin!(stop);
    loop {
        let (stream, peer) = tokio::select! {
            () = &mut stop => break,
            accepted = socket.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    // Such as no more open files. Trying at once would only spin.
                    tracing::warn!("cannot accept a connection: {e}");
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let trusted = hub.options().trusted_proxies.iter().any(|t| t.to_canonical() == peer.ip().to_canonical());
        let who = if trusted { Who::Server } else { Who::Visitor(peer.ip().to_canonical()) };
        // Hanging up is the cheapest answer.
        let share = if is_near(peer.ip()) { most.near } else { most.far };
        let Ok(slot) = room.take_of(who, share) else { continue };
        let stay = Stay(Arc::new(Mutex::new(Instant::now() + patience().plain)));
        let prompt = Prompt::default();
        let known = app
            .clone()
            .layer(Extension(ConnectInfo::<SocketAddr>(peer)))
            .layer(Extension(stay.clone()))
            .layer(Extension(prompt.clone()));
        let service = TowerToHyperService::new(known);
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(HEADER_TIME)
            .serve_connection(TokioIo::new(Connection { stream, prompt, done: false }), service)
            .with_upgrades();
        let mut leaving = leaving.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let mut connection = std::pin::pin!(connection);
            // Ends early for a websocket, which goes on by itself. Errors are
            // the visitor's doing and nothing to act on.
            tokio::select! {
                _ = connection.as_mut() => return,
                () = stay.over() => return,
                _ = leaving.changed() => connection.as_mut().graceful_shutdown(),
            }
            let _ = connection.await;
        });
    }

    tracing::info!("stopping");
    drop(socket);
    hub.say_goodbye();
    hub.links.end_streams();
    let _ = leave.send(());
    // Let the last answers and goodbyes arrive, but not hold up the end.
    for _ in 0..30 {
        if hub.listeners() == 0 && room.used() == 0 {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// How many fit into the open files this process may have, after asking for more.
fn plain_connections(listeners: usize) -> usize {
    let now = getrlimit(Resource::Nofile);
    let wanted = now.maximum.unwrap_or(WANTED_FILES).min(WANTED_FILES);
    if now.current.is_some_and(|c| c < wanted) {
        let more = Rlimit { current: Some(wanted), maximum: now.maximum };
        if let Err(e) = setrlimit(Resource::Nofile, more) {
            tracing::warn!("cannot raise the limit on open files: {e}");
        }
    }
    let files = getrlimit(Resource::Nofile).current.map_or(usize::MAX, |c| c as usize);
    let fit = files.saturating_sub(listeners + OTHER_FILES).clamp(PLAIN_PER_ADDRESS, PLAIN);
    if fit < PLAIN {
        tracing::warn!("only {files} open files are allowed, so at most {fit} visitors can load the page at once");
    }
    fit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn no_address_can_have_all_the_room_however_little_there_is() {
        let held = |room: usize, most: usize, ip: &str| {
            let (slots, ip) = (Slots::new(room, most), ip.parse::<IpAddr>().expect("an address"));
            let held: Vec<_> = (0..2 * room).map_while(|_| slots.take(Who::Visitor(ip)).ok()).collect();
            held.len()
        };
        for room in PLAIN_PER_ADDRESS..=PLAIN {
            let most = Most::of(room);
            for (ip, share) in [("192.168.1.2", most.near), ("fd00::1", most.near), ("203.0.113.1", most.far)] {
                let connections = held(room, share, ip);
                assert!(connections >= 24 && connections <= room / 2, "{room} {ip}: {connections}");
                let requests = held(room, most.requests, ip);
                assert!(requests >= 18 && requests <= room / 2, "{room} {ip}: {requests}");
            }
            assert!(most.requests < most.near, "{room}: the owner comes through the same proxy");
        }
        assert_eq!(Most::of(PLAIN), Most { far: 48, near: 250, requests: 120 }, "the usual");
    }
}
