//! A small binary property list (`bplist00`) writer and reader.
//!
//! Only the subset that `NSKeyedArchiver` output uses is supported: booleans,
//! integers, reals, dates, strings (ASCII and UTF-16), data, UIDs, arrays and
//! dictionaries with string keys. The reader bounds-checks every offset, caps
//! nesting depth and the number of decoded nodes, and rejects reference cycles,
//! so it is safe to run on untrusted input.
//!
//! Layout reference: Apple's open-source CoreFoundation `CFBinaryPList.c`
//! (header `bplist00`, object table, offset table, 32-byte trailer).

use std::collections::HashMap;

use crate::Error;

/// A property list value.
///
/// Dictionaries keep insertion order, so encoding is deterministic.
#[derive(Clone, Debug, PartialEq)]
pub enum Plist {
    Bool(bool),
    Integer(i64),
    Real(f64),
    /// Seconds since 2001-01-01T00:00:00Z.
    Date(f64),
    String(String),
    Data(Vec<u8>),
    /// A keyed-archiver object reference (`CF$UID`).
    Uid(u64),
    Array(Vec<Plist>),
    Dict(Vec<(String, Plist)>),
}

impl Plist {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Plist::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&[(String, Plist)]> {
        match self {
            Plist::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Plist]> {
        match self {
            Plist::Array(a) => Some(a),
            _ => None,
        }
    }

    /// First value stored under `key` in a dictionary.
    pub fn get(&self, key: &str) -> Option<&Plist> {
        self.as_dict()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
}

const MAGIC: &[u8; 8] = b"bplist00";
const TRAILER_LEN: usize = 32;
/// Maximum container nesting accepted by the reader.
pub const MAX_DEPTH: usize = 256;
/// Maximum number of values the reader materializes (guards against
/// exponential blow-up through shared references).
pub const MAX_NODES: usize = 1_000_000;

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

enum Node {
    /// Fully encoded object record (no references).
    Leaf(Vec<u8>),
    Array(Vec<usize>),
    Dict(Vec<usize>, Vec<usize>),
}

struct Flattener {
    nodes: Vec<Node>,
    leaves: HashMap<Vec<u8>, usize>,
}

impl Flattener {
    fn leaf(&mut self, bytes: Vec<u8>) -> usize {
        if let Some(&id) = self.leaves.get(&bytes) {
            return id;
        }
        let id = self.nodes.len();
        self.leaves.insert(bytes.clone(), id);
        self.nodes.push(Node::Leaf(bytes));
        id
    }

