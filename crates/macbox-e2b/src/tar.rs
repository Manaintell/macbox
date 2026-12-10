//! Minimal ustar writer for uploading directory trees (app bundles, runtime
//! scripts) in one request. Regular files, directories and symlinks; modes kept,
//! owner 0, paths up to 255 bytes via the ustar `prefix` field.

use std::path::Path;

use crate::error::{E2bError, Result};

/// An in-memory tar archive being built.
#[derive(Debug, Default)]
pub struct TarBuilder {
    buf: Vec<u8>,
    entries: usize,
}

const BLOCK: usize = 512;

impl TarBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of entries added so far.
    pub fn len(&self) -> usize {
        self.entries
    }

    /// True if nothing was added.
    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// Add a file from memory.
    pub fn add_bytes(
        &mut self,
        archive_path: &str,
        data: &[u8],
        mode: u32,
        mtime: u64,
    ) -> Result<()> {
        self.header(archive_path, b'0', mode, data.len() as u64, mtime, "")?;
        self.buf.extend_from_slice(data);
        let pad = (BLOCK - data.len() % BLOCK) % BLOCK;
        self.buf.extend(std::iter::repeat_n(0u8, pad));
        self.entries += 1;
        Ok(())
    }

    /// Add a directory entry.
    pub fn add_dir_entry(&mut self, archive_path: &str, mode: u32, mtime: u64) -> Result<()> {
        let p = format!("{}/", archive_path.trim_end_matches('/'));
        self.header(&p, b'5', mode, 0, mtime, "")?;
        self.entries += 1;
        Ok(())
    }

    /// Add a symlink entry.
    pub fn add_symlink(&mut self, archive_path: &str, target: &str, mtime: u64) -> Result<()> {
        if target.len() > 100 {
            return Err(E2bError::Invalid(format!(
                "symlink target too long for ustar: {target}"
            )));
        }
        self.header(archive_path, b'2', 0o777, 0, mtime, target)?;
        self.entries += 1;
        Ok(())
    }

    /// Add a local file or directory tree under `archive_path`. `skip` gets each
    /// path relative to `local` and returns true to leave it out.
    pub fn add_path(
        &mut self,
        local: &Path,
        archive_path: &str,
        skip: &dyn Fn(&Path) -> bool,
    ) -> Result<()> {
        self.add_rec(local, local, archive_path.trim_end_matches('/'), skip)
    }

    fn add_rec(
        &mut self,
        root: &Path,
        p: &Path,
        archive_path: &str,
        skip: &dyn Fn(&Path) -> bool,
    ) -> Result<()> {
        let rel = p.strip_prefix(root).unwrap_or(p);
        if !rel.as_os_str().is_empty() && skip(rel) {
            return Ok(());
        }
        let md = std::fs::symlink_metadata(p)?;
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mode = file_mode(&md);
        if md.file_type().is_symlink() {
            let target = std::fs::read_link(p)?;
            return self.add_symlink(archive_path, &target.to_string_lossy(), mtime);
        }
        if md.is_dir() {
            self.add_dir_entry(archive_path, mode, mtime)?;
            let mut kids: Vec<_> = std::fs::read_dir(p)?.collect::<std::io::Result<Vec<_>>>()?;
            kids.sort_by_key(|e| e.file_name());
            for k in kids {
                let name = k.file_name().to_string_lossy().into_owned();
                self.add_rec(root, &k.path(), &format!("{archive_path}/{name}"), skip)?;
            }
            return Ok(());
        }
        let data = std::fs::read(p)?;
        self.add_bytes(archive_path, &data, mode, mtime)
    }

    /// Finish with the two zero blocks and return the archive.
    pub fn finish(mut self) -> Vec<u8> {
        self.buf.extend(std::iter::repeat_n(0u8, BLOCK * 2));
        self.buf
    }

    fn header(
        &mut self,
        path: &str,
        kind: u8,
        mode: u32,
        size: u64,
        mtime: u64,
        link: &str,
    ) -> Result<()> {
        let path = path.trim_start_matches('/');
        let (prefix, name) = split_path(path)?;
        let mut h = [0u8; BLOCK];
        put(&mut h[0..100], name.as_bytes());
        put_octal(&mut h[100..108], u64::from(mode & 0o7777));
        put_octal(&mut h[108..116], 0);
        put_octal(&mut h[116..124], 0);
        put_octal(&mut h[124..136], size);
        put_octal(&mut h[136..148], mtime);
        h[148..156].copy_from_slice(b"        ");
        h[156] = kind;
        put(&mut h[157..257], link.as_bytes());
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        put(&mut h[345..500], prefix.as_bytes());
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        let ck = format!("{sum:06o}\0 ");
        h[148..156].copy_from_slice(ck.as_bytes());
        self.buf.extend_from_slice(&h);
        Ok(())
    }
}

#[cfg(unix)]
fn file_mode(md: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    md.permissions().mode()
}

#[cfg(not(unix))]
fn file_mode(md: &std::fs::Metadata) -> u32 {
    if md.is_dir() {
        0o755
    } else {
        0o644
    }
}

fn split_path(path: &str) -> Result<(&str, &str)> {
    if path.len() <= 100 {
        return Ok(("", path));
    }
    // Split at a '/' so that prefix <= 155 and name <= 100.
    for (i, c) in path.char_indices().rev() {
        if c == '/' && i <= 155 && path.len() - i - 1 <= 100 {
            return Ok((&path[..i], &path[i + 1..]));
        }
    }
    Err(E2bError::Invalid(format!(
        "path too long for ustar: {path}"
    )))
}

fn put(dst: &mut [u8], src: &[u8]) {
    let n = src.len().min(dst.len());
    dst[..n].copy_from_slice(&src[..n]);
}

fn put_octal(dst: &mut [u8], v: u64) {
    let s = format!("{:0width$o}", v, width = dst.len() - 1);
    put(dst, s.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_checksum_and_layout() {
        let mut t = TarBuilder::new();
        t.add_bytes("a/b.txt", b"hi", 0o755, 0).unwrap();
        let buf = t.finish();
        assert_eq!(buf.len(), 512 * 4);
        assert_eq!(&buf[0..7], b"a/b.txt");
        assert_eq!(&buf[100..107], b"0000755");
        assert_eq!(&buf[124..135], b"00000000002");
        assert_eq!(buf[156], b'0');
        assert_eq!(&buf[257..263], b"ustar\0");
        assert_eq!(&buf[512..514], b"hi");
        let mut h = buf[..512].to_vec();
        let stored = std::str::from_utf8(&h[148..154]).unwrap().to_string();
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        assert_eq!(u32::from_str_radix(&stored, 8).unwrap(), sum);
    }

    #[test]
    fn long_paths_use_prefix() {
        let long = format!("{}/{}", "d".repeat(120), "f".repeat(90));
        assert_eq!(split_path(&long).unwrap(), (&long[..120], &long[121..]));
        assert!(split_path(&"x".repeat(300)).is_err());
    }

    #[test]
    fn walks_tree_and_skips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("App.app/Contents/MacOS")).unwrap();
        std::fs::write(dir.path().join("App.app/Contents/MacOS/App"), b"bin").unwrap();
        std::fs::create_dir_all(dir.path().join("App.app/screenshots")).unwrap();
        std::fs::write(dir.path().join("App.app/screenshots/x.png"), b"png").unwrap();
        let mut t = TarBuilder::new();
        t.add_path(&dir.path().join("App.app"), "App.app", &|p| {
            p.starts_with("screenshots")
        })
        .unwrap();
        // App.app/, Contents/, MacOS/, App
        assert_eq!(t.len(), 4);
    }
}
