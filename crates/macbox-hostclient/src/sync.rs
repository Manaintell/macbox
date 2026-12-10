//! Incremental upload of a local project tree to a host workspace.
//!
//! 1. [`collect`] walks the project, hashing each file (SHA-256). Symlinks are dereferenced
//!    when their target stays inside the project (the host accepts no symlinks); a symlink
//!    pointing outside is an error, so nothing outside the project is ever uploaded.
//! 2. The manifest goes to `POST /v1/workspaces/:id/manifest`; the host answers with the
//!    paths it lacks (and deletes stale ones).
//! 3. [`TarWriter`] packs only those files into plain ustar archives (pax `path` records for
//!    long names), split into batches below the host's `max_upload_bytes`.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{HostError, Result};
use crate::types::{ManifestEntry, ManifestRequest};

/// Directory / file names skipped by default: VCS data, build outputs and per-user Xcode
/// state that the host does not need and that change on every build.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".build",
    "build",
    "DerivedData",
    "xcuserdata",
    ".DS_Store",
    ".macbox",
    "*.xcuserstate",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    /// Relative path with `/` separators (the path on the host).
    pub rel: String,
    /// Where the bytes come from (the resolved target for dereferenced symlinks).
    pub source: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub executable: bool,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn excluded(name: &str, excludes: &[String]) -> bool {
    excludes.iter().any(|e| match e.strip_prefix('*') {
        Some(suffix) => name.ends_with(suffix),
        None => name == e,
    })
}

#[cfg(unix)]
fn is_exec(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_exec(_: &std::fs::Metadata) -> bool {
    false
}

/// Walks `root` and returns its files sorted by path, each under `prefix` (use `""` for a
/// project, or `"MyApp.app"` to upload a bundle under its own name).
pub fn collect(root: &Path, prefix: &str, excludes: &[String]) -> Result<Vec<LocalFile>> {
    let canon_root = std::fs::canonicalize(root)
        .map_err(|e| HostError::invalid(format!("cannot open {}: {e}", root.display())))?;
    if !canon_root.is_dir() {
        return Err(HostError::invalid(format!(
            "{} is not a directory",
            root.display()
        )));
    }
    let mut out = Vec::new();
    let mut active = HashSet::new();
    active.insert(canon_root.clone());
    walk(
        &canon_root,
        &canon_root,
        prefix.trim_matches('/'),
        excludes,
        &mut active,
        &mut out,
    )?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    let mut seen = HashSet::new();
    for f in &out {
        if !seen.insert(f.rel.as_str()) {
            return Err(HostError::invalid(format!(
                "duplicate path {} after resolving symlinks",
                f.rel
            )));
        }
    }
    Ok(out)
}

fn walk(
    root: &Path,
    dir: &Path,
    rel: &str,
    excludes: &[String],
    active: &mut HashSet<PathBuf>,
    out: &mut Vec<LocalFile>,
) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().into_string().map_err(|n| {
            HostError::invalid(format!("non-UTF-8 file name {:?} in {}", n, dir.display()))
        })?;
        if excluded(&name, excludes) {
            continue;
        }
        if name.contains('\\') {
            return Err(HostError::invalid(format!(
                "file name with a backslash is not supported: {name}"
            )));
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let path = e.path();
        let lmeta = std::fs::symlink_metadata(&path)?;
        let (target, meta) = if lmeta.file_type().is_symlink() {
            let t = std::fs::canonicalize(&path).map_err(|err| {
                HostError::invalid(format!("dangling symlink {child_rel}: {err}"))
            })?;
            if !t.starts_with(root) {
                return Err(HostError::invalid(format!(
                    "symlink {child_rel} points outside the project ({}); the host accepts no symlinks, \
                     so only in-project targets can be uploaded (copied)",
                    t.display()
                )));
            }
            let m = std::fs::metadata(&t)?;
            (t, m)
        } else {
            (path.clone(), lmeta)
        };
        if meta.is_dir() {
            let canon = std::fs::canonicalize(&target)?;
            if !active.insert(canon.clone()) {
                return Err(HostError::invalid(format!("symlink loop at {child_rel}")));
            }
            walk(root, &target, &child_rel, excludes, active, out)?;
            active.remove(&canon);
        } else if meta.is_file() {
            out.push(LocalFile {
                sha256: sha256_file(&target)?,
                size: meta.len(),
                executable: is_exec(&meta),
                source: target,
                rel: child_rel,
            });
        }
        // Sockets, FIFOs and devices are skipped.
    }
    Ok(())
}

pub fn manifest(files: &[LocalFile], delete_stale: bool) -> ManifestRequest {
    ManifestRequest {
        files: files
            .iter()
            .map(|f| ManifestEntry {
                path: f.rel.clone(),
                size: f.size,
                sha256: f.sha256.clone(),
            })
            .collect(),
        delete_stale: Some(delete_stale),
    }
}

