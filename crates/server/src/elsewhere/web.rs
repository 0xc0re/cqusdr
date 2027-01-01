//! The owner's list on the settings page, at `/api/elsewhere`. Only for the owner, except that
//! visitors get the places that are shared with them, see [`super::guests`].
//!
//! `GET` gives `{"revision", "most", "most_at_once", "there", "places": [{"id", "name",
//! "kind", "host", "port", "secure"}]}`. `kind` is `openwebrx` or `kiwisdr`, and `secure`,
//! for https, is left out if it is false. `most` is how many the list can hold, [`super::list::MOST`],
//! and `most_at_once` how many of them one receiver can be heard from,
//! [`super::MOST_AT_ONCE`]. `there` says whether this station could connect to any. `PUT` takes
//! `{"revision", "places"}` and answers like `GET`. In it a new place has an empty `id` or
//! none, `host` may be a whole address as a browser shows it, and without a `port` it is
//! the usual one, 8073 or for https 443.
//! Both answers also have `bands`, by the id of a place, and only for those of which something
//! is known: `hears` is null or everything the place can be set to, as `[from, to]` in Hz, and
//! `seen` is null or what it received when we were last there, `{"low_hz", "high_hz",
//! "ago_s"}`. `taken` says that it is in use, left alone now or never to be used. See [`super::bands`].
//!
//! If somebody else changed the list meanwhile, that is a 409, and a mistake is a 422 in
//! words for the owner. Neither connects to anything, except `GET` with `?choosing`: the owner
//! is about to choose, so places of which it isn't known what they can hear are asked. That
//! doesn't hold up the answer. `asking` says that more may be known in a few seconds.

use super::{
    Elsewhere, Kept, MOST_AT_ONCE,
    bands::{self, Known},
    guests,
    list::{List, MOST, Place},
};
use crate::{
    hub::{Hub, NotSaved},
    lock, settings,
};
use axum::{
    Json,
    extract::{RawQuery, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// Far more than a full list needs.
const LARGEST: usize = 16 * 1024;
const CHOOSING: &str = "choosing";

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    revision: u64,
    #[cfg_attr(test, ts(as = "Vec<super::list::Written>"))]
    places: Vec<Place>,
}

pub async fn show(State(hub): State<Arc<Hub>>, RawQuery(query): RawQuery, headers: HeaderMap) -> Response {
    let is_owner = match may_use(&hub, &headers) {
        Ok(is_owner) => is_owner,
        Err(no) => return no.into_response(),
    };
    let mut kept = hub.elsewhere.kept();
    if !is_owner {
        kept.list = hub.elsewhere.guests.list(&kept.list);
    }
    if query.as_deref() == Some(CHOOSING)
        && hub.elsewhere.is_there()
        && let Some(registry) = hub.elsewhere.registry()
    {
        registry.look(&kept.list.places);
    }
    describe(&hub, &kept, if is_owner { MOST_AT_ONCE } else { guests::MOST_AT_ONCE })
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, LARGEST).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Change { revision, places }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = settings::aside(&hub, move |hub| hub.elsewhere.change(&hub.data, revision, List { places })).await;
    settings::answer(done).unwrap_or_else(|kept| describe(&hub, &kept, MOST_AT_ONCE))
}

