//! `POST /api/elsewhere/map`: the receivers of other people for one band, for the map. For the
//! owner, and for visitors if they may, who get only bands of this station and never see what the
//! owner keeps from them, see [`crate::elsewhere::guests`]. It takes `{"low_hz", "high_hz"}`, and is a `POST` because it can lead to a request
//! to others. `web/tests/receivers.json` is such an answer, with made-up receivers.
//!
//! Every place has an id that a page may send as one of `places` of `ClientMsg::Elsewhere`,
//! also when the owner's list has it under another. Ages count from `now_ms`.

use super::{Entry, Shown, State, Told};
use crate::{
    address,
    elsewhere::{
        bands::{self, Bands},
        list::{Kind, List, Place},
        never::Never,
        web::may_use,
    },
    heard::Shown as Shows,
    http::client,
    hub::{Hub, now_ms},
};
use axum::{
    Json,
    body::to_bytes,
    extract::{ConnectInfo, Request, State as Of},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use cq_proto::Role;
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, sync::Arc, time::Duration};

const LARGEST: usize = 1024;
const HIGHEST_HZ: f64 = 3e9;
/// For how long an OpenWebRX is taken to be still on the band on which we left it.
const LATELY: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapBand"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Band {
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    low_hz: f64,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    high_hz: f64,
}