/// Bytes one file occupies in an archive from [`TarWriter`] (pax header included when
/// needed).
pub fn archive_cost(f: &LocalFile) -> u64 {
    let pax = if needs_pax(&f.rel) {
        512 + pad(pax_record("path", &f.rel).len() as u64)
    } else {
        0
    };
    pax + 512 + pad(f.size)
}

fn pad(n: u64) -> u64 {
    n.div_ceil(512) * 512
}

/// Groups files into upload batches whose archives stay within `max_bytes`.
pub fn batches<'a>(files: &[&'a LocalFile], max_bytes: u64) -> Result<Vec<Vec<&'a LocalFile>>> {
    let budget = max_bytes.saturating_sub(1024); // end-of-archive blocks
    let mut out: Vec<Vec<&LocalFile>> = Vec::new();
    let mut cur = Vec::new();
    let mut used = 0u64;
    for f in files {
        let c = archive_cost(f);
        if c > budget {
            return Err(HostError::invalid(format!(
                "{} ({} bytes) does not fit in one upload of at most {max_bytes} bytes; \
                 raise --max-upload-bytes on the host",
                f.rel, f.size
            )));
        }
        if used + c > budget && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            used = 0;
        }
        used += c;
        cur.push(*f);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

fn needs_pax(path: &str) -> bool {
    path.len() > 100 || !path.is_ascii()
}

fn pax_record(key: &str, value: &str) -> Vec<u8> {
    // "<len> key=value\n" where len counts itself.
    let rest = format!(" {key}={value}\n");
    let mut len = rest.len() + 1;
    while len.to_string().len() + rest.len() != len {
        len = len.to_string().len() + rest.len();
    }
    format!("{len}{rest}").into_bytes()
}

/// Minimal POSIX ustar writer: regular files only, pax `path` records for long or
/// non-ASCII names, mode 0644/0755, uid/gid 0, mtime 0 (the host sets its own times).
#[derive(Default)]
pub struct TarWriter {
    buf: Vec<u8>,
}

impl TarWriter {
    pub fn new() -> Self {
        Self::default()
    }

    fn header(name: &str, size: u64, mode: u32, typeflag: u8) -> [u8; 512] {
        let mut h = [0u8; 512];
        let n = name.as_bytes();
        h[..n.len().min(100)].copy_from_slice(&n[..n.len().min(100)]);
        let oct = |v: u64, width: usize| format!("{:0w$o}\0", v, w = width - 1);
        h[100..108].copy_from_slice(oct(mode as u64, 8).as_bytes());
        h[108..116].copy_from_slice(oct(0, 8).as_bytes());
        h[116..124].copy_from_slice(oct(0, 8).as_bytes());
        h[124..136].copy_from_slice(oct(size, 12).as_bytes());
        h[136..148].copy_from_slice(oct(0, 12).as_bytes());
        h[148..156].copy_from_slice(b"        ");
        h[156] = typeflag;
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        h
    }

    fn push_data(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
        let p = (512 - data.len() % 512) % 512;
        self.buf.resize(self.buf.len() + p, 0);
    }

    /// Appends a regular file. Sizes above 8 GiB (ustar's octal limit) are rejected.
    pub fn append(&mut self, path: &str, data: &[u8], executable: bool) -> Result<()> {
        if path.is_empty()
            || path.starts_with('/')
            || path.split('/').any(|c| c == ".." || c.is_empty())
        {
            return Err(HostError::invalid(format!("invalid archive path {path:?}")));
        }
        if data.len() as u64 >= 8 << 30 {
            return Err(HostError::invalid(format!(
                "{path} is too large for a ustar entry"
            )));
        }
        let name = if needs_pax(path) {
            let rec = pax_record("path", path);
            self.buf.extend_from_slice(&Self::header(
                "PaxHeader/macbox",
                rec.len() as u64,
                0o644,
                b'x',
            ));
            self.push_data(&rec);
            // ASCII fallback name for readers that ignore pax.
            let tail: String = path
                .chars()
                .rev()
                .take(90)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            tail.chars()
                .map(|c| if c.is_ascii() { c } else { '_' })
                .collect::<String>()
        } else {
            path.to_string()
        };
        self.buf.extend_from_slice(&Self::header(
            &name,
            data.len() as u64,
            if executable { 0o755 } else { 0o644 },
            b'0',
        ));
        self.push_data(data);
        Ok(())
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.buf.resize(self.buf.len() + 1024, 0);
        self.buf
    }
}

