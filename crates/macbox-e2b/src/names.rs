//! Naming and scoping of checkpoints.
//!
//! E2B snapshots carry no user metadata: the request is `{name, memory}` and the
//! answer `{snapshotID, names}` (`SandboxSnapshotRequest`, `SnapshotInfo`). So the
//! scope and age live in the snapshot name, and every macbox snapshot is named
//!
//! ```text
//! macbox-<tag>-<created_unix_secs>-<checkpoint>
//! ```
//!
//! - `tag`: the caller's team/project scope, `[a-z0-9]{1,20}` (no hyphen, so the name
//!   parses unambiguously). List, restore and cleanup only ever touch their own tag.
//! - `created`: seconds since the Unix epoch, for TTL cleanup without local state.
//! - `checkpoint`: `[a-z0-9][a-z0-9-]{0,39}`.
//!
//! E2B shows the name as `<team-slug>/<name>:<build-tag>`; [`parse_snapshot_name`]
//! accepts either form.

use crate::error::{E2bError, Result};

/// Prefix of every snapshot name this crate creates.
pub const PREFIX: &str = "macbox-";

/// A validated team/project scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectTag(String);

impl ProjectTag {
    /// Validate `[a-z0-9]{1,20}`.
    pub fn new(tag: &str) -> Result<Self> {
        let ok = !tag.is_empty()
            && tag.len() <= 20
            && tag
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if ok {
            Ok(ProjectTag(tag.to_string()))
        } else {
            Err(E2bError::Invalid(format!(
                "project tag {tag:?}: use 1-20 characters from a-z and 0-9"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ProjectTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Validate a checkpoint name: `[a-z0-9][a-z0-9-]{0,39}`.
pub fn validate_checkpoint_name(name: &str) -> Result<()> {
    let b = name.as_bytes();
    let ok = !b.is_empty()
        && b.len() <= 40
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if ok {
        Ok(())
    } else {
        Err(E2bError::Invalid(format!(
            "checkpoint name {name:?}: use 1-40 characters from a-z, 0-9 and '-', starting with a letter or digit"
        )))
    }
}

/// `macbox-<tag>-<created>-<name>`.
pub fn snapshot_name(tag: &ProjectTag, created_unix: u64, name: &str) -> Result<String> {
    validate_checkpoint_name(name)?;
    Ok(format!("{PREFIX}{}-{created_unix}-{name}", tag.as_str()))
}

/// A parsed macbox snapshot name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedName {
    pub tag: String,
    pub created_unix: u64,
    pub checkpoint: String,
}

/// Parse `macbox-<tag>-<created>-<name>`, also inside `<team>/<...>:<build-tag>`.
/// Returns `None` for anything else (other tools' snapshots, older formats).
pub fn parse_snapshot_name(full: &str) -> Option<ParsedName> {
    let base = full.rsplit('/').next()?;
    let base = base.split(':').next()?;
    let rest = base.strip_prefix(PREFIX)?;
    let (tag, rest) = rest.split_once('-')?;
    let (created, name) = rest.split_once('-')?;
    ProjectTag::new(tag).ok()?;
    if created.is_empty() || !created.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    validate_checkpoint_name(name).ok()?;
    Some(ParsedName {
        tag: tag.to_string(),
        created_unix: created.parse().ok()?,
        checkpoint: name.to_string(),
    })
}

/// Seconds since the Unix epoch.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let t = ProjectTag::new("proj42").unwrap();
        let n = snapshot_name(&t, 1_765_000_000, "ready-1").unwrap();
        assert_eq!(n, "macbox-proj42-1765000000-ready-1");
        let want = ParsedName {
            tag: "proj42".into(),
            created_unix: 1_765_000_000,
            checkpoint: "ready-1".into(),
        };
        assert_eq!(parse_snapshot_name(&n), Some(want.clone()));
        assert_eq!(
            parse_snapshot_name(&format!("some-team/{n}:default")),
            Some(want)
        );
    }

    #[test]
    fn rejects_foreign_and_bad_names() {
        assert_eq!(parse_snapshot_name("macbox-notes-snap-1765000000000"), None);
        assert_eq!(parse_snapshot_name("other-x-1-y"), None);
        assert_eq!(parse_snapshot_name("abc123:default"), None);
        assert!(ProjectTag::new("Has-Upper").is_err());
        assert!(ProjectTag::new("with-dash").is_err());
        assert!(ProjectTag::new("").is_err());
        assert!(validate_checkpoint_name("-x").is_err());
        assert!(validate_checkpoint_name("UP").is_err());
        assert!(validate_checkpoint_name(&"a".repeat(41)).is_err());
    }
}