    fn add(&mut self, value: &Plist) -> usize {
        match value {
            Plist::Array(items) => {
                let id = self.nodes.len();
                self.nodes.push(Node::Array(Vec::new()));
                let refs: Vec<usize> = items.iter().map(|v| self.add(v)).collect();
                self.nodes[id] = Node::Array(refs);
                id
            }
            Plist::Dict(entries) => {
                let id = self.nodes.len();
                self.nodes.push(Node::Dict(Vec::new(), Vec::new()));
                let keys: Vec<usize> = entries
                    .iter()
                    .map(|(k, _)| self.leaf(encode_string(k)))
                    .collect();
                let vals: Vec<usize> = entries.iter().map(|(_, v)| self.add(v)).collect();
                self.nodes[id] = Node::Dict(keys, vals);
                id
            }
            other => self.leaf(encode_scalar(other)),
        }
    }
}

fn push_marker_len(out: &mut Vec<u8>, high: u8, len: usize) {
    if len < 15 {
        out.push(high | len as u8);
    } else {
        out.push(high | 0x0F);
        out.extend(encode_int(len as i64));
    }
}

fn encode_int(v: i64) -> Vec<u8> {
    if v < 0 {
        let mut out = vec![0x13];
        out.extend(v.to_be_bytes());
        out
    } else if v <= 0xFF {
        vec![0x10, v as u8]
    } else if v <= 0xFFFF {
        let mut out = vec![0x11];
        out.extend((v as u16).to_be_bytes());
        out
    } else if v <= 0xFFFF_FFFF {
        let mut out = vec![0x12];
        out.extend((v as u32).to_be_bytes());
        out
    } else {
        let mut out = vec![0x13];
        out.extend(v.to_be_bytes());
        out
    }
}

fn encode_string(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if s.is_ascii() {
        push_marker_len(&mut out, 0x50, s.len());
        out.extend(s.as_bytes());
    } else {
        let units: Vec<u16> = s.encode_utf16().collect();
        push_marker_len(&mut out, 0x60, units.len());
        for u in units {
            out.extend(u.to_be_bytes());
        }
    }
    out
}

fn encode_scalar(value: &Plist) -> Vec<u8> {
    match value {
        Plist::Bool(false) => vec![0x08],
        Plist::Bool(true) => vec![0x09],
        Plist::Integer(v) => encode_int(*v),
        Plist::Real(v) => {
            let mut out = vec![0x23];
            out.extend(v.to_be_bytes());
            out
        }
        Plist::Date(v) => {
            let mut out = vec![0x33];
            out.extend(v.to_be_bytes());
            out
        }
        Plist::String(s) => encode_string(s),
        Plist::Data(d) => {
            let mut out = Vec::new();
            push_marker_len(&mut out, 0x40, d.len());
            out.extend(d);
            out
        }
        Plist::Uid(v) => {
            let v = *v;
            if v <= 0xFF {
                vec![0x80, v as u8]
            } else if v <= 0xFFFF {
                let mut out = vec![0x81];
                out.extend((v as u16).to_be_bytes());
                out
            } else if v <= 0xFFFF_FFFF {
                let mut out = vec![0x83];
                out.extend((v as u32).to_be_bytes());
                out
            } else {
                let mut out = vec![0x87];
                out.extend(v.to_be_bytes());
                out
            }
        }
        Plist::Array(_) | Plist::Dict(_) => unreachable!("containers are flattened"),
    }
}

fn byte_width(max: u64) -> u8 {
    if max <= 0xFF {
        1
    } else if max <= 0xFFFF {
        2
    } else if max <= 0xFFFF_FFFF {
        4
    } else {
        8
    }
}

fn push_sized(out: &mut Vec<u8>, v: u64, width: u8) {
    let bytes = v.to_be_bytes();
    out.extend(&bytes[8 - width as usize..]);
}

/// Serialize `root` as a `bplist00` document.
///
/// Equal scalars (strings, numbers, UIDs, data) are stored once, as
/// CoreFoundation does. Containers are never shared.
pub fn to_bytes(root: &Plist) -> Vec<u8> {
    let mut f = Flattener {
        nodes: Vec::new(),
        leaves: HashMap::new(),
    };
    let top = f.add(root);
    let count = f.nodes.len();
    let ref_size = byte_width(count.saturating_sub(1) as u64);

    let mut out = MAGIC.to_vec();
    let mut offsets = Vec::with_capacity(count);
    for node in &f.nodes {
        offsets.push(out.len() as u64);
        match node {
            Node::Leaf(bytes) => out.extend(bytes),
            Node::Array(refs) => {
                push_marker_len(&mut out, 0xA0, refs.len());
                for r in refs {
                    push_sized(&mut out, *r as u64, ref_size);
                }
            }
            Node::Dict(keys, vals) => {
                push_marker_len(&mut out, 0xD0, keys.len());
                for r in keys.iter().chain(vals) {
                    push_sized(&mut out, *r as u64, ref_size);
                }
            }
        }
    }
    let table_offset = out.len() as u64;
    let offset_size = byte_width(offsets.last().copied().unwrap_or(0));
    for o in &offsets {
        push_sized(&mut out, *o, offset_size);
    }
    out.extend([0u8; 6]);
    out.push(offset_size);
    out.push(ref_size);
    out.extend((count as u64).to_be_bytes());
    out.extend((top as u64).to_be_bytes());
    out.extend(table_offset.to_be_bytes());
    out
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

struct Reader<'a> {
    buf: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
    visiting: Vec<bool>,
    nodes: usize,
}

fn bad(msg: impl Into<String>) -> Error {
    Error::Plist(msg.into())
}

fn read_be(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0u64, |acc, b| (acc << 8) | *b as u64)
}

impl<'a> Reader<'a> {
    fn slice(&self, start: usize, len: usize) -> Result<&'a [u8], Error> {
        let end = start
            .checked_add(len)
            .ok_or_else(|| bad("length overflow"))?;
        if end > self.buf.len() - TRAILER_LEN {
            return Err(bad(format!("object at {start} runs past the object area")));
        }
        Ok(&self.buf[start..end])
    }