/// Whether they are the owner, or else a visitor whom the owner lets do this.
pub(super) fn may_use(hub: &Hub, headers: &HeaderMap) -> Result<bool, settings::No> {
    match settings::owner(hub, headers) {
        Ok(()) => Ok(true),
        Err(_) if hub.elsewhere.guests.is_open() => Ok(false),
        Err(no) => Err(no),
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereAnswer"))]
pub(crate) struct Answer<'a> {
    revision: u64,
    /// As many places as the list can hold.
    most: usize,
    /// As many as one receiver can be heard from at once.
    most_at_once: usize,
    /// Whether this station could connect to any.
    there: bool,
    places: &'a [Place],
    /// What is known of some of them, by their id.
    bands: BTreeMap<&'a str, About>,
    /// One of them is being asked right now.
    asking: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereAbout"))]
struct About {
    /// From and to of everything it can be set to. Null if it isn't known.
    #[cfg_attr(test, ts(as = "Option<Vec<(cq_proto::types::Hz, cq_proto::types::Hz)>>"))]
    hears: Option<Vec<bands::Span>>,
    seen: Option<Seen>,
    /// It is in use, left alone now, or never to be used.
    taken: bool,
}

/// What it received when we were last there.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereSeen"))]
struct Seen {
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    low_hz: f64,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    high_hz: f64,
    ago_s: u64,
}

fn describe(hub: &Hub, kept: &Kept, most_at_once: usize) -> Response {
    let (mut about, mut asking) = (BTreeMap::new(), false);
    for place in &kept.list.places {
        let Some(registry) = hub.elsewhere.registry() else { break };
        let key = bands::key(place);
        asking |= registry.bands.is_asking(&key);
        let known = registry.bands.known(&key);
        let taken = registry.is_taken(&place.host);
        if taken || known != Known::default() {
            let seen = known.seen.map(|((low_hz, high_hz), ago)| Seen { low_hz, high_hz, ago_s: ago.as_secs() });
            about.insert(&*place.id, About { hears: known.hears, seen, taken });
        }
    }
    let all = Answer {
        revision: kept.revision,
        most: MOST,
        most_at_once,
        there: hub.elsewhere.is_there(),
        places: &kept.list.places,
        bands: about,
        asking,
    };
    Json(all).into_response()
}

impl Elsewhere {
    /// Keep the owner's new list and use it from now on. Waits for the disk.
    fn change(&self, data: &Path, revision: u64, mut list: List) -> Result<Kept, NotSaved> {
        let before = self.kept().list.places.len();
        list.check_after(before).map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        let _changing = lock(&self.changing);
        if self.kept().revision != revision {
            return Err(NotSaved::Outdated);
        }
        list.save(data).map_err(|e| {
            tracing::error!("cannot keep the receivers elsewhere: {e:#}");
            NotSaved::Failed
        })?;
        let kept = Kept { list, revision: revision + 1 };
        *lock(&self.kept) = kept.clone();
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        elsewhere::{
            End, Event, Refusal, Remotes, Tuning,
            list::FILE,
            never,
            owrx::{
                OpenWebRx,
                made_up::{Door, Plan, Site},
            },
        },
        files::tests::others_go_on,
        parts::{
            Parts,
            stand_in::{self, SimRadio},
        },
    };
    use axum::body::{Body, to_bytes};
    use cq_proto::Mode;
    use serde_json::{Value, json};
    use std::{fs, time::Duration};
    use tokio::runtime::Handle;

    struct Station {
        hub: Arc<Hub>,
        data: tempfile::TempDir,
        owner: String,
    }

    impl Drop for Station {
        fn drop(&mut self) {
            self.hub.stop_engine();
        }
    }

    fn hub(data: &Path) -> anyhow::Result<Arc<Hub>> {
        hub_with(data, None)
    }

    fn hub_with(data: &Path, elsewhere: Option<Arc<dyn Remotes>>) -> anyhow::Result<Arc<Hub>> {
        let radio = SimRadio::tones(1e6, 96_000, &[1000.0], Duration::from_secs(1));
        Hub::start(
            Config::parse(include_str!("../default-config.toml"))?,
            Parts { elsewhere, ..stand_in::parts(radio) },
            data,
        )
    }

    impl Station {
        fn start() -> Self {
            Self::with(None)
        }

        fn with(elsewhere: Option<Arc<dyn Remotes>>) -> Self {
            let data = tempfile::tempdir().expect("a folder");
            let hub = hub_with(data.path(), elsewhere).expect("starts");
            let key = fs::read_to_string(data.path().join("owner-key")).expect("a key");
            let owner = hub.auth.sign_in(&key).expect("signed in");
            Self { hub, data, owner }
        }

        async fn add(&self, name: &str, rank: &str, key: &str) -> String {
            let person = json!({ "do": "add", "name": name, "rank": rank, "key": key });
            let person = serde_json::from_value(person).expect("a person");
            self.hub.auth.change_people(&self.owner, person).expect("added");
            let session = self.hub.auth.sign_in_as(name, key).await;
            session.ok().flatten().expect("signed in")
        }

        async fn get(&self, session: &str) -> (u16, Value) {
            self.ask(session, None).await
        }

        async fn ask(&self, session: &str, query: Option<&str>) -> (u16, Value) {
            let headers = HeaderMap::from_iter([("cookie".parse().expect("a name"), cookie(session))]);
            read(show(State(self.hub.clone()), RawQuery(query.map(Into::into)), headers).await).await
        }

        async fn put(&self, session: &str, origin: &str, body: &str) -> (u16, Value) {
            let request = Request::put("/api/elsewhere")
                .header("host", "station.example")
                .header("origin", origin)
                .header("cookie", cookie(session));
            let request = request.body(Body::from(body.to_owned())).expect("a request");
            read(change(State(self.hub.clone()), request).await).await
        }

        async fn save(&self, revision: &Value, places: Value) -> (u16, Value) {
            let body = json!({ "revision": revision, "places": places }).to_string();
            self.put(&self.owner, HERE, &body).await
        }

        fn file(&self) -> Option<String> {
            fs::read_to_string(self.data.path().join(FILE)).ok()
        }
    }

    const HERE: &str = "http://station.example";

    fn cookie(session: &str) -> axum::http::HeaderValue {
        format!("cqusdr_session={session}").parse().expect("a header")
    }

    /// Status and answer, which is a text when something is wrong.
    async fn read(response: Response) -> (u16, Value) {
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), 1 << 20).await.expect("a body");
        let text = String::from_utf8(body.to_vec()).expect("text");
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    #[tokio::test]
    async fn only_owners_see_and_change_it_and_only_from_this_page() {
        let station = Station::start();
        let helper = station.add("Hana", "helper", "seven quiet geese").await;
        let named = station.add("Otto", "owner", "nine loud herons").await;
        let body = |revision: &Value| {
            json!({ "revision": revision, "places": [{ "name": "Hill", "host": "receiver.example" }] }).to_string()
        };
        let (status, empty) = station.get(&station.owner).await;
        assert_eq!(status, 200);
        let shown = json!({ "revision": empty["revision"], "most": 20, "most_at_once": 3, "there": false, "places": [], "bands": {}, "asking": false });
        assert_eq!(empty, shown);
        let now = &empty["revision"];

        for (session, want) in [("", 401), ("guess", 401), (&*helper, 403)] {
            assert_eq!(station.get(session).await.0, want);
            assert_eq!(station.put(session, HERE, &body(now)).await.0, want);
        }
        for origin in ["http://evil.example", "null", ""] {
            assert_eq!(station.put(&station.owner, origin, &body(now)).await.0, 403, "{origin:?}");
        }
        assert!(station.file().is_none(), "nothing was written");

        let (status, saved) = station.put(&named, HERE, &body(now)).await;
        assert_eq!(status, 200, "{saved}");
        let hill =
            json!({ "id": "hill", "name": "Hill", "kind": "openwebrx", "host": "receiver.example", "port": 8073 });
        assert_eq!(saved["places"], json!([hill]));
        for owner in [&named, &station.owner] {
            assert_eq!(station.get(owner).await, (200, saved.clone()));
        }
        for (session, want) in [("", 401), (&*helper, 403)] {
            let (status, said) = station.get(session).await;
            assert!(status == want && !said.to_string().contains("receiver.example"), "{said}");
        }
    }

    #[tokio::test]
    async fn places_are_asked_what_they_hear_only_when_the_owner_chooses() {
        let site = Site::open(0, Plan::default()).await.expect("a port");
        let silent = Site::open(0, Plan { door: Door::SaysNothing, ..Plan::default() }).await.expect("a port");
        let places = json!([{ "name": "Hill", "host": "hill.example", "port": site.port },
            { "name": "Lake", "host": "lake.example", "port": silent.port }]);
        let station = Station::with(Some(OpenWebRx::here()));
        let helper = station.add("Hana", "helper", "seven quiet geese").await;
        let now = station.get(&station.owner).await.1;
        assert_eq!(station.save(&now["revision"], places.clone()).await.0, 200);

        assert_eq!(station.ask("", Some(CHOOSING)).await.0, 401);
        assert_eq!(station.ask(&helper, Some(CHOOSING)).await.0, 403);
        for query in [None, Some(""), Some("choosing=0")] {
            let (status, said) = station.ask(&station.owner, query).await;
            assert_eq!((status, &said["bands"], &said["asking"]), (200, &json!({}), &json!(false)));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!((site.asked(), silent.asked()), (0, 0));

        let began = std::time::Instant::now();
        let (_, said) = station.ask(&station.owner, Some(CHOOSING)).await;
        assert!(began.elapsed() < Duration::from_secs(2), "nobody is waited for");
        assert_eq!((&said["bands"], &said["asking"]), (&json!({}), &json!(true)));
        let mut said = Value::Null;
        for _ in 0..300 {
            said = station.get(&station.owner).await.1;
            if said["bands"]["hill"].is_object() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let hears = json!([[3_500_000.0, 4_000_000.0], [6_700_000.0, 7_700_000.0]]);
        assert_eq!(said["bands"], json!({ "hill": { "hears": hears, "seen": null, "taken": false } }));
        assert_eq!(said["asking"], json!(true), "the other one is still asked");
        assert_eq!((site.asked(), site.visits(), silent.visits()), (1, 0, 0));

        // The page can't write it.
        let mut odd = said["places"].clone();
        odd[0]["hears"] = json!([]);
        assert_eq!(station.save(&said["revision"], odd).await.0, 400);

        // Without a real antenna nobody is asked.
        let station = Station::start();
        let now = station.get(&station.owner).await.1;
        assert_eq!(station.save(&now["revision"], places).await.0, 200);
        let said = station.ask(&station.owner, Some(CHOOSING)).await.1;
        assert_eq!((&said["bands"], &said["asking"]), (&json!({}), &json!(false)));
        assert_eq!(site.asked(), 1);
    }

    #[tokio::test]
    async fn writing_down_never_to_use_one_ends_listening_there() {
        let site = Site::open(0, Plan::default()).await.expect("a port");
        let station = Station::with(Some(OpenWebRx::here()));
        let registry = station.hub.elsewhere.registry().expect("there");
        let hill: Place =
            serde_json::from_value(json!({ "name": "Hill", "host": "hill.receiver.example", "port": site.port }))
                .expect("a place");
        let tuning = Tuning { freq_hz: 7.2e6, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };
        let connect = || {
            let (tell, told) = tokio::sync::mpsc::unbounded_channel();
            (
                registry.connect(
                    &Handle::current(),
                    &hill,
                    tuning,
                    crate::limits::Who::Owner,
                    Box::new(move |event| drop(tell.send(event))),
                ),
                told,
            )
        };
        let (_seat, mut told) = connect();
        assert!(matches!(told.recv().await, Some(Event::Range(_))));

        let revision = station.hub.elsewhere.never.revision();
        let request = Request::put("/api/elsewhere/never")
            .header("host", "station.example")
            .header("origin", HERE)
            .header("cookie", cookie(&station.owner))
            .body(Body::from(json!({ "revision": revision, "hosts": ["receiver.example"] }).to_string()));
        let (status, said) = read(never::change(State(station.hub.clone()), request.expect("a request")).await).await;
        assert_eq!(status, 200, "{said}");
        let last = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let event = told.recv().await.expect("no end without a last event");
                if !matches!(event, Event::Range(_) | Event::Sound(_)) {
                    break event;
                }
            }
        });
        assert_eq!(last.await, Ok(Event::Ended(End::Never)));
        for _ in 0..100 {
            if site.here() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(site.here(), 0);
        assert_eq!(connect().1.recv().await, Some(Event::Refused(Refusal::Never)));
        assert!(registry.is_taken("hill.receiver.example"), "the page doesn't choose it by itself");
        assert_eq!(site.visits(), 1);
    }

    #[tokio::test]
    async fn no_change_is_lost_and_a_mistake_changes_nothing() {
        let station = Station::start();
        let first = station.get(&station.owner).await.1;
        let pasted = json!([{ "id": "", "name": "Hill", "host": "http://receiver.example:8074/", "port": null }]);
        let (status, saved) = station.save(&first["revision"], pasted.clone()).await;
        assert_eq!((status, &saved["places"][0]["port"]), (200, &json!(8074)), "{saved}");
        assert_ne!(saved["revision"], first["revision"]);

        let (status, said) = station.save(&first["revision"], json!([])).await;
        assert!(status == 409 && said.as_str().is_some_and(|s| s.contains("meanwhile")), "{status} {said}");

        let written = station.file().expect("written");
        let bad = |host: &str| json!([{ "name": "Lake", "host": host }]);
        for (places, why) in [
            (bad("127.0.0.1"), "Lake: That address is not on the public internet."),
            (bad("radio.local"), "Lake: That name is for a home network"),
            (json!([{ "name": "Lake", "host": "a.example", "port": 99999 }]), "Lake: The port must be"),
            (json!([{ "name": "", "host": "a.example" }]), "Receiver 1 on the list has no name."),
        ] {
            let (status, said) = station.save(&saved["revision"], places).await;
            assert!(status == 422 && said.as_str().is_some_and(|s| s.starts_with(why)), "{status} {said}");
        }
        let odd = json!({ "revision": saved["revision"], "places": [], "surprise": 1 }).to_string();
        for nonsense in ["", "?", "[]", "{}", r#"{"revision":1,"places":[{"name":5,"host":[]}]}"#, &odd] {
            assert_eq!(station.put(&station.owner, HERE, nonsense).await.0, 400, "{nonsense}");
        }
        assert_eq!(station.put(&station.owner, HERE, &" ".repeat(LARGEST + 1)).await.0, 413);
        assert_eq!(station.get(&station.owner).await.1, saved);
        assert_eq!(station.file().expect("still there"), written);

        // A new name is not a new place.
        let mut places = saved["places"].clone();
        places[0]["name"] = "Mountain".into();
        let (status, renamed) = station.save(&saved["revision"], places).await;
        assert_eq!((status, &renamed["places"][0]["id"]), (200, &json!("hill")), "{renamed}");
    }

    #[tokio::test]
    async fn a_full_list_with_the_longest_words_fits() {
        let station = Station::start();
        let now = station.get(&station.owner).await.1;
        let host = |n: usize| format!("{}r{n}.example", format!("{}.", "a".repeat(60)).repeat(3));
        let full: Vec<Value> = (0..MOST)
            .map(|n| json!({ "id": format!("{n:040}"), "name": "\u{5c71}".repeat(40), "kind": "openwebrx", "host": host(n), "port": 8073 }))
            .collect();
        let (status, saved) = station.save(&now["revision"], full.into()).await;
        assert_eq!(status, 200, "{saved}");
    }

    #[tokio::test]
    async fn what_cannot_be_written_is_not_used() {
        let station = Station::start();
        let now = station.get(&station.owner).await.1;
        // A folder in the way stops everybody, also one who may write anywhere.
        fs::create_dir(station.data.path().join(FILE)).expect("made");
        let (status, said) = station.save(&now["revision"], json!([{ "name": "Hill", "host": "a.example" }])).await;
        assert_eq!(status, 500, "{said}");
        assert_eq!(station.get(&station.owner).await.1, now);
    }

    #[test]
    fn nobody_waits_for_the_disk() {
        let dir = tempfile::tempdir().expect("a folder");
        let all = Arc::new(Elsewhere::open(dir.path(), None, None).expect("opens"));
        let (listener, revision) = (all.clone(), all.kept().revision);
        let read = move || assert!(listener.kept().list.places.is_empty());
        others_go_on(read, || all.change(dir.path(), revision, List::default())).expect("kept");
    }

    #[tokio::test]
    async fn it_is_there_after_a_restart_and_a_broken_one_says_so() {
        let mut station = Station::start();
        let now = station.get(&station.owner).await.1;
        let (status, saved) = station.save(&now["revision"], json!([{ "name": "Hill", "host": "a.example" }])).await;
        assert_eq!(status, 200);
        let again = tempfile::tempdir().expect("a folder");
        fs::copy(station.data.path().join(FILE), again.path().join(FILE)).expect("copied");
        station.hub.stop_engine();
        station.hub = hub(again.path()).expect("starts");
        assert_eq!(json!(station.hub.elsewhere.kept().list.places), saved["places"]);

        let broken = tempfile::tempdir().expect("a folder");
        fs::write(broken.path().join(FILE), "[[places]]\nname = \"Hill\"\nhost = \"10.0.0.1\"\n").expect("written");
        let why = format!("{:#}", hub(broken.path()).err().expect("it doesn't start"));
        assert!(why.contains(FILE) && why.contains("Hill: That address is not on the public internet."), "{why}");
    }
}
