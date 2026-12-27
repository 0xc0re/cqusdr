//! Those who take a place and do nothing with it lose it. The real times are minutes, so
//! this program sets its own, for all its tests: the others keep the usual ones.

use cq_proto::{ClientMsg, Mode, PROTOCOL_VERSION, RxSpec, ServerMsg};
use cq_server::{
    config::Config,
    hub::Hub,
    parts::stand_in::{self, SimRadio},
    serving::{self, Patience},
};
use futures_util::{SinkExt, StreamExt};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpSocket, TcpStream},
    time::{Instant, sleep, timeout, timeout_at},
};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const ONE: f64 = 1_000_000.0;
const PLAIN: Duration = Duration::from_secs(2);
const SILENCE: Duration = Duration::from_secs(4);
const SEND: Duration = Duration::from_secs(2);
const PAST_PLAYING: Duration = Duration::from_secs(5);
const PAST_SILENT: Duration = Duration::from_secs(2);
/// Until something is noticed on a busy machine.
const SOON: Duration = Duration::from_secs(10);

const SETTINGS: &str = r#"
station = "Test"
trusted_proxies = []
origins = []
[limits]
listeners = 20
listeners_per_address = 5
receivers = 4
owner_receivers = 6
receivers_total = 50
receivers_per_address = 9
messages_per_second = 40
playheads = 2
playheads_per_address = 2
decoders = 4
[[bands]]
id = "one"
name = "Band one"
low_hz = 950000.0
high_hz = 1050000.0
center_hz = 1000000.0
rate = 96000
segments = []
"#;

type Socket = WebSocketStream<TcpStream>;

struct Server {
    at: SocketAddr,
    hub: Arc<Hub>,
    _data: tempfile::TempDir,
}

impl Server {
    async fn start() -> Self {
        let (past_playing, past_silent) = (PAST_PLAYING, PAST_SILENT);
        serving::HURRY.get_or_init(|| Patience {
            plain: PLAIN,
            silence: SILENCE,
            send: SEND,
            past_playing,
            past_silent,
        });
        let data = tempfile::tempdir().expect("a folder");
        let radio = SimRadio::tones(ONE, 96_000, &[1000.0], Duration::from_secs(60));
        let hub = Hub::start(Config::parse(SETTINGS).expect("settings"), stand_in::parts(radio), data.path());
        let hub = hub.expect("hub");
        let socket = TcpListener::bind("127.0.0.1:0").await.expect("socket");
        let at = socket.local_addr().expect("address");
        tokio::spawn(serving::serve(socket, hub.clone(), std::future::pending()));
        Self { at, hub, _data: data }
    }