/// Builds the archive for one batch, re-checking each file's hash so a file edited after
/// the manifest was computed is not uploaded under a stale hash.
pub fn archive(files: &[&LocalFile]) -> Result<Vec<u8>> {
    let mut w = TarWriter::new();
    for f in files {
        let data = std::fs::read(&f.source)?;
        if hex(&Sha256::digest(&data)) != f.sha256 {
            return Err(HostError::invalid(format!(
                "{} changed during upload; retry",
                f.rel
            )));
        }
        w.append(&f.rel, &data, f.executable)?;
    }
    Ok(w.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("App/Sources")).unwrap();
        std::fs::create_dir_all(p.join(".git")).unwrap();
        std::fs::create_dir_all(p.join("App.xcodeproj/xcuserdata")).unwrap();
        std::fs::write(p.join("App/Sources/main.swift"), "print(1)\n").unwrap();
        std::fs::write(p.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(p.join("App.xcodeproj/project.pbxproj"), "{}").unwrap();
        std::fs::write(p.join("App.xcodeproj/xcuserdata/x"), "user").unwrap();
        std::fs::write(p.join("UserInterfaceState.xcuserstate"), "u").unwrap();
        d
    }

    #[test]
    fn collect_skips_excludes_and_hashes() {
        let d = tree();
        let ex: Vec<String> = DEFAULT_EXCLUDES.iter().map(|s| s.to_string()).collect();
        let files = collect(d.path(), "", &ex).unwrap();
        let rels: Vec<_> = files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(
            rels,
            ["App.xcodeproj/project.pbxproj", "App/Sources/main.swift"]
        );
        assert_eq!(files[1].size, 9);
        assert_eq!(files[1].sha256, hex(&Sha256::digest(b"print(1)\n")));
        let m = manifest(&files, true);
        assert_eq!(m.files.len(), 2);
        assert_eq!(m.delete_stale, Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_inside_are_copied_outside_are_rejected() {
        let d = tree();
        let p = d.path();
        std::os::unix::fs::symlink("App/Sources", p.join("Linked")).unwrap();
        std::os::unix::fs::symlink("../App.xcodeproj/project.pbxproj", p.join("App/pbx")).unwrap();
        let files = collect(p, "", &[]).unwrap();
        let rels: Vec<_> = files.iter().map(|f| f.rel.as_str()).collect();
        assert!(rels.contains(&"Linked/main.swift"));
        assert!(rels.contains(&"App/pbx"));
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), p.join("leak")).unwrap();
        let e = collect(p, "", &[]).unwrap_err().to_string();
        assert!(e.contains("points outside the project"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_are_detected() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        std::os::unix::fs::symlink("..", d.path().join("a/up")).unwrap();
        assert!(collect(d.path(), "", &[])
            .unwrap_err()
            .to_string()
            .contains("loop"));
    }

    #[test]
    fn pax_record_length_counts_itself() {
        for v in ["a", &"x".repeat(91), &"y".repeat(200), &"z".repeat(990)] {
            let r = pax_record("path", v);
            let s = String::from_utf8(r.clone()).unwrap();
            let (n, _) = s.split_once(' ').unwrap();
            assert_eq!(n.parse::<usize>().unwrap(), r.len(), "{s}");
        }
    }

    #[test]
    fn batches_respect_budget() {
        let f = |rel: &str, size| LocalFile {
            rel: rel.into(),
            source: PathBuf::new(),
            size,
            sha256: String::new(),
            executable: false,
        };
        let a = f("a", 3000);
        let b = f("b", 3000);
        let c = f("c", 100);
        let all = [&a, &b, &c];
        let bs = batches(&all, 1024 + 512 * 8 + 1024).unwrap();
        assert_eq!(bs.len(), 2);
        assert!(batches(&all, 2048).is_err());
    }

    /// Cross-checks the writer against the system tar (bsdtar on macOS, GNU tar on Linux).
    #[test]
    fn system_tar_reads_our_archives() {
        let tar = ["/usr/bin/tar", "/bin/tar"]
            .into_iter()
            .find(|p| Path::new(p).exists());
        let Some(tar) = tar else {
            eprintln!("no system tar; skipping");
            return;
        };
        let long = format!("{}/deep/file.txt", "d".repeat(120));
        let mut w = TarWriter::new();
        w.append("App/main.swift", b"print(1)\n", false).unwrap();
        w.append("scripts/run.sh", b"#!/bin/sh\necho hi\n", true)
            .unwrap();
        w.append(&long, b"long", false).unwrap();
        w.append("caf\u{e9}.txt", b"unicode", false).unwrap();
        let data = w.finish();
        let d = tempfile::tempdir().unwrap();
        let archive = d.path().join("a.tar");
        std::fs::write(&archive, &data).unwrap();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let st = std::process::Command::new(tar)
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success());
        assert_eq!(
            std::fs::read_to_string(out.join("App/main.swift")).unwrap(),
            "print(1)\n"
        );
        assert_eq!(std::fs::read_to_string(out.join(&long)).unwrap(), "long");
        assert_eq!(
            std::fs::read_to_string(out.join("caf\u{e9}.txt")).unwrap(),
            "unicode"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(out.join("scripts/run.sh"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o111, 0o111);
        }
        assert!(TarWriter::new().append("../x", b"", false).is_err());
    }
}
