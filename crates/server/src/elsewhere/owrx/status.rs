//! What a site can be set to, from the `status.json` that every OpenWebRX+ offers to
//! anybody. It doesn't say which of these is on now.

use super::{
    super::{
        Claim, Fail, Refusal,
        bands::Span,
        line::{
            handshake::{refusal, status},
            meter::Allowance,
        },
    },
    Address, NAME, Reach, edges, line,
};
use serde::Deserialize;
use std::{io::ErrorKind, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

/// Of the whole answer, in bytes.
const LARGEST: usize = 256 * 1024;
/// More bands than any site has.
const MOST_BANDS: usize = 200;

#[derive(Deserialize)]
struct Status {
    sdrs: Vec<Sdr>,
}

#[derive(Deserialize)]
struct Sdr {
    profiles: Vec<Profile>,
}

#[derive(Deserialize)]
struct Profile {
    center_freq: f64,
    sample_rate: f64,
}

/// Ask once, over a connection of its own that ends with the answer.
pub async fn ask(address: &Address, reach: Reach, claim: Claim, patience: Duration) -> Result<Vec<Span>, Refusal> {
    let asked = async {
        let stream = line::reach(address, reach, claim, Allowance::once(LARGEST)).await?;
        let host = address.authority();
        // In HTTP/1.0 the answer comes in one piece and ends with the connection.
        let request = format!(
            "GET /status.json HTTP/1.0\r\nHost: {host}\r\nUser-Agent: {NAME}\r\nAccept: application/json\r\n\
             Connection: close\r\n\r\n"
        );
        let mut stream = stream.take(LARGEST as u64 + 1);
        stream.get_mut().write_all(request.as_bytes()).await.map_err(|_| Refusal::HungUp)?;
        let mut answer = Vec::new();
        match stream.read_to_end(&mut answer).await {
            // Over TLS many hang up without a goodbye. Half an answer makes no sense anyway.
            Err(e) if e.kind() != ErrorKind::UnexpectedEof => return Err(Refusal::HungUp),
            _ => {}
        }
        read(&answer)
    };
    timeout(patience, asked).await.unwrap_or(Err(Refusal::Unreachable(Fail::TimedOut)))
}

fn read(answer: &[u8]) -> Result<Vec<Span>, Refusal> {
    if status(answer) != Some(200) {
        return Err(refusal(answer));
    }
    if answer.len() > LARGEST {
        return Err(Refusal::Stranger);
    }
    let body = answer.windows(4).position(|w| w == b"\r\n\r\n").map(|at| &answer[at + 4..]);
    body.and_then(spans).ok_or(Refusal::Stranger)
}

/// None if any of it makes no sense: from half a list nobody can tell what a site can't hear.
fn spans(body: &[u8]) -> Option<Vec<Span>> {
    let status: Status = serde_json::from_slice(body).ok()?;
    let profiles = status.sdrs.iter().flat_map(|sdr| &sdr.profiles);
    let mut spans = profiles.map(|p| edges(p.center_freq, p.sample_rate)).collect::<Option<Vec<Span>>>()?;
    spans.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    spans.dedup();
    (1..=MOST_BANDS).contains(&spans.len()).then_some(spans)
}

#[cfg(test)]
mod tests {
    use super::{
        super::made_up::{Door, Plan, Site},
        *,
    };
    use std::time::Instant;

    #[test]
    fn what_a_site_can_be_set_to() {
        let body = br#"{"receiver":{"name":"<b>x"},"max_clients":20,"version":"v1","sdrs":[
            {"name":"A","type":"X","profiles":[{"name":"40 m","center_freq":7100000,"sample_rate":200000},
                {"name":"80 m","center_freq":3750000.5,"sample_rate":500000}]},
            {"name":"B","type":"X","profiles":[{"name":"40 m again","center_freq":7100000,"sample_rate":200000}]},
            {"name":"C","type":"X","profiles":[]}]}"#;
        assert_eq!(spans(body), Some(vec![(3_500_000.5, 4_000_000.5), (7_000_000.0, 7_200_000.0)]));
    }

    #[test]
    fn nonsense_is_not_known_and_does_no_harm() {
        let profile = |center: &str, rate: &str| {
            format!(r#"{{"sdrs":[{{"profiles":[{{"center_freq":{center},"sample_rate":{rate}}}]}}]}}"#)
        };
        assert!(spans(profile("7100000", "200000").as_bytes()).is_some());
        for (center, rate) in [
            ("-1", "1"),
            ("0", "1"),
            ("1e13", "1"),
            ("1e999", "1"),
            ("null", "1"),
            ("\"7\"", "1"),
            ("7", "0"),
            ("7", "-5"),
            ("7", "1e11"),
        ] {
            assert_eq!(spans(profile(center, rate).as_bytes()), None, "{center} {rate}");
        }
        let many: Vec<_> =
            (1..=MOST_BANDS + 1).map(|n| serde_json::json!({ "center_freq": 1000 * n, "sample_rate": 10 })).collect();
        let many = serde_json::json!({ "sdrs": [{ "profiles": many }] }).to_string();
        let deep = "[".repeat(200_000);
        for body in
            ["", "{}", "[]", "null", "\u{0}", r#"{"sdrs":[]}"#, r#"{"sdrs":{}}"#, r#"{"sdrs":[{}]}"#, &many, &deep]
        {
            assert_eq!(spans(body.as_bytes()), None);
        }
    }

    async fn asked(plan: Plan) -> (Result<Vec<Span>, Refusal>, Site) {
        let site = Site::open(0, plan).await.expect("a port");
        let free: Claim = Box::new(|_| Ok(()));
        (ask(&Address::here(site.port), Reach::Here, free, Duration::from_secs(1)).await, site)
    }

    #[tokio::test]
    async fn only_a_plain_answer_of_a_sensible_size_counts() {
        let good = r#"{"sdrs":[{"profiles":[{"center_freq":7100000,"sample_rate":200000}]}]}"#;
        let answers = |answer: String| asked(Plan { status: Some(answer), ..Plan::default() });
        let (said, site) = answers(format!("HTTP/1.1 200 OK\r\nServer: x\r\n\r\n{good}")).await;
        assert_eq!((said, site.asked(), site.visits()), (Ok(vec![(7_000_000.0, 7_200_000.0)]), 1, 0));
        let padded = |size: usize| format!("HTTP/1.0 200 OK\r\n\r\n{good}{}", " ".repeat(size));
        assert!(answers(padded(LARGEST / 2)).await.0.is_ok());
        for (answer, why) in [
            (padded(LARGEST), Refusal::Stranger),
            (padded(20 * LARGEST), Refusal::Stranger),
            (format!("HTTP/1.0 200 OK\r\n{good}"), Refusal::Stranger),
            (format!("HTTP/1.0 302 Found\r\nLocation: http://127.0.0.1:1/\r\n\r\n{good}"), Refusal::Redirect(302)),
            (format!("HTTP/1.0 403 No\r\n\r\n{good}"), Refusal::Shut(403)),
            (good.into(), Refusal::Stranger),
            (String::new(), Refusal::Stranger),
        ] {
            assert_eq!(answers(answer).await.0, Err(why));
        }
    }

    #[tokio::test]
    async fn nobody_is_waited_for_for_long() {
        let began = Instant::now();
        let (said, _site) = asked(Plan { door: Door::SaysNothing, ..Plan::default() }).await;
        assert_eq!(said, Err(Refusal::Unreachable(Fail::TimedOut)));
        assert!(began.elapsed() < Duration::from_secs(4));
    }

    #[tokio::test]
    async fn only_public_addresses_are_asked() {
        let site = Site::open(0, Plan::default()).await.expect("a port");
        let free: Claim = Box::new(|_| Ok(()));
        let said = ask(&Address::here(site.port), Reach::Public, free, Duration::from_secs(1)).await;
        assert!(matches!(said, Err(Refusal::Address(_))), "{said:?}");
        assert_eq!(site.asked(), 0);
    }
}
