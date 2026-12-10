//! Bearer-token authentication.
//!
//! Tokens are never stored or logged in plaintext. The daemon keeps only SHA-256 hashes, and a
//! presented token is hashed and compared against every known hash in constant time.
//!
//! Sources (see [`TokenStore::from_env`]):
//! - `MACBOXD_TOKENS_FILE`: one `<sha256-hex> [label]` per line; `#` comments and blank lines
//!   are ignored. Generate a hash with `printf %s "$TOKEN" | sha256sum`.
//! - `MACBOXD_TOKEN`: a single plaintext token (label `default`), hashed at startup. The
//!   binaries load tokens with [`TokenStore::from_env_scrubbed`], which removes the variable
//!   from the process environment before any thread starts, so the builds the daemon runs
//!   (cargo build scripts, npm scripts, SwiftPM manifests: code from client projects) do not
//!   inherit it. Code running as the same Unix user may still read the environment the daemon
//!   was *started* with (e.g. `ps -E` / `/proc/<pid>/environ`), so the tokens file is the
//!   safer source: it holds only hashes.

use std::path::Path;

use macbox_core::{Error, Result};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// The environment variable holding a single plaintext token (label `default`).
pub const TOKEN_ENV: &str = "MACBOXD_TOKEN";

/// The identity a request authenticated as. The label is the "owner" of sessions and builds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Principal {
    /// Token label from the tokens file (or `default` / `insecure-dev`).
    pub owner: String,
}

#[derive(Clone)]
struct Entry {
    hash: [u8; 32],
    label: String,
}

/// The set of accepted token hashes.
#[derive(Clone, Default)]
pub struct TokenStore {
    entries: Vec<Entry>,
}

impl std::fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print hashes either: they are offline-guessable for weak tokens.
        f.debug_struct("TokenStore")
            .field("tokens", &self.entries.len())
            .finish()
    }
}

/// SHA-256 of `token`.
pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Lowercase hex encoding.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

fn valid_label(l: &str) -> bool {
    !l.is_empty()
        && l.len() <= 64
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c))
}

impl TokenStore {
    /// An empty store (accepts nothing).
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of configured tokens.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no tokens are configured.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Add a plaintext token (it is hashed immediately).
    pub fn add_plaintext(&mut self, token: &str, label: &str) -> Result<()> {
        if token.trim().len() < 16 {
            return Err(Error::Config(
                "MACBOXD_TOKEN must be at least 16 characters".into(),
            ));
        }
        self.add_hash(hash_token(token.trim()), label)
    }

    fn add_hash(&mut self, hash: [u8; 32], label: &str) -> Result<()> {
        if !valid_label(label) {
            return Err(Error::Config(format!(
                "token label '{label}' must be 1-64 chars of [A-Za-z0-9-_.@]"
            )));
        }
        self.entries.push(Entry {
            hash,
            label: label.to_string(),
        });
        Ok(())
    }

