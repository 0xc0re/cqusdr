//! Lines of weather satellite pictures, as `programs/satellites/pictures.py` prints them.

use crate::host::Reply;
use base64::{Engine, engine::general_purpose::STANDARD};
use cq_proto::Payload;
use serde_json::Value;

pub const PROGRAM: &str = "satellite-pictures";
/// Twice what its box has. SatDump keeps the frames of a pass and all it draws from them:
/// 12 MB were seen in seven minutes of Meteor.
pub const ROOM: u64 = 512 << 20;
const WIDEST: u16 = 2000;
const TALLEST: u16 = 4000;

pub fn line(v: &Value) -> Option<Reply> {
    let small = |name: &str, most: u16| v[name].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n <= most);
    let (width, line) = (small("width", WIDEST)?, small("line", TALLEST - 1)?);
    let rgb = STANDARD.decode(v["rgb"].as_str()?).ok()?;
    if width == 0 || rgb.len() != usize::from(width) * 3 {
        return None;
    }
    let id = u32::try_from(v["id"].as_u64()?).ok()?;
    let payload = Payload::Picture { id, width, line, rgb };
    Some(Reply { seconds: None, offset_hz: 0.0, snr_db: None, drift: None, payload })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_whole_lines_of_a_sensible_size() {
        let good = json!({"id": 1, "line": 7, "width": 2, "rgb": "AQIDBAUG"});
        let read = line(&good).expect("read").payload;
        assert_eq!(read, Payload::Picture { id: 1, width: 2, line: 7, rgb: vec![1, 2, 3, 4, 5, 6] });
        for (name, value) in [
            ("width", json!(3)),
            ("width", json!(0)),
            ("width", json!(70_000)),
            ("line", json!(4000)),
            ("line", json!(-1)),
            ("id", json!("x")),
            ("rgb", json!("%")),
        ] {
            let mut bad = good.clone();
            bad[name] = value;
            assert!(line(&bad).is_none(), "{bad}");
        }
    }
}
