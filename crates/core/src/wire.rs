//! A compact binary wire format. No dependencies.
//!
//! Numbers are varints (7 bits per byte, high bit means "more follows").
//! Strings are a varint length then UTF-8 bytes.
//! Timestamp = wall, counter, node as three varints.
//! Entry value = tag 0 (tombstone) or tag 1 followed by a string.
//! Digest = count, then (key, timestamp) pairs.
//! Delta  = count, then (key, timestamp, value) triples.

use crate::clock::Timestamp;
use crate::delta::{Delta, Digest};
use crate::lww_map::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    Truncated,
    BadVarint,
    BadUtf8,
    BadTag,
    TrailingBytes,
}

fn put_varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(((n & 0x7f) as u8) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn put_ts(out: &mut Vec<u8>, ts: &Timestamp) {
    put_varint(out, ts.wall);
    put_varint(out, ts.counter as u64);
    put_varint(out, ts.node);
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    fn byte(&mut self) -> Result<u8, WireError> {
        let b = *self.buf.get(self.pos).ok_or(WireError::Truncated)?;
        self.pos += 1;
        Ok(b)
    }

    fn varint(&mut self) -> Result<u64, WireError> {
        let mut result = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.byte()?;
            if shift >= 64 {
                return Err(WireError::BadVarint);
            }
            result |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
        }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let end = self.pos.checked_add(n).ok_or(WireError::Truncated)?;
        if end > self.buf.len() {
            return Err(WireError::Truncated);
        }
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn string(&mut self) -> Result<String, WireError> {
        let len = usize::try_from(self.varint()?).map_err(|_| WireError::BadVarint)?;
        let raw = self.bytes(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| WireError::BadUtf8)
    }

    fn ts(&mut self) -> Result<Timestamp, WireError> {
        let wall = self.varint()?;
        let counter = u32::try_from(self.varint()?).map_err(|_| WireError::BadVarint)?;
        let node = self.varint()?;
        Ok(Timestamp { wall, counter, node })
    }

    fn finish(&self) -> Result<(), WireError> {
        if self.pos == self.buf.len() {
            Ok(())
        } else {
            Err(WireError::TrailingBytes)
        }
    }
}

pub fn encode_digest(d: &Digest) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, d.len() as u64);
    for (k, ts) in d {
        put_str(&mut out, k);
        put_ts(&mut out, ts);
    }
    out
}

pub fn decode_digest(buf: &[u8]) -> Result<Digest, WireError> {
    let mut r = Reader::new(buf);
    let count = r.varint()?;
    let mut d = Digest::new();
    // No pre-allocation from `count`: it comes from untrusted bytes.
    for _ in 0..count {
        let k = r.string()?;
        let ts = r.ts()?;
        d.insert(k, ts);
    }
    r.finish()?;
    Ok(d)
}

pub fn encode_delta(delta: &Delta) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, delta.len() as u64);
    for (k, e) in delta {
        put_str(&mut out, k);
        put_ts(&mut out, &e.ts);
        match &e.value {
            None => out.push(0),
            Some(v) => {
                out.push(1);
                put_str(&mut out, v);
            }
        }
    }
    out
}

pub fn decode_delta(buf: &[u8]) -> Result<Delta, WireError> {
    let mut r = Reader::new(buf);
    let count = r.varint()?;
    let mut delta = Delta::new();
    for _ in 0..count {
        let k = r.string()?;
        let ts = r.ts()?;
        let value = match r.byte()? {
            0 => None,
            1 => Some(r.string()?),
            _ => return Err(WireError::BadTag),
        };
        delta.push((k, Entry { value, ts }));
    }
    r.finish()?;
    Ok(delta)
}

/// Fingerprints are random 64-bit hashes, so a varint would not shrink them.
/// Fixed 8 bytes each.
pub fn encode_fingerprints(f: &[u64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(f.len() * 8);
    for x in f {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// Bucket numbers: a count, then each number as a varint.
pub fn encode_ids(ids: &[usize]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, ids.len() as u64);
    for &i in ids {
        put_varint(&mut out, i as u64);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;
    use crate::delta::delta_size;
    use crate::lww_map::LwwMap;

    fn sample() -> LwwMap {
        let mut c = Clock::new(7);
        let mut m = LwwMap::new();
        for i in 0..100 {
            m.set(
                &format!("customer_{}", i),
                "Ada, Lagos",
                c.tick(1_700_000_000_000 + i),
            );
        }
        m.delete("customer_3", c.tick(1_700_000_000_500));
        m
    }

    fn sample_delta() -> Delta {
        sample().delta_for(&Digest::new())
    }

    #[test]
    fn delta_round_trips() {
        let delta = sample_delta();
        let back = decode_delta(&encode_delta(&delta)).unwrap();
        assert_eq!(delta, back);
    }

    #[test]
    fn digest_round_trips() {
        let d = sample().digest();
        let back = decode_digest(&encode_digest(&d)).unwrap();
        assert_eq!(d, back);
    }

    #[test]
    fn empty_delta_round_trips() {
        let delta = Delta::new();
        assert_eq!(decode_delta(&encode_delta(&delta)).unwrap(), delta);
    }

    #[test]
    fn every_truncation_is_an_error_not_a_panic() {
        let bytes = encode_delta(&sample_delta());
        for cut in 0..bytes.len() {
            assert!(decode_delta(&bytes[..cut]).is_err(), "cut at {}", cut);
        }
    }

    #[test]
    fn trailing_bytes_are_rejected() {
        let mut bytes = encode_delta(&sample_delta());
        bytes.push(0);
        assert_eq!(decode_delta(&bytes), Err(WireError::TrailingBytes));
    }

    #[test]
    fn garbage_does_not_panic() {
        let _ = decode_delta(&[0xff; 20]);
        let _ = decode_delta(&[5]);
        let _ = decode_digest(&[0xff, 0xff, 0xff, 0xff, 0x0f]);
    }

    #[test]
    fn real_encoding_is_smaller_than_the_estimate() {
        let delta = sample_delta();
        let real = encode_delta(&delta).len();
        assert!(real < delta_size(&delta), "real {} estimate {}", real, delta_size(&delta));
    }
}