    /// Parse a tokens file body: `<sha256-hex> [label]` per line.
    pub fn parse_file_contents(text: &str) -> Result<Self> {
        let mut store = Self::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let hex = parts.next().unwrap_or_default().to_ascii_lowercase();
            let Some(hash) = parse_hex32(&hex) else {
                // Do not echo the line: it might be a plaintext token pasted by mistake.
                return Err(Error::Config(format!(
                    "tokens file line {}: expected a 64-character sha256 hex hash",
                    n + 1
                )));
            };
            let label = parts
                .next()
                .map(str::to_string)
                .unwrap_or_else(|| format!("token{}", n + 1));
            if parts.next().is_some() {
                return Err(Error::Config(format!(
                    "tokens file line {}: expected '<hash> [label]'",
                    n + 1
                )));
            }
            store
                .add_hash(hash, &label)
                .map_err(|e| Error::Config(format!("tokens file line {}: {e}", n + 1)))?;
        }
        Ok(store)
    }

    /// Load a tokens file.
    pub fn load_file(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error::Config(format!("cannot read tokens file {}: {e}", path.display()))
        })?;
        Self::parse_file_contents(&text)
    }

    /// Build the store from `MACBOXD_TOKENS_FILE` and/or `MACBOXD_TOKEN` (both may be set).
    ///
    /// This leaves `MACBOXD_TOKEN` in the environment, where every child process inherits
    /// it; programs should use [`from_env_scrubbed`](Self::from_env_scrubbed) instead.
    pub fn from_env() -> Result<Self> {
        Self::from_env_with(TOKEN_ENV, false)
    }

    /// Like [`from_env`](Self::from_env), then remove `MACBOXD_TOKEN` from the process
    /// environment so no child process (builds run client project code) inherits the
    /// plaintext token.
    ///
    /// Call it before starting any other thread (in particular before building the tokio
    /// runtime): changing the environment while another thread reads it is not thread-safe
    /// on all platforms.
    pub fn from_env_scrubbed() -> Result<Self> {
        Self::from_env_with(TOKEN_ENV, true)
    }

    fn from_env_with(token_var: &str, scrub: bool) -> Result<Self> {
        let mut store = match std::env::var_os("MACBOXD_TOKENS_FILE") {
            Some(p) if !p.is_empty() => Self::load_file(Path::new(&p))?,
            _ => Self::new(),
        };
        let tok = std::env::var(token_var);
        if scrub {
            std::env::remove_var(token_var);
        }
        if let Ok(tok) = tok {
            if !tok.is_empty() {
                store.add_plaintext(&tok, "default")?;
            }
        }
        Ok(store)
    }

    /// Check a presented plaintext token. Every entry is compared (no early exit) so timing
    /// does not reveal which entry matched.
    pub fn verify(&self, token: &str) -> Option<Principal> {
        let h = hash_token(token);
        let mut found: Option<&Entry> = None;
        for e in &self.entries {
            if bool::from(e.hash.ct_eq(&h)) && found.is_none() {
                found = Some(e);
            }
        }
        found.map(|e| Principal {
            owner: e.label.clone(),
        })
    }
}

/// Extract the token from an `Authorization: Bearer <token>` header value.
pub fn bearer(header: &str) -> Option<&str> {
    let (scheme, rest) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let t = rest.trim();
    (!t.is_empty()).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let tok = "s3cret-token-value-123";
        let file = format!(
            "# comment\n\n{} alice\n{}\n",
            to_hex(&hash_token(tok)),
            to_hex(&hash_token("other-token-0000000"))
        );
        let s = TokenStore::parse_file_contents(&file).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s.verify(tok).unwrap().owner, "alice");
        assert_eq!(s.verify("other-token-0000000").unwrap().owner, "token4");
        assert!(s.verify("nope").is_none());
        assert!(!format!("{s:?}").contains(&to_hex(&hash_token(tok))));
    }

    #[test]
    fn bad_files() {
        let e = TokenStore::parse_file_contents("plaintext-token-pasted\n")
            .unwrap_err()
            .to_string();
        assert!(!e.contains("plaintext-token-pasted"), "{e}");
        let h = to_hex(&hash_token("x"));
        assert!(TokenStore::parse_file_contents(&format!("{h} a b")).is_err());
        assert!(TokenStore::parse_file_contents(&format!("{h} bad/label")).is_err());
        assert!(TokenStore::parse_file_contents(&format!("{} ok", h.to_uppercase())).is_ok());
    }

    #[test]
    fn plaintext_and_bearer() {
        let mut s = TokenStore::new();
        assert!(s.add_plaintext("short", "default").is_err());
        s.add_plaintext("0123456789abcdef", "default").unwrap();
        assert!(s.verify("0123456789abcdef").is_some());
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer  abc "), Some("abc"));
        assert_eq!(bearer("Basic abc"), None);
        assert_eq!(bearer("Bearer "), None);
    }

    #[test]
    fn scrubbed_env_token_is_hashed_then_removed() {
        // A variable private to this test, so parallel tests never see it.
        let var = "MACBOXD_TEST_SCRUB_TOKEN_7f3a";
        std::env::set_var(var, "scrub-me-0123456789abcdef");
        let store = TokenStore::from_env_with(var, true).unwrap();
        assert_eq!(
            store.verify("scrub-me-0123456789abcdef").unwrap().owner,
            "default"
        );
        assert!(
            std::env::var_os(var).is_none(),
            "token left in the environment"
        );
        // Children spawned afterwards do not inherit it.
        let out = std::process::Command::new("/usr/bin/env").output().unwrap();
        assert!(!String::from_utf8_lossy(&out.stdout).contains(var));
        // Without scrubbing the variable stays (documented behaviour of `from_env`).
        std::env::set_var(var, "keep-me-0123456789abcdef");
        TokenStore::from_env_with(var, false).unwrap();
        assert!(std::env::var_os(var).is_some());
        std::env::remove_var(var);
    }
}
