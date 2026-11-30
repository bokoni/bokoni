//! `Base64`, `Hex`: text as bytes written in letters (and back); `Uuid`: unique ids.

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Base64::encode",
        cap: Caps::NONE,
        named: &["url"],
        f: b64_encode,
    },
    StdFn {
        name: "Base64::decode",
        cap: Caps::NONE,
        named: &[],
        f: b64_decode,
    },
    StdFn {
        name: "Hex::encode",
        cap: Caps::NONE,
        named: &[],
        f: hex_encode,
    },
    StdFn {
        name: "Hex::decode",
        cap: Caps::NONE,
        named: &[],
        f: hex_decode,
    },
    StdFn {
        name: "Uuid::v4",
        cap: Caps::NONE,
        named: &[],
        f: uuid_v4,
    },
    StdFn {
        name: "Uuid::v7",
        cap: Caps::NONE,
        named: &[],
        f: uuid_v7,
    },
];

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(super) fn base64(bytes: &[u8], url: bool) -> String {
    let abc = if url { URL } else { STD };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() {
            out.push(abc[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
        if !url {
            for _ in c.len()..3 {
                out.push('=');
            }
        }
    }
    out
}

fn unbase64(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    let mut pad = 0;
    for (i, c) in s.bytes().enumerate() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(format!("invalid character {:?} at {i}", c as char)),
        };
        if pad > 0 {
            return Err("text after the padding".into());
        }
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if bits >= 6 || acc != 0 {
        return Err("truncated".into());
    }
    Ok(out)
}

fn text(a: &Args, bytes: Vec<u8>) -> R {
    String::from_utf8(bytes)
        .map(|s| Value::str(&s))
        .map_err(|_| a.err("the bytes are not UTF-8 text"))
}

/// `Base64.encode("hi")`: `"aGk="`; `url: true`: the URL alphabet (`-`, `_`), no `=`.
fn b64_encode(rt: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let s = a.str(0)?;
    let url = a.named_bool(rt, "url")?;
    Ok(Value::str(&base64(s.as_bytes(), url)))
}

/// `Base64.decode("aGk=")`: `"hi"` (either alphabet, `=` optional, spaces ignored).
fn b64_decode(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let s = a.str(0)?;
    let bytes = unbase64(&s).map_err(|e| a.err(format!("invalid base64: {e}")))?;
    text(a, bytes)
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// `Hex.encode("hi")`: `"6869"`.
fn hex_encode(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    Ok(Value::str(&hex(a.str(0)?.as_bytes())))
}

/// `Hex.decode("6869")`: `"hi"` (either case).
fn hex_decode(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(1)?;
    let s = a.str(0)?;
    if s.len() % 2 != 0 {
        return Err(a.err("invalid hex: an odd number of digits"));
    }
    let bytes = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2).unwrap_or("x"), 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| a.err("invalid hex: not a hex digit"))?;
    text(a, bytes)
}

/// 64 unpredictable bits (SipHash keyed by the system's randomness, of a counter).
fn random_u64() -> u64 {
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    std::hash::RandomState::new().hash_one(N.fetch_add(1, Ordering::Relaxed))
}

fn uuid(mut b: [u8; 16], version: u8) -> Value {
    b[6] = b[6] & 0x0f | version << 4;
    b[8] = b[8] & 0x3f | 0x80;
    let h = hex(&b);
    Value::str(&format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

fn random_bytes() -> [u8; 16] {
    let mut b = [0; 16];
    b[..8].copy_from_slice(&random_u64().to_le_bytes());
    b[8..].copy_from_slice(&random_u64().to_le_bytes());
    b
}

/// `Uuid.v4()`: a random id (`"1b4e28ba-2fa1-4d2e-8f3c-…"`).
fn uuid_v4(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    Ok(uuid(random_bytes(), 4))
}

/// `Uuid.v7()`: an id that starts with the time (in milliseconds): they sort in the
/// order they were made (across milliseconds).
fn uuid_v7(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(0)?;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let mut b = random_bytes();
    b[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
    Ok(uuid(b, 7))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_both_ways() {
        for (plain, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes(), false), enc);
            assert_eq!(unbase64(enc).unwrap(), plain.as_bytes());
            assert_eq!(
                unbase64(enc.trim_end_matches('=')).unwrap(),
                plain.as_bytes()
            );
        }
        assert_eq!(base64(&[0xfb, 0xff], true), "-_8");
        assert_eq!(unbase64("-_8").unwrap(), [0xfb, 0xff]);
        assert!(unbase64("Zm9v!").is_err());
        assert!(unbase64("Z").is_err());
    }
}