    /// Somebody who has been let in, and can hold `room` bytes that they haven't read.
    async fn listener(&self, room: Option<u32>) -> Socket {
        let socket = TcpSocket::new_v4().expect("socket");
        if let Some(room) = room {
            socket.set_recv_buffer_size(room).expect("set");
        }
        let stream = socket.connect(self.at).await.expect("connects");
        let mut request = format!("ws://{}/ws", self.at).into_client_request().expect("a request");
        request.headers_mut().insert("origin", format!("http://{}", self.at).parse().expect("a header"));
        let (mut socket, _) = client_async(request, stream).await.expect("a websocket");
        send(&mut socket, ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
        wait(&mut socket, SOON, |m| matches!(m, ServerMsg::Welcome { .. })).await.expect("welcomed");
        socket
    }

    /// How long until this many listeners are left.
    async fn left(&self, listeners: u32) -> Duration {
        let began = Instant::now();
        while self.hub.listeners() != listeners {
            assert!(began.elapsed() < SILENCE + SOON, "{} are still there", self.hub.listeners());
            sleep(Duration::from_millis(20)).await;
        }
        began.elapsed()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.hub.stop_engine();
    }
}

async fn send(socket: &mut Socket, message: ClientMsg) {
    socket.send(Message::text(serde_json::to_string(&message).expect("json"))).await.expect("sends");
}

/// Reads, and so answers the server's questions, until this comes.
async fn wait(socket: &mut Socket, longest: Duration, wanted: impl Fn(&ServerMsg) -> bool) -> Option<ServerMsg> {
    let until = Instant::now() + longest;
    while let Ok(got) = timeout_at(until, socket.next()).await {
        if let Message::Text(text) = got.expect("still connected").expect("still connected") {
            let message = serde_json::from_str(&text).expect("a message");
            if wanted(&message) {
                return Some(message);
            }
        }
    }
    None
}

#[tokio::test]
async fn a_plain_connection_ends_however_busy_it_is() {
    let server = Server::start().await;
    let mut socket = TcpStream::connect(server.at).await.expect("connects");
    let began = Instant::now();
    let mut reply = [0; 4096];
    // Never slow enough for the limits on single requests.
    let ended = async {
        loop {
            if socket.write_all(b"GET /robots.txt HTTP/1.1\r\nHost: x\r\n\r\n").await.is_err() {
                return;
            }
            if !matches!(socket.read(&mut reply).await, Ok(1..)) {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(PLAIN + SOON, ended).await.expect("it goes on for ever");
    assert!(began.elapsed() > PLAIN - Duration::from_millis(200), "ended after {:?}", began.elapsed());
}

#[tokio::test]
async fn who_answers_nothing_is_gone_and_who_only_listens_is_not() {
    let server = Server::start().await;
    let (_dead, mut quiet) = (server.listener(None).await, server.listener(None).await);
    assert_eq!(server.hub.listeners(), 2);
    let reads = wait(&mut quiet, SILENCE * 3, |_| false);
    let (nothing, took) = tokio::join!(reads, server.left(1));
    assert!(nothing.is_none() && took > SILENCE - Duration::from_secs(1), "gone after {took:?}");
    assert_eq!(server.hub.listeners(), 1, "the one who reads is still there");
}

#[tokio::test]
async fn who_talks_but_takes_nothing_is_gone() {
    let server = Server::start().await;
    let mut deaf = server.listener(Some(4096)).await;
    for id in 0..4 {
        send(&mut deaf, ClientMsg::Open { id, spec: RxSpec::new(ONE + f64::from(id), Mode::Usb), decoder: None }).await;
    }
    let (mut says, _hears) = deaf.split();
    // So it isn't silence that ends it.
    let talks = async {
        let view = ClientMsg::View { low_hz: ONE - 1000.0, high_hz: ONE + 1000.0, columns: 4096 };
        let view = serde_json::to_string(&view).expect("json");
        while says.send(Message::text(view.as_str())).await.is_ok() {
            sleep(Duration::from_millis(200)).await;
        }
        std::future::pending().await
    };
    tokio::select! {
        () = talks => {}
        _ = server.left(0) => {}
    }
}

#[tokio::test]
async fn who_forgets_that_they_are_back_in_time_goes_to_live() {
    let server = Server::start().await;
    let (mut plays, mut silent) = (server.listener(None).await, server.listener(None).await);
    send(&mut plays, ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    sleep(Duration::from_secs(2)).await;
    let back = async |socket: &mut Socket| {
        send(socket, ClientMsg::Seek { seconds_ago: 1.0 }).await;
        let is_past = |m: &ServerMsg| matches!(m, ServerMsg::Playhead { live: false, .. });
        wait(socket, SOON, is_past).await.expect("in the past");
        let began = Instant::now();
        wait(socket, PAST_PLAYING + SOON, |m| matches!(m, ServerMsg::Playhead { live: true, .. })).await.expect("live");
        let told = |m: &ServerMsg| matches!(m, ServerMsg::Error { message, .. } if message.contains("back in time"));
        wait(socket, SOON, told).await.expect("told why");
        began.elapsed()
    };
    let (played, was_silent) = tokio::join!(back(&mut plays), back(&mut silent));
    assert!(was_silent > PAST_SILENT - Duration::from_millis(200), "after {was_silent:?}");
    assert!(played > PAST_PLAYING - Duration::from_millis(200), "after {played:?}");
    assert!(was_silent < played, "sooner where nothing plays: {was_silent:?} and {played:?}");
}