    fn byte(&self, at: usize) -> Result<u8, Error> {
        Ok(self.slice(at, 1)?[0])
    }

    /// Returns (length, offset of the payload).
    fn length(&self, at: usize, low: u8) -> Result<(usize, usize), Error> {
        if low != 0x0F {
            return Ok((low as usize, at + 1));
        }
        let m = self.byte(at + 1)?;
        if m & 0xF0 != 0x10 {
            return Err(bad(format!("bad length marker {m:#04x} at {at}")));
        }
        let width = 1usize << (m & 0x0F);
        if width > 8 {
            return Err(bad("length integer too wide"));
        }
        let v = read_be(self.slice(at + 2, width)?);
        let len = usize::try_from(v).map_err(|_| bad("length too large"))?;
        if len > self.buf.len() {
            return Err(bad(format!("length {len} exceeds document size")));
        }
        Ok((len, at + 2 + width))
    }

    fn read_ref(&self, at: usize) -> Result<usize, Error> {
        let v = read_be(self.slice(at, self.ref_size)?);
        let r = usize::try_from(v).map_err(|_| bad("reference too large"))?;
        if r >= self.offsets.len() {
            return Err(bad(format!("reference {r} out of range")));
        }
        Ok(r)
    }

    fn object(&mut self, index: usize, depth: usize) -> Result<Plist, Error> {
        if depth > MAX_DEPTH {
            return Err(bad("nesting too deep"));
        }
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(bad("too many values"));
        }
        if self.visiting[index] {
            return Err(bad(format!("reference cycle through object {index}")));
        }
        let at = self.offsets[index];
        let marker = self.byte(at)?;
        let (high, low) = (marker & 0xF0, marker & 0x0F);
        let value = match high {
            0x00 => match marker {
                0x08 => Plist::Bool(false),
                0x09 => Plist::Bool(true),
                _ => return Err(bad(format!("unsupported marker {marker:#04x}"))),
            },
            0x10 => {
                let width = 1usize << low;
                let bytes = self.slice(at + 1, width)?;
                let v = match width {
                    1 | 2 | 4 => read_be(bytes) as i64,
                    8 => i64::from_be_bytes(bytes.try_into().unwrap()),
                    16 => {
                        let v = i128::from_be_bytes(bytes.try_into().unwrap());
                        i64::try_from(v).map_err(|_| bad("128-bit integer out of range"))?
                    }
                    _ => return Err(bad(format!("bad integer width {width}"))),
                };
                Plist::Integer(v)
            }
            0x20 => match low {
                2 => Plist::Real(
                    f32::from_be_bytes(self.slice(at + 1, 4)?.try_into().unwrap()) as f64,
                ),
                3 => Plist::Real(f64::from_be_bytes(
                    self.slice(at + 1, 8)?.try_into().unwrap(),
                )),
                _ => return Err(bad("bad real width")),
            },
            0x30 if marker == 0x33 => Plist::Date(f64::from_be_bytes(
                self.slice(at + 1, 8)?.try_into().unwrap(),
            )),
            0x40 => {
                let (len, start) = self.length(at, low)?;
                Plist::Data(self.slice(start, len)?.to_vec())
            }
            0x50 => {
                let (len, start) = self.length(at, low)?;
                let bytes = self.slice(start, len)?;
                if !bytes.is_ascii() {
                    return Err(bad("non-ASCII byte in ASCII string"));
                }
                Plist::String(String::from_utf8(bytes.to_vec()).expect("ascii"))
            }
            0x60 => {
                let (len, start) = self.length(at, low)?;
                let bytes =
                    self.slice(start, len.checked_mul(2).ok_or_else(|| bad("overflow"))?)?;
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                Plist::String(String::from_utf16(&units).map_err(|_| bad("invalid UTF-16"))?)
            }
            0x80 => {
                let width = low as usize + 1;
                if width > 8 {
                    return Err(bad("UID too wide"));
                }
                Plist::Uid(read_be(self.slice(at + 1, width)?))
            }
            0xA0 => {
                let (len, start) = self.length(at, low)?;
                self.slice(
                    start,
                    len.checked_mul(self.ref_size)
                        .ok_or_else(|| bad("overflow"))?,
                )?;
                self.visiting[index] = true;
                let mut items = Vec::with_capacity(len.min(4096));
                for i in 0..len {
                    let r = self.read_ref(start + i * self.ref_size)?;
                    items.push(self.object(r, depth + 1)?);
                }
                self.visiting[index] = false;
                Plist::Array(items)
            }
            0xD0 => {
                let (len, start) = self.length(at, low)?;
                let total = len
                    .checked_mul(2 * self.ref_size)
                    .ok_or_else(|| bad("overflow"))?;
                self.slice(start, total)?;
                self.visiting[index] = true;
                let mut entries = Vec::with_capacity(len.min(4096));
                for i in 0..len {
                    let kr = self.read_ref(start + i * self.ref_size)?;
                    let vr = self.read_ref(start + (len + i) * self.ref_size)?;
                    let key = match self.object(kr, depth + 1)? {
                        Plist::String(s) => s,
                        other => return Err(bad(format!("non-string dictionary key {other:?}"))),
                    };
                    entries.push((key, self.object(vr, depth + 1)?));
                }
                self.visiting[index] = false;
                Plist::Dict(entries)
            }
            _ => return Err(bad(format!("unsupported marker {marker:#04x}"))),
        };
        Ok(value)
    }
}