impl Band {
    fn is_good(self) -> bool {
        0.0 < self.low_hz && self.low_hz < self.high_hz && self.high_hz <= HIGHEST_HZ
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapReceivers"))]
#[cfg_attr(test, derive(Deserialize), serde(deny_unknown_fields))]
pub(crate) struct Answer {
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    low_hz: f64,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    high_hz: f64,
    now_ms: u64,
    lists: Vec<Listed>,
    places: Vec<Spot>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapList"))]
#[cfg_attr(test, derive(Deserialize), serde(deny_unknown_fields))]
struct Listed {
    id: super::Source,
    name: String,
    link: String,
    /// Null if there is no copy.
    at_ms: Option<u64>,
    state: State,
    /// What came of the last request, if that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    why: Option<String>,
    /// When the site may be asked again, if not now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    again_ms: Option<u64>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapReceiver"))]
#[cfg_attr(test, derive(Deserialize), serde(deny_unknown_fields))]
struct Spot {
    id: String,
    name: String,
    kind: Kind,
    lat: f64,
    lon: f64,
    host: String,
    port: u16,
    secure: bool,
    link: String,
    free: Option<u16>,
    most: Option<u16>,
    note: String,
    /// It is on the owner's list, and has its name from there.
    kept: bool,
    /// Whether it receives this band now, as far as that is known without asking it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    on_band: Option<bool>,
}

pub async fn show(Of(hub): Of<Arc<Hub>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, request: Request) -> Response {
    if !address::origin_allowed(request.headers(), &hub.options().origins) {
        return (StatusCode::FORBIDDEN, "This page may not do that.").into_response();
    }
    let is_owner = match may_use(&hub, request.headers()) {
        Ok(is_owner) => is_owner,
        Err(no) => return no.into_response(),
    };
    let from = client(&hub, peer, request.headers());
    let Ok(body) = to_bytes(request.into_body(), LARGEST).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "That is too much.").into_response();
    };
    let band = serde_json::from_slice(&body).ok().filter(|band: &Band| band.is_good());
    let Some(band) = band else {
        return (StatusCode::BAD_REQUEST, "That is no band.").into_response();
    };
    let elsewhere = &hub.elsewhere;
    if !elsewhere.is_there() || !elsewhere.directory.is_there() {
        return (StatusCode::NOT_FOUND, "This station can't listen from elsewhere.").into_response();
    }
    if !is_owner {
        // Each other band could be one more question to the sites with the lists.
        let is_same = |b: &Shows| (b.low_hz - band.low_hz).abs() < 1.0 && (b.high_hz - band.high_hz).abs() < 1.0;
        if !hub.bands_shown(Role::Visitor).iter().any(is_same) {
            return (StatusCode::BAD_REQUEST, "That is no band of this station.").into_response();
        }
        if !elsewhere.guests.may_have_map(from) {
            return (StatusCode::TOO_MANY_REQUESTS, "Too many requests for the map from your address.").into_response();
        }
    }
    let mut shown = elsewhere.directory.lists(band.low_hz, band.high_hz).await;
    let mut kept = elsewhere.kept().list;
    if !is_owner {
        shown.entries.retain(|entry| !elsewhere.guests.hides(&kept, &entry.place));
        kept = elsewhere.guests.list(&kept);
    }
    let bands = elsewhere.registry().map(|registry| &*registry.bands);
    Json(answer(band, now_ms(), shown, &kept, &elsewhere.never, bands)).into_response()
}

/// A KiwiSDR receives all of its range at once. An OpenWebRX is on one of its bands, and it is only
/// known which if all of them have the frequency, or if we were there lately.
fn is_on(band: Band, place: &Place, bands: Option<&Bands>) -> Option<bool> {
    let middle = (band.low_hz + band.high_hz) / 2.0;
    let has = |(low, high): (f64, f64)| low <= middle && middle <= high;
    if place.kind == Kind::KiwiSdr {
        return Some(true);
    }
    let known = bands?.known(&bands::key(place));
    let all = known.hears.unwrap_or_default();
    if !all.is_empty() && all.iter().all(|span| has(*span)) {
        return Some(true);
    }
    if !all.is_empty() && !all.iter().any(|span| has(*span)) {
        return Some(false);
    }
    known.seen.filter(|(_, ago)| *ago < LATELY).map(|(span, _)| has(span))
}

fn answer(band: Band, now_ms: u64, shown: Shown, kept: &List, never: &Never, bands: Option<&Bands>) -> Answer {
    let lists = shown.lists.into_iter().map(|Told { source, state, at_ms, why, again_ms }| Listed {
        id: source,
        name: source.name().into(),
        link: source.link().into(),
        at_ms,
        state,
        why,
        again_ms,
    });
    let places = shown.entries.into_iter().filter(|entry| !never.has(&entry.place.host));
    let places = places.filter_map(|Entry { place, lat, lon, note, free, most, hears: _ }| {
        let link = place.address().ok()?.link();
        let on_band = is_on(band, &place, bands);
        let ours = kept.places.iter().find(|ours| ours.is_same_site(&place));
        Some(Spot {
            id: place.site_id(),
            name: ours.map_or(place.name, |ours| ours.name.clone()),
            kind: place.kind,
            lat,
            lon,
            host: place.host,
            port: place.port,
            secure: place.secure,
            link,
            free,
            most,
            note,
            kept: ours.is_some(),
            on_band,
        })
    });
    Answer { low_hz: band.low_hz, high_hz: band.high_hz, now_ms, lists: lists.collect(), places: places.collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::{directory::Source, list::Place};
    use serde_json::Value;
    use std::collections::HashSet;

    /// What the page is tried with has to be what the server says.
    #[test]
    fn the_made_up_answer_is_one_of_ours() {
        let text = include_str!("../../../../../web/tests/receivers.json");
        let written: Value = serde_json::from_str(text).expect("json");
        let made_up: Answer = serde_json::from_str(text).expect("an answer");
        let band = Band { low_hz: made_up.low_hz, high_hz: made_up.high_hz };
        assert!(band.is_good() && made_up.places.len() == 60);
        let mut kept = List::default();
        let entries = made_up.places.iter().map(|spot| {
            let (id, name) = (spot.id.clone(), spot.name.clone());
            let (kind, host, port, secure) = (spot.kind, spot.host.clone(), spot.port, spot.secure);
            let place = Place { id, name, kind, host, port, secure };
            assert!(place.is_picked() && spot.host.ends_with(".receiver.example"), "{place:?}");
            if spot.kept {
                kept.places.push(Place { id: "one".into(), ..place.clone() });
            }
            let (note, free, most) = (spot.note.clone(), spot.free, spot.most);
            Entry { place, lat: spot.lat, lon: spot.lon, note, free, most, hears: None }
        });
        let entries: Vec<Entry> = entries.collect();
        let hosts: HashSet<_> = entries.iter().map(|e| (e.place.host.clone(), e.place.port)).collect();
        assert_eq!(hosts.len(), 60, "each site once");
        let lists = made_up.lists.iter().map(|l| Told {
            source: l.id,
            state: l.state,
            at_ms: l.at_ms,
            why: l.why.clone(),
            again_ms: l.again_ms,
        });
        let lists = lists.collect();
        let nobody = tempfile::tempdir().expect("a folder");
        let never = Never::open(nobody.path()).expect("opens");
        let shown = Shown { lists, entries };
        let said =
            serde_json::to_value(answer(band, made_up.now_ms, shown.clone(), &kept, &never, None)).expect("json");
        assert_eq!(said, written);
        let mut late = shown.clone();
        (late.lists[0].why, late.lists[0].again_ms) = (Some("HTTP 403".into()), Some(5));
        let said = serde_json::to_value(answer(band, made_up.now_ms, late, &kept, &never, None)).expect("json");
        assert_eq!((&said["lists"][0]["why"], &said["lists"][0]["again_ms"]), (&"HTTP 403".into(), &5.into()));

        // Without those that are never to be used, and with the owner's own names.
        std::fs::write(nobody.path().join(super::super::super::never::FILE), "hosts = [\"receiver.example\"]")
            .expect("written");
        let never = Never::open(nobody.path()).expect("opens");
        assert!(answer(band, 0, shown.clone(), &kept, &never, None).places.is_empty());
        kept.places.iter_mut().for_each(|p| p.name = "Mine".into());
        let never = Never::open(tempfile::tempdir().expect("a folder").path()).expect("opens");
        let places = answer(band, 0, shown, &kept, &never, None).places;
        assert!(places.iter().any(|p| p.kept) && places.iter().all(|p| p.kept == (p.name == "Mine")));
    }

    #[test]
    fn only_a_band_is_a_band() {
        let good = |text: &str| serde_json::from_str::<Band>(text).is_ok_and(Band::is_good);
        assert!(good(r#"{"low_hz":7000000,"high_hz":7300000}"#) && good(r#"{"low_hz":1,"high_hz":3e9}"#));
        for bad in [
            r#"{"low_hz":0,"high_hz":1}"#,
            r#"{"low_hz":-5,"high_hz":1}"#,
            r#"{"low_hz":2,"high_hz":2}"#,
            r#"{"low_hz":3,"high_hz":2}"#,
            r#"{"low_hz":1,"high_hz":3000000001}"#,
            r#"{"low_hz":1,"high_hz":1e999}"#,
            r#"{"low_hz":null,"high_hz":1}"#,
            r#"{"low_hz":"1","high_hz":2}"#,
            r#"{"low_hz":1,"high_hz":2,"band":"40m"}"#,
            r#"{"low_hz":1}"#,
        ] {
            assert!(!good(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn above_30_mhz_there_are_no_kiwis() {
        let nothing = tempfile::tempdir().expect("a folder");
        let never = Arc::new(Never::open(nothing.path()).expect("opens"));
        let directory = super::super::Directory::open(std::path::Path::new("/nowhere"), None, never);
        let sources =
            async |low, high| directory.lists(low, high).await.lists.iter().map(|l| l.source).collect::<Vec<_>>();
        assert_eq!(sources(7e6, 7.3e6).await, [Source::Receiverbook, Source::Linkfanel]);
        assert_eq!(sources(50e6, 54e6).await, [Source::Receiverbook]);
    }
}
