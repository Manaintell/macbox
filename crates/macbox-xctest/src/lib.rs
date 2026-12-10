//! macbox-xctest: build the XCTest configuration file WebDriverAgent needs,
//! without macOS or Xcode.
//!
//! XCTest's runner reads `XCTestConfigurationFilePath`, a binary
//! `NSKeyedArchiver` archive of the private class `XCTestConfiguration`.
//! This crate writes and reads that file in pure Rust:
//!
//! - [`bplist`]: a bounds-checked binary property list (`bplist00`) writer
//!   and reader.
//! - [`archive`]: an `NSKeyedArchiver` encoder/decoder over a generic
//!   [`Value`] model (NSString, NSNumber, NSData, NSArray, NSSet,
//!   NSDictionary, NSURL, NSUUID, NSNull and arbitrary classes).
//! - [`XcTestConfiguration`], [`encode`] and [`decode`]: the typed schema.
//!
//! ```
//! use macbox_xctest::{decode, encode, XcTestConfiguration};
//!
//! let session = [0x42; 16];
//! let cfg = XcTestConfiguration::standalone_wda(
//!     "/private/var/containers/Bundle/Application/UUID/WebDriverAgentRunner-Runner.app",
//!     session,
//! );
//! let bytes = encode(&cfg);
//! assert!(bytes.starts_with(b"bplist00"));
//! assert_eq!(decode(&bytes).unwrap(), cfg);
//! ```
//!
//! See docs/XCTEST.md for the schema, its sources and what is unverified.

pub mod archive;
pub mod bplist;
mod config;

pub use archive::{Class, Field, Value};
pub use config::{
    decode, default_aggregate_statistics, encode, file_url, format_uuid, parse_uuid,
    random_session_id, XcTestConfiguration, AUTOMATION_FRAMEWORK_IOS17,
    AUTOMATION_FRAMEWORK_LEGACY, CLASS_XCTEST_CONFIGURATION, CLASS_XCT_CAPABILITIES,
    DEFAULT_IDE_CAPABILITIES,
};

use std::fmt;

/// Errors from parsing or interpreting an archive.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The bytes are not a valid binary property list.
    Plist(String),
    /// The plist is not a valid keyed archive.
    Archive(String),
    /// The archive does not match the `XCTestConfiguration` schema.
    Schema(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Plist(m) => write!(f, "binary plist: {m}"),
            Error::Archive(m) => write!(f, "keyed archive: {m}"),
            Error::Schema(m) => write!(f, "XCTestConfiguration: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias for this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;
