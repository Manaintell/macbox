//! car-extract: read every rendition of a compiled asset catalog (`Assets.car`)
//! and write it out as loose files plus a manifest that runtimes without
//! CoreUI (Darling's Cocotron AppKit and UIKit) can load. Also writes small
//! catalogs with images and colours for tests (`writer`).

pub mod assetutil;
pub mod bom;
pub mod car;
pub mod codec;
pub mod extract;
pub mod writer;

#[derive(Debug)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
pub fn err(m: impl Into<String>) -> Error {
    Error(m.into())
}
