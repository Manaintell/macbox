//! BOMStore container: reader (any tree depth) and writer.
//!
//! Adapted from `crates/macbox-publish/src/car.rs` (same repository, MIT OR
//! Apache-2.0): `Bom`, `BomBuilder`, `tree_header`, `leaf_block`. The reader was
//! generalised to descend multi-level B+ trees (Apple's large catalogs have
//! internal RENDITIONS/FACETKEYS nodes, see docs/research/publish-car-format.md
//! §2.3); the writer was generalised to emit more than one leaf.

use crate::{err, Result};

pub fn be16(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .ok_or_else(|| err(format!("truncated (be16 at {o})")))
}
pub fn be32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| err(format!("truncated (be32 at {o})")))
}
pub fn le16(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| err(format!("truncated (le16 at {o})")))
}
pub fn le32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| err(format!("truncated (le32 at {o})")))
}
pub fn le64(b: &[u8], o: usize) -> Result<u64> {
    b.get(o..o + 8)
        .map(|s| u64::from_le_bytes(s.try_into().unwrap()))
        .ok_or_else(|| err(format!("truncated (le64 at {o})")))
}
pub fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

pub struct Bom<'a> {
    data: &'a [u8],
    index: Vec<(u32, u32)>,
    pub vars: Vec<(String, u32)>,
}

