//! `Digest`: checksums (SHA-256, SHA-1, MD5) of a text or a file, in hex. SHA-1 and
//! MD5 are there to compare with existing sums, not for security.

use super::{Args, Caps, R, StdFn};
use crate::value::Value;
use crate::vm::Runtime;
use std::io::Read;

pub(super) static FNS: &[StdFn] = &[
    StdFn {
        name: "Digest::sha256",
        cap: Caps::NONE,
        named: &[],
        f: sha256,
    },
    StdFn {
        name: "Digest::sha1",
        cap: Caps::NONE,
        named: &[],
        f: sha1,
    },
    StdFn {
        name: "Digest::md5",
        cap: Caps::NONE,
        named: &[],
        f: md5,
    },
    StdFn {
        name: "Digest::file",
        cap: Caps::FS,
        named: &[],
        f: file,
    },
];

#[derive(Clone, Copy)]
enum Algo {
    Sha256,
    Sha1,
    Md5,
}

/// A hash of 64-byte blocks (Merkle–Damgård): the three above.
struct Hasher {
    algo: Algo,
    state: [u32; 8],
    buf: [u8; 64],
    used: usize,
    len: u64,
}

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

impl Hasher {
    fn new(algo: Algo) -> Self {
        let state = match algo {
            Algo::Sha256 => [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            Algo::Sha1 => [
                0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0, 0, 0, 0,
            ],
            Algo::Md5 => [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0, 0, 0, 0],
        };
        Hasher {
            algo,
            state,
            buf: [0; 64],
            used: 0,
            len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let n = (64 - self.used).min(data.len());
            self.buf[self.used..self.used + n].copy_from_slice(&data[..n]);
            self.used += n;
            data = &data[n..];
            if self.used == 64 {
                let b = self.buf;
                self.block(&b);
                self.used = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        let bits = self.len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.used != 56 {
            self.update(&[0]);
        }
        let len = match self.algo {
            Algo::Md5 => bits.to_le_bytes(),
            _ => bits.to_be_bytes(),
        };
        self.update(&len);
        match self.algo {
            Algo::Sha256 => self.state.iter().flat_map(|w| w.to_be_bytes()).collect(),
            Algo::Sha1 => self.state[..5]
                .iter()
                .flat_map(|w| w.to_be_bytes())
                .collect(),
            Algo::Md5 => self.state[..4]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect(),
        }
    }

    fn block(&mut self, b: &[u8; 64]) {
        match self.algo {
            Algo::Sha256 => self.sha256(b),
            Algo::Sha1 => self.sha1(b),
            Algo::Md5 => self.md5(b),
        }
    }

    fn sha256(&mut self, b: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut bb, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & bb) ^ (a & c) ^ (bb & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = bb;
            bb = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in self.state.iter_mut().zip([a, bb, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    fn sha1(&mut self, b: &[u8; 64]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut bb, mut c, mut d, mut e, ..] = self.state;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((bb & c) | (!bb & d), 0x5a827999),
                20..40 => (bb ^ c ^ d, 0x6ed9eba1),
                40..60 => ((bb & c) | (bb & d) | (c & d), 0x8f1bbcdc),
                _ => (bb ^ c ^ d, 0xca62c1d6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = bb.rotate_left(30);
            bb = a;
            a = t;
        }
        for (s, v) in self.state.iter_mut().zip([a, bb, c, d, e]) {
            *s = s.wrapping_add(v);
        }
    }

    fn md5(&mut self, b: &[u8; 64]) {
        let m: Vec<u32> = (0..16)
            .map(|i| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()))
            .collect();
        let [mut a, mut bb, mut c, mut d, ..] = self.state;
        for (i, &shift) in MD5_S.iter().enumerate() {
            let (f, g) = match i {
                0..16 => ((bb & c) | (!bb & d), i),
                16..32 => ((d & bb) | (!d & c), (5 * i + 1) % 16),
                32..48 => (bb ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (bb | !d), (7 * i) % 16),
            };
            // K[i] = floor(|sin(i + 1)| · 2³²).
            let k = ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32;
            let f = f.wrapping_add(a).wrapping_add(k).wrapping_add(m[g]);
            a = d;
            d = c;
            c = bb;
            bb = bb.wrapping_add(f.rotate_left(shift));
        }
        for (s, v) in self.state.iter_mut().zip([a, bb, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
}

fn hex_of(algo: Algo, data: &[u8]) -> String {
    let mut h = Hasher::new(algo);
    h.update(data);
    super::encode::hex(&h.finish())
}

fn text_digest(a: &mut Args, algo: Algo) -> R {
    a.at_most(1)?;
    Ok(Value::str(&hex_of(algo, a.str(0)?.as_bytes())))
}

/// `Digest.sha256("abc")`: `"ba7816bf…"`.
fn sha256(_: &mut Runtime, a: &mut Args) -> R {
    text_digest(a, Algo::Sha256)
}

fn sha1(_: &mut Runtime, a: &mut Args) -> R {
    text_digest(a, Algo::Sha1)
}

fn md5(_: &mut Runtime, a: &mut Args) -> R {
    text_digest(a, Algo::Md5)
}

/// `Digest.file(path, "sha256")`: that of the file's bytes (`sha256` by default; `sha1`,
/// `md5`), as `sha256sum` writes it.
fn file(_: &mut Runtime, a: &mut Args) -> R {
    a.at_most(2)?;
    let p = a.str(0)?;
    let algo = match a.opt_str(1)?.as_deref() {
        None | Some("sha256") => Algo::Sha256,
        Some("sha1") => Algo::Sha1,
        Some("md5") => Algo::Md5,
        Some(o) => return Err(a.err(format!("unknown algorithm {o:?} (sha256, sha1, md5)"))),
    };
    let mut h = Hasher::new(algo);
    let r = (|| {
        let mut f = std::fs::File::open(super::fs::expand(&p))?;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                return Ok::<_, std::io::Error>(());
            }
            h.update(&buf[..n]);
        }
    })();
    r.map_err(|e| a.err(format!("{p}: {}", super::fs::io_msg(&e))))?;
    Ok(Value::str(&super::encode::hex(&h.finish())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sums() {
        let million = vec![b'a'; 1_000_000];
        let cases: [(Algo, &[u8], &str); 9] = [
            (
                Algo::Sha256,
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                Algo::Sha256,
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                Algo::Sha256,
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                Algo::Sha256,
                &million,
                "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
            ),
            (Algo::Sha1, b"", "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
            (
                Algo::Sha1,
                b"abc",
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (Algo::Md5, b"", "d41d8cd98f00b204e9800998ecf8427e"),
            (Algo::Md5, b"abc", "900150983cd24fb0d6963f7d28e17f72"),
            (
                Algo::Md5,
                b"12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ];
        for (algo, data, want) in cases {
            assert_eq!(hex_of(algo, data), want);
        }
    }
}