/// Parse a `bplist00` document.
pub fn from_bytes(buf: &[u8]) -> Result<Plist, Error> {
    if buf.len() < MAGIC.len() + TRAILER_LEN || &buf[..6] != b"bplist" {
        return Err(bad("not a binary property list"));
    }
    if &buf[6..8] != b"00" {
        return Err(bad("unsupported binary plist version"));
    }
    let t = &buf[buf.len() - TRAILER_LEN..];
    let offset_size = t[6] as usize;
    let ref_size = t[7] as usize;
    let count = read_be(&t[8..16]);
    let top = read_be(&t[16..24]);
    let table = read_be(&t[24..32]);
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) {
        return Err(bad("bad trailer integer sizes"));
    }
    let area_end = (buf.len() - TRAILER_LEN) as u64;
    if count == 0 || top >= count || table < MAGIC.len() as u64 || table > area_end {
        return Err(bad("bad trailer"));
    }
    let count = usize::try_from(count).map_err(|_| bad("too many objects"))?;
    let table = table as usize;
    let table_len = count
        .checked_mul(offset_size)
        .ok_or_else(|| bad("offset table overflow"))?;
    if table + table_len > buf.len() - TRAILER_LEN {
        return Err(bad("offset table runs past trailer"));
    }
    let mut offsets = Vec::with_capacity(count);
    for i in 0..count {
        let start = table + i * offset_size;
        let off = read_be(&buf[start..start + offset_size]);
        if off < MAGIC.len() as u64 || off >= table as u64 {
            return Err(bad(format!("object {i} offset {off} out of range")));
        }
        offsets.push(off as usize);
    }
    let mut r = Reader {
        buf,
        offsets,
        ref_size,
        visiting: vec![false; count],
        nodes: 0,
    };
    r.object(top as usize, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_all_types() {
        let v = Plist::Dict(vec![
            ("b".into(), Plist::Bool(true)),
            ("f".into(), Plist::Bool(false)),
            ("i".into(), Plist::Integer(0)),
            ("i2".into(), Plist::Integer(300)),
            ("i4".into(), Plist::Integer(70_000)),
            ("i8".into(), Plist::Integer(1 << 40)),
            ("neg".into(), Plist::Integer(-5)),
            ("r".into(), Plist::Real(1.5)),
            ("d".into(), Plist::Date(12.25)),
            ("s".into(), Plist::String("hello".into())),
            ("long".into(), Plist::String("x".repeat(40))),
            ("u".into(), Plist::String("caf\u{e9} \u{1F600}".into())),
            ("data".into(), Plist::Data(vec![0, 1, 2, 255])),
            ("uid".into(), Plist::Uid(7)),
            ("uid2".into(), Plist::Uid(70_000)),
            (
                "a".into(),
                Plist::Array(vec![Plist::Integer(1), Plist::String("s".into())]),
            ),
            ("empty".into(), Plist::Dict(vec![])),
        ]);
        let bytes = to_bytes(&v);
        assert!(bytes.starts_with(b"bplist00"));
        assert_eq!(from_bytes(&bytes).unwrap(), v);
    }

    #[test]
    fn scalars_are_shared() {
        let v = Plist::Array(vec![Plist::String("same".into()); 3]);
        let bytes = to_bytes(&v);
        // array + one string = 2 objects
        assert_eq!(read_be(&bytes[bytes.len() - 24..bytes.len() - 16]), 2);
    }

    #[test]
    fn many_objects_use_wide_refs() {
        let v = Plist::Array((0..1000).map(Plist::Integer).collect());
        let bytes = to_bytes(&v);
        assert_eq!(bytes[bytes.len() - 25], 2, "ref size");
        assert_eq!(from_bytes(&bytes).unwrap(), v);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert!(from_bytes(b"").is_err());
        assert!(from_bytes(b"bplist00").is_err());
        let bytes = to_bytes(&Plist::Array(vec![Plist::String("abc".into())]));
        for cut in 0..bytes.len() {
            let _ = from_bytes(&bytes[..cut]); // must not panic
        }
        let mut corrupt = bytes.clone();
        let n = corrupt.len();
        corrupt[n - 9] = 0xFF; // table offset
        assert!(from_bytes(&corrupt).is_err());
    }

    #[test]
    fn rejects_cycles() {
        // Hand-built: object 0 is an array containing itself.
        let mut b = b"bplist00".to_vec();
        b.extend([0xA1, 0x00]); // array of 1, ref 0
        let table = b.len() as u64;
        b.push(8); // offset of object 0
        b.extend([0u8; 6]);
        b.push(1);
        b.push(1);
        b.extend(1u64.to_be_bytes());
        b.extend(0u64.to_be_bytes());
        b.extend(table.to_be_bytes());
        let err = from_bytes(&b).unwrap_err();
        assert!(err.to_string().contains("cycle"), "{err}");
    }

    #[test]
    fn fuzz_mutations_do_not_panic() {
        let bytes = to_bytes(&Plist::Dict(vec![
            (
                "k".into(),
                Plist::Array(vec![Plist::Uid(1), Plist::Data(vec![1; 20])]),
            ),
            ("s".into(), Plist::String("\u{e9}".repeat(20))),
        ]));
        let mut seed = 0x1234_5678_u32;
        for _ in 0..5000 {
            let mut m = bytes.clone();
            for _ in 0..3 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let i = seed as usize % m.len();
                m[i] = (seed >> 8) as u8;
            }
            let _ = from_bytes(&m);
        }
    }
}
