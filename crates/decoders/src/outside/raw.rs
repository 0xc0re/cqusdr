//! Packets exactly as they were sent, for passing them on.

use super::lora;

/// The APRS packet in a line one of these programs printed: `FROM>TO,PATH:words`.
/// None when parts of it are unknown.
pub fn aprs_packet(decoder: &str, line: &[u8]) -> Option<Vec<u8>> {
    match decoder {
        "aprs" | "packet" => {
            let from = line.strip_prefix(b"[")?.windows(2).position(|w| w == b"] ")? + 3;
            Some(unescape(&line[from..]))
        }
        "loraaprs" => lora::aprs_bytes(&serde_json::from_slice(line).ok()?),
        _ => None,
    }
}

/// Dire Wolf writes bytes that can't be printed as `<0x1c>`.
fn unescape(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rest.len());
    while let [first, after @ ..] = rest {
        let code = rest.first_chunk::<6>().filter(|c| c.starts_with(b"<0x") && c[5] == b'>');
        let byte = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(&c[3..5]).ok()?, 16).ok());
        out.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &rest[6..] } else { after };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn packets_come_back_byte_for_byte() {
        let packet = |line: &[u8]| aprs_packet("aprs", line);
        let sent = b"K1ABC>S32U6T,WIDE1-1*:`(_f\x1c\xe9 <0xzz> ok ";
        assert_eq!(packet(b"[0.2] K1ABC>S32U6T,WIDE1-1*:`(_f<0x1c>\xe9 <0xzz> ok ").as_deref(), Some(&sent[..]));
        for line in [&b""[..], b"[", b"[0]", b"Dire Wolf"] {
            assert_eq!(packet(line), None);
        }
        for cut in [&b""[..], b"<0x1c", b"<0x"] {
            assert_eq!(unescape(cut), cut);
        }
        let lora = |crc| {
            let bytes = STANDARD.encode(b"<\xff\x01K1ABC>APLT00:>hi");
            aprs_packet("loraaprs", format!(r#"{{"crc":{crc},"payload":"{bytes}"}}"#).as_bytes())
        };
        assert_eq!(lora(1).as_deref(), Some(&b"K1ABC>APLT00:>hi"[..]));
        assert!(lora(0).is_none() && aprs_packet("ism", b"[0] x").is_none());
    }
}