impl<'a> Bom<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        if data.len() < 32 || &data[..8] != b"BOMStore" {
            return Err(err("not a BOMStore file"));
        }
        let idx_off = be32(data, 16)? as usize;
        let var_off = be32(data, 24)? as usize;
        let n = be32(data, idx_off)? as usize;
        if n > data.len() / 8 {
            return Err(err("BOM index count out of range"));
        }
        let index = (0..n)
            .map(|i| Ok((be32(data, idx_off + 4 + 8 * i)?, be32(data, idx_off + 8 + 8 * i)?)))
            .collect::<Result<_>>()?;
        let nv = be32(data, var_off)? as usize;
        let mut vars = Vec::new();
        let mut p = var_off + 4;
        for _ in 0..nv.min(4096) {
            let id = be32(data, p)?;
            let l = *data.get(p + 4).ok_or_else(|| err("BOM vars truncated"))? as usize;
            let name = data.get(p + 5..p + 5 + l).ok_or_else(|| err("BOM vars truncated"))?;
            vars.push((String::from_utf8_lossy(name).into_owned(), id));
            p += 5 + l;
        }
        Ok(Bom { data, index, vars })
    }

    pub fn block(&self, id: u32) -> Result<&'a [u8]> {
        let (a, l) = *self
            .index
            .get(id as usize)
            .ok_or_else(|| err(format!("BOM block {id} out of range")))?;
        self.data
            .get(a as usize..a as usize + l as usize)
            .ok_or_else(|| err(format!("BOM block {id} truncated")))
    }

    pub fn has_var(&self, name: &str) -> bool {
        self.vars.iter().any(|(n, _)| n == name)
    }

    pub fn var_block(&self, name: &str) -> Result<&'a [u8]> {
        let id = self.vars.iter().find(|(n, _)| n == name).map(|(_, id)| *id);
        self.block(id.ok_or_else(|| err(format!("BOM var {name} missing")))?)
    }

    /// All (key, value) pairs of a named tree, in leaf order. Descends from the
    /// root through internal nodes (first child each time) to the leftmost leaf,
    /// then follows forward links. Inline-key trees (BITMAPKEYS) return the u32
    /// key as 4 big-endian bytes.
    #[allow(clippy::type_complexity)]
    pub fn tree(&self, name: &str) -> Result<Vec<(&'a [u8], &'a [u8])>> {
        let t = self.var_block(name)?;
        if t.len() < 21 || &t[..4] != b"tree" {
            return Err(err(format!("{name} is not a BOM tree")));
        }
        let inline_keys = t[20] != 0;
        let mut node_id = be32(t, 8)?;
        for depth in 0.. {
            let node = self.block(node_id)?;
            if be16(node, 0)? == 1 {
                break;
            }
            if be16(node, 2)? == 0 || depth > 64 {
                return Err(err(format!("{name}: bad internal node")));
            }
            // Internal node: entries are (child block, key block); descend left.
            node_id = be32(node, 12)?;
        }
        let mut out = Vec::new();
        let mut leaves = 0;
        loop {
            let node = self.block(node_id)?;
            let count = be16(node, 2)? as usize;
            let fwd = be32(node, 4)?;
            for i in 0..count {
                let v = be32(node, 12 + 8 * i)?;
                let k = be32(node, 16 + 8 * i)?;
                let key: &[u8] = if inline_keys {
                    // key bytes live in the node itself
                    &node[16 + 8 * i..20 + 8 * i]
                } else {
                    self.block(k)?
                };
                out.push((key, self.block(v)?));
            }
            leaves += 1;
            if fwd == 0 || leaves > 1_000_000 {
                break;
            }
            node_id = fwd;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

pub const TREE_BLOCK_SIZE: u32 = 4096;
const BOM_FIRST_BLOCK: usize = 512;
const BOM_ALIGN: usize = 16;
const BOM_INDEX_SLOTS: usize = 256;
const BOM_INDEX_TAIL: usize = 20;

#[derive(Default)]
pub struct BomBuilder {
    /// Block `i + 1`.
    blocks: Vec<Vec<u8>>,
}

impl BomBuilder {
    pub fn alloc(&mut self) -> u32 {
        self.blocks.push(Vec::new());
        self.blocks.len() as u32
    }
    pub fn push(&mut self, data: Vec<u8>) -> u32 {
        self.blocks.push(data);
        self.blocks.len() as u32
    }
    pub fn set(&mut self, id: u32, data: Vec<u8>) {
        self.blocks[id as usize - 1] = data;
    }

    /// Key/value tree over already-pushed key and value blocks. `entries` =
    /// (value block, key block, key bytes), sorted by key bytes. Single leaf
    /// (the writer targets test catalogs; internal-node semantics for CoreUI's
    /// binary search are not reproduced), so at most 500 entries.
    pub fn tree(&mut self, entries: &[(u32, u32, Vec<u8>)]) -> Result<u32> {
        if entries.len() > 500 {
            return Err(err("writer supports at most 500 entries per tree"));
        }
        let tree = self.alloc();
        let leaf = self.alloc();
        let fixed = entries
            .first()
            .map(|e| e.2.len())
            .filter(|l| entries.iter().all(|e| e.2.len() == *l));
        let key_len_field = fixed.map(|l| l as u32).unwrap_or(u32::MAX);
        let pairs: Vec<(u32, u32)> = entries.iter().map(|e| (e.0, e.1)).collect();
        let copy: Option<Vec<u8>> =
            fixed.map(|_| entries.iter().flat_map(|e| e.2.iter().copied()).collect());
        self.set(leaf, node_block(true, &pairs, 0, 0, TREE_BLOCK_SIZE, copy.as_deref()));
        self.set(tree, tree_header(leaf, TREE_BLOCK_SIZE, entries.len() as u32, false, key_len_field));
        Ok(tree)
    }

    /// Inline-u32-key tree (BITMAPKEYS shape: isPathInternal = 1, blockSize 1024).
    pub fn inline_tree(&mut self, entries: &[(u32, u32)]) -> u32 {
        let tree = self.alloc();
        let leaf = self.alloc();
        self.set(tree, tree_header(leaf, 1024, entries.len() as u32, true, 0));
        let size = (12 + entries.len() * 8 + 4).max(1024) as u32;
        self.set(leaf, node_block(true, entries, 0, 0, size, None));
        tree
    }

    /// Lay out the file as Apple does: 32-byte header, zeros to 512, blocks in
    /// ID order at 16-byte boundaries, vars table, block index.
    pub fn finish(self, vars: &[(&str, u32)]) -> Vec<u8> {
        let mut out = vec![0u8; BOM_FIRST_BLOCK];
        let mut addrs = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            pad_to(&mut out, BOM_ALIGN);
            addrs.push((out.len() as u32, b.len() as u32));
            out.extend_from_slice(b);
        }
        pad_to(&mut out, BOM_ALIGN);
        let var_off = out.len();
        out.extend_from_slice(&(vars.len() as u32).to_be_bytes());
        for (name, id) in vars {
            out.extend_from_slice(&id.to_be_bytes());
            out.push(name.len() as u8);
            out.extend_from_slice(name.as_bytes());
        }
        let var_len = out.len() - var_off;
        pad_to(&mut out, BOM_ALIGN);
        let idx_off = out.len();
        let slots = (self.blocks.len() + 1).div_ceil(BOM_INDEX_SLOTS).max(1) * BOM_INDEX_SLOTS;
        out.extend_from_slice(&(slots as u32).to_be_bytes());
        out.extend_from_slice(&[0u8; 8]);
        for (a, l) in &addrs {
            out.extend_from_slice(&a.to_be_bytes());
            out.extend_from_slice(&l.to_be_bytes());
        }
        out.resize(out.len() + (slots - 1 - addrs.len()) * 8 + BOM_INDEX_TAIL, 0);
        let idx_len = out.len() - idx_off;
        let mut h = Vec::with_capacity(32);
        h.extend_from_slice(b"BOMStore");
        for x in [1u32, self.blocks.len() as u32, idx_off as u32, idx_len as u32, var_off as u32, var_len as u32] {
            h.extend_from_slice(&x.to_be_bytes());
        }
        out[..32].copy_from_slice(&h);
        out
    }
}

/// `tree` header, 29 bytes big-endian.
fn tree_header(child: u32, block_size: u32, path_count: u32, internal: bool, key_len: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(29);
    v.extend_from_slice(b"tree");
    v.extend_from_slice(&1u32.to_be_bytes());
    v.extend_from_slice(&child.to_be_bytes());
    v.extend_from_slice(&block_size.to_be_bytes());
    v.extend_from_slice(&path_count.to_be_bytes());
    v.push(u8::from(internal));
    v.extend_from_slice(&key_len.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes());
    v
}

/// Tree node: `u16 isLeaf, u16 count, u32 forward, u32 backward`, then
/// `count × {u32 value, u32 key}`. Fixed-length-key leaves carry `u32 0` and a
/// copy of every key (publish-car-format.md §2.3).
fn node_block(leaf: bool, entries: &[(u32, u32)], fwd: u32, back: u32, block_size: u32, key_copy: Option<&[u8]>) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&u16::from(leaf).to_be_bytes());
    v.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    v.extend_from_slice(&fwd.to_be_bytes());
    v.extend_from_slice(&back.to_be_bytes());
    for (val, key) in entries {
        v.extend_from_slice(&val.to_be_bytes());
        v.extend_from_slice(&key.to_be_bytes());
    }
    let mut total = (block_size as usize).max(v.len() + 4);
    if let Some(keys) = key_copy {
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(keys);
        total += keys.len();
    }
    v.resize(total.max(v.len()), 0);
    v
}

fn pad_to(v: &mut Vec<u8>, align: usize) {
    let n = v.len().div_ceil(align) * align;
    v.resize(n, 0);
}
