//! Numbers about how the server is doing, for Prometheus and as JSON. Only for
//! whoever has the token from the settings file, and off without one.

use crate::{hub::Hub, tuner::Tuner};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{collections::BTreeMap, fmt::Write, fs, sync::Arc};
use subtle::ConstantTimeEq;

enum Value {
    One(f64),
    /// By the name of the label.
    Each(&'static str, BTreeMap<String, f64>),
    /// By radio, and then by decoder.
    Decoded(BTreeMap<String, BTreeMap<String, f64>>),
}

struct Metric {
    name: &'static str,
    /// Only ever goes up.
    total: bool,
    about: &'static str,
    value: Value,
}

pub async fn text(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    if let Err(no) = allowed(&hub, &headers) {
        return no;
    }
    let kind = [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")];
    (kind, written(&metrics(&hub))).into_response()
}

pub async fn json(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    if let Err(no) = allowed(&hub, &headers) {
        return no;
    }
    let value = |m: &Metric| match &m.value {
        Value::One(n) => serde_json::json!(n),
        Value::Each(_, all) => serde_json::json!(all),
        Value::Decoded(all) => serde_json::json!(all),
    };
    Json(metrics(&hub).iter().map(|m| (m.name, value(m))).collect::<BTreeMap<_, _>>()).into_response()
}

fn allowed(hub: &Hub, headers: &HeaderMap) -> Result<(), Response> {
    let Some(token) = &hub.config.metrics_token else {
        return Err((StatusCode::NOT_FOUND, "There is nothing here.").into_response());
    };
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.as_bytes().strip_prefix(b"Bearer "));
    if given.is_some_and(|g| g.ct_eq(token.as_bytes()).into()) {
        return Ok(());
    }
    let how = [(header::WWW_AUTHENTICATE, "Bearer")];
    Err((StatusCode::UNAUTHORIZED, how, "This needs the token from the settings.").into_response())
}

/// Radios by their ids in the settings. One that is turned off takes its
/// numbers with it, so that no total ever goes down.
fn metrics(hub: &Hub) -> Vec<Metric> {
    let one = |name, about, value: f64| Metric { name, total: false, about, value: Value::One(value) };
    let programs = |count: fn(&cq_decoders::Health) -> u64| {
        cq_decoders::health().iter().map(|(id, h)| ((*id).to_owned(), count(h) as f64)).collect()
    };
    let runs = |name, about, all| Metric { name, total: true, about, value: Value::Each("decoder", all) };
    let tuners = hub.tuners();
    let radios = |name, about, value: fn(&Tuner) -> f64| {
        let all = tuners.iter().map(|t| (t.device().id, value(t))).collect();
        Metric { name, total: false, about, value: Value::Each("radio", all) }
    };
    let found = |t: &Arc<Tuner>| {
        let mut all = BTreeMap::new();
        for found in t.memory.found() {
            *all.entry(found.decoder).or_default() += found.count as f64;
        }
        (t.device().id, all)
    };
    vec![
        radios("cqusdr_radio_up", "1 while the radio works", |t| f64::from(u8::from(t.trouble().is_none()))),
        one("cqusdr_listeners", "People who are connected", f64::from(hub.listeners())),
        one("cqusdr_receivers", "Receivers that are open", hub.receivers.used() as f64),
        radios("cqusdr_live_channels", "Receivers and decoders at work, shared ones once", |t| t.live.running() as f64),
        one("cqusdr_extra_playheads", "Listeners who are back in time", hub.playheads.used() as f64),
        one("cqusdr_decoders", "Text decoders that are running", hub.workshop.decoder_slots.used() as f64),
        radios("cqusdr_busy_ratio", "Part of a processor core the radio keeps busy", |t| f64::from(t.live.busy())),
        Metric {
            total: true,
            ..radios("cqusdr_skipped_samples_total", "Radio samples there was no time for", |t| t.live.skipped() as f64)
        },
        Metric {
            total: true,
            ..radios("cqusdr_engine_crashes_total", "Times a radio's engine crashed", |t| t.live.crashes() as f64)
        },
        one("cqusdr_memory_bytes", "Memory the server uses", memory_bytes().unwrap_or(0) as f64),
        Metric {
            name: "cqusdr_decoded_total",
            total: true,
            about: "What each decoder has found",
            value: Value::Decoded(tuners.iter().map(found).collect()),
        },
        runs("cqusdr_decoder_restarts_total", "Times a decoder's program was started again", programs(|h| h.restarts)),
        runs("cqusdr_decoder_failed_total", "Runs of a decoder's program that failed", programs(|h| h.failed)),
        runs("cqusdr_decoder_overloaded_total", "Pieces of signal a decoder missed", programs(|h| h.overloaded)),
    ]
}

/// Ids are checked to be plain, so they need no escaping.
fn written(metrics: &[Metric]) -> String {
    let mut out = String::new();
    for Metric { name, total, about, value } in metrics {
        let kind = if *total { "counter" } else { "gauge" };
        let _ = writeln!(out, "# HELP {name} {about}\n# TYPE {name} {kind}");
        match value {
            Value::One(n) => drop(writeln!(out, "{name} {n}")),
            Value::Each(label, all) => {
                for (id, n) in all {
                    let _ = writeln!(out, "{name}{{{label}=\"{id}\"}} {n}");
                }
            }
            Value::Decoded(all) => {
                for (radio, id, n) in all.iter().flat_map(|(radio, all)| all.iter().map(move |(id, n)| (radio, id, n)))
                {
                    let _ = writeln!(out, "{name}{{radio=\"{radio}\",decoder=\"{id}\"}} {n}");
                }
            }
        }
    }
    out
}

pub fn memory_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_the_form_prometheus_reads() {
        let all = [
            Metric { name: "a", total: false, about: "One", value: Value::One(0.5) },
            Metric {
                name: "b_total",
                total: true,
                about: "Each",
                value: Value::Each("radio", [("rsp".into(), 7.0)].into()),
            },
            Metric {
                name: "c_total",
                total: true,
                about: "Both",
                value: Value::Decoded([("rsp".into(), [("ft8".into(), 3.0)].into())].into()),
            },
        ];
        assert_eq!(
            written(&all),
            "# HELP a One\n# TYPE a gauge\na 0.5\n# HELP b_total Each\n# TYPE b_total counter\nb_total{radio=\"rsp\"} 7\n\
             # HELP c_total Both\n# TYPE c_total counter\nc_total{radio=\"rsp\",decoder=\"ft8\"} 3\n"
        );
        assert!(memory_bytes().is_some_and(|b| b > 1 << 20));
    }
}
