//! Raw LZVN instruction-stream decoder (no `bvxn` block header).
//!
//! Ported from carfile-go `codec/lzvn/lzvn.go` @ fd018181 (MIT, Copyright (c)
//! 2026 devcxm; see ../../THIRD_PARTY.md). Opcode table: literal (0xe0-0xef),
//! match (0xf0-0xff), small/medium/large distance (combined literal+match),
//! previous distance (kind 6), nop (0x0e, 0x16), end of stream (0x06 + 7 bytes).

use crate::{err, Result};

pub fn decode_up_to(src: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut dst: Vec<u8> = Vec::with_capacity(limit);
    let mut off = 0usize;
    let mut dist = 0usize;
    fn mat(dst: &mut Vec<u8>, dist: usize, len: usize, limit: usize) -> Result<()> {
        if dist == 0 || dist > dst.len() {
            return Err(err(format!("lzvn: bad distance {dist} at {}", dst.len())));
        }
        if dst.len() + len > limit {
            return Err(err("lzvn: match exceeds output"));
        }
        for _ in 0..len {
            let b = dst[dst.len() - dist];
            dst.push(b);
        }
        Ok(())
    }
    loop {
        let op = *src.get(off).ok_or_else(|| err("lzvn: no end marker"))?;
        match op {
            0x06 => return Ok(dst),
            0x0e | 0x16 => off += 1,
            0xe0 => {
                let len = *src.get(off + 1).ok_or_else(|| err("lzvn: trunc"))? as usize + 16;
                let lit = src.get(off + 2..off + 2 + len).ok_or_else(|| err("lzvn: trunc lit"))?;
                dst.extend_from_slice(lit);
                off += 2 + len;
            }
            0xe1..=0xef => {
                let len = (op & 0x0f) as usize;
                let lit = src.get(off + 1..off + 1 + len).ok_or_else(|| err("lzvn: trunc lit"))?;
                dst.extend_from_slice(lit);
                off += 1 + len;
            }
            0xf0 => {
                let len = *src.get(off + 1).ok_or_else(|| err("lzvn: trunc"))? as usize + 16;
                off += 2;
                mat(&mut dst, dist, len, limit)?;
            }
            0xf1..=0xff => {
                off += 1;
                mat(&mut dst, dist, (op & 0x0f) as usize, limit)?;
            }
            0xa0..=0xbf => {
                let p = u16::from_le_bytes([
                    *src.get(off + 1).ok_or_else(|| err("lzvn: trunc"))?,
                    *src.get(off + 2).ok_or_else(|| err("lzvn: trunc"))?,
                ]);
                let lit_len = ((op >> 3) & 3) as usize;
                let m_len = ((((op & 7) as u16) << 2) | (p & 3)) as usize + 3;
                dist = ((p >> 2) & 0x3fff) as usize;
                let lit = src.get(off + 3..off + 3 + lit_len).ok_or_else(|| err("lzvn: trunc"))?;
                dst.extend_from_slice(lit);
                off += 3 + lit_len;
                mat(&mut dst, dist, m_len, limit)?;
            }
            _ if combined(op) => {
                let kind = op & 7;
                let lit_len = (op >> 6) as usize;
                let m_len = ((op >> 3) & 7) as usize + 3;
                let n = match kind {
                    0..=5 => {
                        dist = (((op & 7) as usize) << 8) | *src.get(off + 1).ok_or_else(|| err("lzvn: trunc"))? as usize;
                        2
                    }
                    6 => 1,
                    _ => {
                        dist = u16::from_le_bytes([
                            *src.get(off + 1).ok_or_else(|| err("lzvn: trunc"))?,
                            *src.get(off + 2).ok_or_else(|| err("lzvn: trunc"))?,
                        ]) as usize;
                        3
                    }
                };
                let lit = src.get(off + n..off + n + lit_len).ok_or_else(|| err("lzvn: trunc"))?;
                dst.extend_from_slice(lit);
                off += n + lit_len;
                mat(&mut dst, dist, m_len, limit)?;
            }
            _ => return Err(err(format!("lzvn: undefined opcode {op:#x} at {off}"))),
        }
        if dst.len() > limit {
            return Err(err("lzvn: output exceeds limit"));
        }
    }
}

fn combined(op: u8) -> bool {
    let ok = op <= 0x6f || (0x80..=0x9f).contains(&op) || (0xc0..=0xcf).contains(&op);
    ok && !(op & 7 == 6 && op < 0x46) && op != 0x06 && op != 0x0e && op != 0x16
}
