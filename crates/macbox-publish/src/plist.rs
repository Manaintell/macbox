//! A small, dependency-light property-list model with an order-preserving XML
//! reader/writer and a read-only `bplist00` (binary) reader.
//!
//! Why our own: macbox-publish rewrites `Info.plist` files (DT* stamps, icon keys),
//! reads `version.plist`/`SystemVersion.plist`/`SDKSettings.plist` from the user's
//! Xcode, and reads the XML plist embedded in a `.mobileprovision`. We need:
//!
//! * **Key order preserved** — a stamped Info.plist should diff cleanly against the
//!   input (only the stamped keys change). [`Dict`] is a `Vec` of pairs, not a map.
//! * **Exact round-trips** of every plist type: `dict`, `array`, `string`,
//!   `integer`, `real`, `true`/`false`, `date`, `data`.
//! * **Binary input**: `SDKSettings.plist` in Apple SDKs is `bplist00` (observed:
//!   `/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk/SDKSettings.plist`
//!   starts with `bplist00`), and Xcode-built Info.plists are commonly binary. We
//!   only *read* binary; we always *write* XML (xtool itself writes XML Info.plists:
//!   xtool@27c3022 Sources/PackLib/Packer.swift:212-214 `format: .xml`).
//!
//! Format references:
//! * XML: Apple's DTD `http://www.apple.com/DTDs/PropertyList-1.0.dtd` (element names
//!   `plist dict key array string integer real true false date data`).
//!   Writer layout (header, tab indentation, `<true/>`, empty `<array/>`/`<dict/>`)
//!   matches what `plutil`/CoreFoundation emit, e.g. the observed
//!   `/System/Applications/Calculator.app/Contents/version.plist`.
//! * Dates: ISO 8601 UTC `YYYY-MM-DDTHH:MM:SSZ` (CoreFoundation's XML date form).
//! * Binary: CoreFoundation `CFBinaryPList.c` layout (header `bplist00`, object
//!   table, offset table, 32-byte trailer; markers 0x0_ null/bool, 0x1_ int, 0x2_ real,
//!   0x33 date (f64 seconds since 2001-01-01), 0x4_ data, 0x5_ ASCII, 0x6_ UTF-16BE,
//!   0x8_ UID, 0xA_ array, 0xD_ dict). The layout is from CoreFoundation's
//!   `CFBinaryPList.c` (not re-fetched for this module); this reader was verified
//!   instead against the host: 87 real `bplist00` files under /System (incl.
//!   `SDKSettings.plist`) parse, re-serialize to XML, and are identical to the original
//!   under `plutil -convert xml1` (oracle run in the module author's scratch harness;
//!   the 388-file run included 301 XML plists, all identical too).

use std::fmt::Write as _;

use macbox_core::{Error, Result};

/// One property-list value.
#[derive(Debug, Clone, PartialEq)]
pub enum PlistValue {
    String(String),
    Integer(i64),
    Real(f64),
    Bool(bool),
    /// ISO 8601 UTC, canonical `YYYY-MM-DDTHH:MM:SSZ`. Kept as text so it round-trips
    /// byte-exactly; use [`parse_date`] / [`format_date`] to convert.
    Date(String),
    Data(Vec<u8>),
    Array(Vec<PlistValue>),
    Dict(Dict),
}

/// An insertion-ordered dictionary (plist `<dict>`). Keys are unique.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dict(Vec<(String, PlistValue)>);

impl Dict {
    pub fn new() -> Self {
        Dict(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&PlistValue> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut PlistValue> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Convenience: the string value at `key`, if it is a string.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(PlistValue::as_str)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Insert or replace. An existing key keeps its position; a new key is appended.
    /// Returns the previous value.
    pub fn insert(
        &mut self,
        key: impl Into<String>,
        value: impl Into<PlistValue>,
    ) -> Option<PlistValue> {
        let key = key.into();
        let value = value.into();
        if let Some(slot) = self.get_mut(&key) {
            return Some(std::mem::replace(slot, value));
        }
        self.0.push((key, value));
        None
    }

    pub fn remove(&mut self, key: &str) -> Option<PlistValue> {
        let idx = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(idx).1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(k, _)| k.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &PlistValue)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn into_vec(self) -> Vec<(String, PlistValue)> {
        self.0
    }

    /// Build from pairs. Errors on a duplicate key (plists cannot hold one).
    pub fn from_pairs(pairs: Vec<(String, PlistValue)>) -> Result<Self> {
        let mut d = Dict::new();
        for (k, v) in pairs {
            if d.contains_key(&k) {
                return Err(perr(format!("duplicate dict key '{k}'")));
            }
            d.0.push((k, v));
        }
        Ok(d)
    }
}

impl PlistValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            PlistValue::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            PlistValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            PlistValue::Integer(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_real(&self) -> Option<f64> {
        match self {
            PlistValue::Real(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_date(&self) -> Option<&str> {
        match self {
            PlistValue::Date(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_data(&self) -> Option<&[u8]> {
        match self {
            PlistValue::Data(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<PlistValue>> {
        match self {
            PlistValue::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<PlistValue>> {
        match self {
            PlistValue::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            PlistValue::Dict(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_dict_mut(&mut self) -> Option<&mut Dict> {
        match self {
            PlistValue::Dict(d) => Some(d),
            _ => None,
        }
    }

    /// The plist element name of this value (for error messages).
    pub fn kind(&self) -> &'static str {
        match self {
            PlistValue::String(_) => "string",
            PlistValue::Integer(_) => "integer",
            PlistValue::Real(_) => "real",
            PlistValue::Bool(_) => "bool",
            PlistValue::Date(_) => "date",
            PlistValue::Data(_) => "data",
            PlistValue::Array(_) => "array",
            PlistValue::Dict(_) => "dict",
        }
    }

    /// Serialize as a complete XML plist document (Apple header + DOCTYPE).
    pub fn to_xml(&self) -> String {
        to_xml(self)
    }
}

impl From<&str> for PlistValue {
    fn from(s: &str) -> Self {
        PlistValue::String(s.to_string())
    }
}
impl From<String> for PlistValue {
    fn from(s: String) -> Self {
        PlistValue::String(s)
    }
}
impl From<bool> for PlistValue {
    fn from(b: bool) -> Self {
        PlistValue::Bool(b)
    }
}
impl From<i64> for PlistValue {
    fn from(i: i64) -> Self {
        PlistValue::Integer(i)
    }
}
impl From<f64> for PlistValue {
    fn from(r: f64) -> Self {
        PlistValue::Real(r)
    }
}
impl From<Vec<PlistValue>> for PlistValue {
    fn from(a: Vec<PlistValue>) -> Self {
        PlistValue::Array(a)
    }
}
impl From<Dict> for PlistValue {
    fn from(d: Dict) -> Self {
        PlistValue::Dict(d)
    }
}

fn perr(msg: impl std::fmt::Display) -> Error {
    Error::Config(format!("plist: {msg}"))
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Parse a plist from raw bytes: `bplist00` binary or XML (UTF-8, optional BOM).
pub fn parse(bytes: &[u8]) -> Result<PlistValue> {
    if bytes.starts_with(b"bplist") {
        return parse_binary(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|e| perr(format!("not UTF-8 XML: {e}")))?;
    parse_xml(text)
}

/// Read and parse a plist file (binary or XML).
pub fn read_file(path: &std::path::Path) -> Result<PlistValue> {
    let bytes =
        std::fs::read(path).map_err(|e| Error::NotFound(format!("{}: {e}", path.display())))?;
    parse(&bytes).map_err(|e| perr(format!("{}: {e}", path.display())))
}

/// Parse an XML plist document. The root may be wrapped in `<plist>` (normal) or be
/// a bare value element.
pub fn parse_xml(text: &str) -> Result<PlistValue> {
    if text.as_bytes().starts_with(b"bplist") {
        return Err(perr(
            "input is a binary plist (bplist00); use plist::parse on the raw bytes",
        ));
    }
    let mut p = XmlParser {
        s: text.strip_prefix('\u{feff}').unwrap_or(text),
        pos: 0,
    };
    p.skip_misc()?;
    let value = if p.peek_starts("<plist") {
        let tag = p.read_tag()?;
        if tag.name != "plist" || tag.closing {
            return Err(p.err("expected <plist>"));
        }
        if tag.self_closing {
            return Err(p.err("empty <plist/> has no root value"));
        }
        p.skip_misc()?;
        let v = p.parse_value()?;
        p.skip_misc()?;
        p.expect_close("plist")?;
        v
    } else {
        p.parse_value()?
    };
    p.skip_misc()?;
    if p.pos != p.s.len() {
        return Err(p.err("trailing content after root element"));
    }
    Ok(value)
}

/// Serialize as an XML plist document in CoreFoundation's layout.
pub fn to_xml(value: &PlistValue) -> String {
    let mut out = String::with_capacity(256);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
    );
    out.push_str("<plist version=\"1.0\">\n");
    write_value(&mut out, value, 0);
    out.push_str("</plist>\n");
    out
}

// ---------------------------------------------------------------------------
// XML writer
// ---------------------------------------------------------------------------

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push('\t');
    }
}

/// Escape text content. CoreFoundation escapes `&`, `<` and `>`; quotes are legal in
/// element content and left alone.
pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            _ => o.push(c),
        }
    }
    o
}

fn format_real(r: f64) -> String {
    if r.is_nan() {
        "nan".into()
    } else if r.is_infinite() {
        if r > 0.0 {
            "+infinity".into()
        } else {
            "-infinity".into()
        }
    } else {
        // Rust's Display is the shortest string that round-trips, without exponent.
        format!("{r}")
    }
}

fn write_value(out: &mut String, v: &PlistValue, depth: usize) {
    indent(out, depth);
    match v {
        PlistValue::String(s) => {
            let _ = writeln!(out, "<string>{}</string>", escape_text(s));
        }
        PlistValue::Integer(i) => {
            let _ = writeln!(out, "<integer>{i}</integer>");
        }
        PlistValue::Real(r) => {
            let _ = writeln!(out, "<real>{}</real>", format_real(*r));
        }
        PlistValue::Bool(true) => out.push_str("<true/>\n"),
        PlistValue::Bool(false) => out.push_str("<false/>\n"),
        PlistValue::Date(d) => {
            let _ = writeln!(out, "<date>{}</date>", escape_text(d));
        }
        PlistValue::Data(bytes) => {
            let _ = writeln!(out, "<data>{}</data>", base64_encode(bytes));
        }
        PlistValue::Array(items) => {
            if items.is_empty() {
                out.push_str("<array/>\n");
            } else {
                out.push_str("<array>\n");
                for it in items {
                    write_value(out, it, depth + 1);
                }
                indent(out, depth);
                out.push_str("</array>\n");
            }
        }
        PlistValue::Dict(d) => {
            if d.is_empty() {
                out.push_str("<dict/>\n");
            } else {
                out.push_str("<dict>\n");
                for (k, val) in d.iter() {
                    indent(out, depth + 1);
                    let _ = writeln!(out, "<key>{}</key>", escape_text(k));
                    write_value(out, val, depth + 1);
                }
                indent(out, depth);
                out.push_str("</dict>\n");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// XML parser
// ---------------------------------------------------------------------------

struct XmlParser<'a> {
    s: &'a str,
    pos: usize,
}

struct Tag {
    name: String,
    closing: bool,
    self_closing: bool,
}

impl<'a> XmlParser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }

    fn peek_starts(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    fn err(&self, msg: &str) -> Error {
        // 1-based line number for humans.
        let line = self.s[..self.pos].bytes().filter(|&b| b == b'\n').count() + 1;
        perr(format!("{msg} (line {line})"))
    }

    fn skip_ws(&mut self) {
        let r = self.rest();
        let trimmed = r.trim_start_matches([' ', '\t', '\r', '\n']);
        self.pos += r.len() - trimmed.len();
    }

    /// Skip whitespace, comments, processing instructions and DOCTYPE.
    fn skip_misc(&mut self) -> Result<()> {
        loop {
            self.skip_ws();
            if self.peek_starts("<!--") {
                self.skip_past("-->")?;
            } else if self.peek_starts("<?") {
                self.skip_past("?>")?;
            } else if self.peek_starts("<!DOCTYPE") {
                // The plist DOCTYPE has no internal subset; a '[' would need nesting.
                if let Some(end) = self.rest().find('>') {
                    if self.rest()[..end].contains('[') {
                        return Err(self.err("DOCTYPE internal subsets are not supported"));
                    }
                    self.pos += end + 1;
                } else {
                    return Err(self.err("unterminated DOCTYPE"));
                }
            } else {
                return Ok(());
            }
        }
    }

    fn skip_past(&mut self, pat: &str) -> Result<()> {
        match self.rest().find(pat) {
            Some(i) => {
                self.pos += i + pat.len();
                Ok(())
            }
            None => Err(self.err(&format!("unterminated construct, expected '{pat}'"))),
        }
    }

    fn read_tag(&mut self) -> Result<Tag> {
        if !self.peek_starts("<") {
            return Err(self.err("expected '<'"));
        }
        let end = self
            .rest()
            .find('>')
            .ok_or_else(|| self.err("unterminated tag"))?;
        let inner = &self.rest()[1..end];
        self.pos += end + 1;
        let (closing, inner) = match inner.strip_prefix('/') {
            Some(i) => (true, i),
            None => (false, inner),
        };
        let (self_closing, inner) = match inner.strip_suffix('/') {
            Some(i) => (true, i),
            None => (false, inner),
        };
        let name: String = inner
            .trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        if name.is_empty() {
            return Err(self.err("empty tag name"));
        }
        Ok(Tag {
            name,
            closing,
            self_closing,
        })
    }

    fn expect_close(&mut self, name: &str) -> Result<()> {
        let t = self.read_tag()?;
        if !t.closing || t.name != name {
            return Err(self.err(&format!(
                "expected </{name}>, found <{}{}>",
                if t.closing { "/" } else { "" },
                t.name
            )));
        }
        Ok(())
    }

    /// Read character data up to the next element tag, decoding entities and CDATA,
    /// skipping comments. Returns the decoded text (not trimmed).
    fn read_text(&mut self) -> Result<String> {
        let mut out = String::new();
        loop {
            let r = self.rest();
            if r.is_empty() {
                return Err(self.err("unexpected end of input in text"));
            }
            if r.starts_with("<![CDATA[") {
                let end = r
                    .find("]]>")
                    .ok_or_else(|| self.err("unterminated CDATA"))?;
                out.push_str(&r[9..end]);
                self.pos += end + 3;
            } else if r.starts_with("<!--") {
                self.skip_past("-->")?;
            } else if r.starts_with('<') {
                return Ok(out);
            } else if r.starts_with('&') {
                let end = r.find(';').ok_or_else(|| self.err("unterminated entity"))?;
                let ent = &r[1..end];
                let c = match ent {
                    "lt" => '<',
                    "gt" => '>',
                    "amp" => '&',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let code = if let Some(h) =
                            ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X"))
                        {
                            u32::from_str_radix(h, 16).ok()
                        } else if let Some(d) = ent.strip_prefix('#') {
                            d.parse::<u32>().ok()
                        } else {
                            None
                        };
                        code.and_then(char::from_u32)
                            .ok_or_else(|| self.err(&format!("unknown entity '&{ent};'")))?
                    }
                };
                out.push(c);
                self.pos += end + 1;
            } else {
                let n = r.find(['<', '&']).unwrap_or(r.len());
                out.push_str(&r[..n]);
                self.pos += n;
            }
        }
    }

    /// Text content of a leaf element whose open tag was already consumed.
    fn leaf_text(&mut self, name: &str, self_closing: bool) -> Result<String> {
        if self_closing {
            return Ok(String::new());
        }
        let t = self.read_text()?;
        self.expect_close(name)?;
        Ok(t)
    }

    fn parse_value(&mut self) -> Result<PlistValue> {
        let tag = self.read_tag()?;
        if tag.closing {
            return Err(self.err(&format!("unexpected </{}>", tag.name)));
        }
        let sc = tag.self_closing;
        match tag.name.as_str() {
            "string" => Ok(PlistValue::String(self.leaf_text("string", sc)?)),
            "integer" => {
                let t = self.leaf_text("integer", sc)?;
                parse_integer(t.trim())
                    .map(PlistValue::Integer)
                    .ok_or_else(|| self.err(&format!("invalid <integer> '{}'", t.trim())))
            }
            "real" => {
                let t = self.leaf_text("real", sc)?;
                parse_real(t.trim())
                    .map(PlistValue::Real)
                    .ok_or_else(|| self.err(&format!("invalid <real> '{}'", t.trim())))
            }
            "true" | "false" => {
                if !sc {
                    // Tolerate `<true></true>`.
                    let t = self.read_text()?;
                    if !t.trim().is_empty() {
                        return Err(self.err("boolean element must be empty"));
                    }
                    self.expect_close(&tag.name)?;
                }
                Ok(PlistValue::Bool(tag.name == "true"))
            }
            "date" => {
                let t = self.leaf_text("date", sc)?;
                let t = t.trim();
                parse_date(t).map_err(|_| self.err(&format!("invalid <date> '{t}'")))?;
                Ok(PlistValue::Date(t.to_string()))
            }
            "data" => {
                let t = self.leaf_text("data", sc)?;
                base64_decode(&t)
                    .map(PlistValue::Data)
                    .map_err(|e| self.err(&format!("invalid <data>: {e}")))
            }
            "array" => {
                let mut items = Vec::new();
                if !sc {
                    loop {
                        self.skip_misc()?;
                        if self.peek_starts("</") {
                            self.expect_close("array")?;
                            break;
                        }
                        items.push(self.parse_value()?);
                    }
                }
                Ok(PlistValue::Array(items))
            }
            "dict" => {
                let mut d = Dict::new();
                if !sc {
                    loop {
                        self.skip_misc()?;
                        if self.peek_starts("</") {
                            self.expect_close("dict")?;
                            break;
                        }
                        let kt = self.read_tag()?;
                        if kt.closing || kt.name != "key" {
                            return Err(
                                self.err(&format!("expected <key> in <dict>, found <{}>", kt.name))
                            );
                        }
                        let key = self.leaf_text("key", kt.self_closing)?;
                        self.skip_misc()?;
                        let v = self.parse_value()?;
                        // CoreFoundation accepts duplicate keys and the later value wins
                        // (observed: `plutil -convert json` of a dict with key `a` twice,
                        // "first" then "second", prints {"a":"second"}; Apple's own
                        // /System/Library/LaunchDaemons/com.apple.audiomxd.plist repeats a
                        // key). We do the same and keep the key's first position.
                        d.insert(key, v);
                    }
                }
                Ok(PlistValue::Dict(d))
            }
            other => Err(self.err(&format!("unknown plist element <{other}>"))),
        }
    }
}

fn parse_integer(t: &str) -> Option<i64> {
    // CoreFoundation accepts decimal and 0x-prefixed hex.
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let mag: i128 = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    let v = if neg { -mag } else { mag };
    i64::try_from(v).ok()
}

fn parse_real(t: &str) -> Option<f64> {
    match t.to_ascii_lowercase().as_str() {
        "nan" => Some(f64::NAN),
        "+infinity" | "infinity" | "inf" | "+inf" => Some(f64::INFINITY),
        "-infinity" | "-inf" => Some(f64::NEG_INFINITY),
        _ => t.parse::<f64>().ok().filter(|v| v.is_finite()),
    }
}

// ---------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse a plist date (`YYYY-MM-DDTHH:MM:SSZ`) to Unix seconds.
pub fn parse_date(s: &str) -> Result<i64> {
    let b = s.as_bytes();
    let bad = || {
        perr(format!(
            "invalid date '{s}' (expected YYYY-MM-DDTHH:MM:SSZ)"
        ))
    };
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return Err(bad());
    }
    let num = |r: std::ops::Range<usize>| -> Result<i64> {
        let part = &s[r];
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        part.parse::<i64>().map_err(|_| bad())
    };
    let (y, mo, d, h, mi, se) = (
        num(0..4)?,
        num(5..7)?,
        num(8..10)?,
        num(11..13)?,
        num(14..16)?,
        num(17..19)?,
    );
    let mdays = [
        31,
        if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
            29
        } else {
            28
        },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&mo)
        || d < 1
        || d > mdays[(mo - 1) as usize]
        || h > 23
        || mi > 59
        || se > 60
    {
        return Err(bad());
    }
    Ok(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se)
}

/// Format Unix seconds as a plist date string.
pub fn format_date(unix: i64) -> String {
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

/// Seconds between 1970-01-01 and the CoreFoundation epoch 2001-01-01.
const CF_EPOCH_UNIX: i64 = 978_307_200;

// ---------------------------------------------------------------------------
// Base64 (standard alphabet, padded; decoder ignores whitespace)
// ---------------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        o.push(B64[(n >> 18) as usize & 63] as char);
        o.push(B64[(n >> 12) as usize & 63] as char);
        o.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        o.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    o
}

pub fn base64_decode(text: &str) -> std::result::Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    let mut pad = 0usize;
    for c in text.bytes() {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return Err("data after '=' padding".into());
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 byte 0x{c:02x}")),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    if pad > 2 || bits >= 6 {
        return Err("truncated base64".into());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Binary plist reader (bplist00), read-only
// ---------------------------------------------------------------------------

/// Parse a `bplist00` binary property list.
pub fn parse_binary(bytes: &[u8]) -> Result<PlistValue> {
    if bytes.len() < 8 + 32 || !bytes.starts_with(b"bplist0") {
        return Err(perr("not a bplist00 file"));
    }
    let t = &bytes[bytes.len() - 32..];
    let offset_size = t[6] as usize;
    let ref_size = t[7] as usize;
    let num_objects = be_uint(&t[8..16]) as usize;
    let top = be_uint(&t[16..24]) as usize;
    let table_off = be_uint(&t[24..32]) as usize;
    if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) || top >= num_objects {
        return Err(perr("bplist: invalid trailer"));
    }
    let table_end = num_objects
        .checked_mul(offset_size)
        .and_then(|n| n.checked_add(table_off))
        .ok_or_else(|| perr("bplist: offset table overflow"))?;
    if table_end > bytes.len() - 32 {
        return Err(perr("bplist: offset table out of range"));
    }
    let r = BReader {
        b: bytes,
        offset_size,
        ref_size,
        num_objects,
        table_off,
    };
    r.object(top, 0)
}

fn be_uint(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |a, &x| (a << 8) | x as u64)
}

struct BReader<'a> {
    b: &'a [u8],
    offset_size: usize,
    ref_size: usize,
    num_objects: usize,
    table_off: usize,
}

impl BReader<'_> {
    fn slice(&self, at: usize, len: usize) -> Result<&[u8]> {
        at.checked_add(len)
            .filter(|&e| e <= self.b.len())
            .map(|e| &self.b[at..e])
            .ok_or_else(|| perr("bplist: object out of range"))
    }

    fn offset_of(&self, idx: usize) -> Result<usize> {
        if idx >= self.num_objects {
            return Err(perr("bplist: object ref out of range"));
        }
        let off = be_uint(self.slice(self.table_off + idx * self.offset_size, self.offset_size)?);
        // Objects live between the 8-byte header and the offset table.
        if off < 8 || off >= self.table_off as u64 {
            return Err(perr("bplist: object offset out of range"));
        }
        Ok(off as usize)
    }

    /// Returns (count, position of payload) for a marker with a 4-bit length nibble.
    fn length(&self, at: usize, nib: u8) -> Result<(usize, usize)> {
        if nib != 0x0f {
            return Ok((nib as usize, at + 1));
        }
        let m = *self.slice(at + 1, 1)?.first().unwrap_or(&0);
        if m >> 4 != 0x1 {
            return Err(perr("bplist: bad extended length"));
        }
        let n = 1usize << (m & 0x0f);
        if n > 8 {
            return Err(perr("bplist: extended length too wide"));
        }
        Ok((be_uint(self.slice(at + 2, n)?) as usize, at + 2 + n))
    }

    fn refs(&self, at: usize, count: usize) -> Result<Vec<usize>> {
        let bytes = self.slice(
            at,
            count
                .checked_mul(self.ref_size)
                .ok_or_else(|| perr("bplist: overflow"))?,
        )?;
        Ok(bytes
            .chunks(self.ref_size)
            .map(|c| be_uint(c) as usize)
            .collect())
    }

    fn object(&self, idx: usize, depth: usize) -> Result<PlistValue> {
        if depth > 512 {
            return Err(perr("bplist: nesting too deep (cycle?)"));
        }
        let at = self.offset_of(idx)?;
        let marker = *self.slice(at, 1)?.first().unwrap_or(&0);
        let (hi, lo) = (marker >> 4, marker & 0x0f);
        match hi {
            0x0 => match marker {
                0x08 => Ok(PlistValue::Bool(false)),
                0x09 => Ok(PlistValue::Bool(true)),
                _ => Err(perr(format!("bplist: unsupported marker 0x{marker:02x}"))),
            },
            0x1 => {
                let n = 1usize << lo;
                let raw = self.slice(at + 1, n)?;
                let v = match n {
                    1 => raw[0] as i64,
                    2 => u16::from_be_bytes([raw[0], raw[1]]) as i64,
                    4 => u32::from_be_bytes(raw.try_into().unwrap()) as i64,
                    8 => i64::from_be_bytes(raw.try_into().unwrap()),
                    16 => {
                        // 128-bit: CF writes unsigned 64-bit values this way (high 8 bytes zero).
                        let hi = i64::from_be_bytes(raw[..8].try_into().unwrap());
                        let lo = u64::from_be_bytes(raw[8..].try_into().unwrap());
                        if hi != 0 || lo > i64::MAX as u64 {
                            return Err(perr("bplist: integer exceeds i64"));
                        }
                        lo as i64
                    }
                    _ => return Err(perr("bplist: bad integer width")),
                };
                Ok(PlistValue::Integer(v))
            }
            0x2 => {
                let n = 1usize << lo;
                let raw = self.slice(at + 1, n)?;
                let v = match n {
                    4 => f32::from_be_bytes(raw.try_into().unwrap()) as f64,
                    8 => f64::from_be_bytes(raw.try_into().unwrap()),
                    _ => return Err(perr("bplist: bad real width")),
                };
                Ok(PlistValue::Real(v))
            }
            0x3 if marker == 0x33 => {
                let secs = f64::from_be_bytes(self.slice(at + 1, 8)?.try_into().unwrap());
                // +-1e11 s is about +-3000 years around 2001: far beyond any real date.
                if !secs.is_finite() || secs.abs() > 1e11 {
                    return Err(perr("bplist: date out of range"));
                }
                Ok(PlistValue::Date(format_date(
                    CF_EPOCH_UNIX + secs.floor() as i64,
                )))
            }
            0x4 => {
                let (n, p) = self.length(at, lo)?;
                Ok(PlistValue::Data(self.slice(p, n)?.to_vec()))
            }
            0x5 => {
                let (n, p) = self.length(at, lo)?;
                // "ASCII" strings: CF also emits Latin-1-range bytes here only via 0x6_;
                // decode bytewise to be safe.
                Ok(PlistValue::String(
                    self.slice(p, n)?.iter().map(|&c| c as char).collect(),
                ))
            }
            0x6 => {
                let (n, p) = self.length(at, lo)?;
                let raw =
                    self.slice(p, n.checked_mul(2).ok_or_else(|| perr("bplist: overflow"))?)?;
                let units: Vec<u16> = raw
                    .chunks(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&units)
                    .map(PlistValue::String)
                    .map_err(|_| perr("bplist: invalid UTF-16"))
            }
            0x7 => {
                let (n, p) = self.length(at, lo)?;
                let s = std::str::from_utf8(self.slice(p, n)?)
                    .map_err(|_| perr("bplist: invalid UTF-8"))?;
                Ok(PlistValue::String(s.to_string()))
            }
            0x8 => {
                // UID (NSKeyedArchiver only). Surface as an integer.
                let raw = self.slice(at + 1, lo as usize + 1)?;
                Ok(PlistValue::Integer(be_uint(raw) as i64))
            }
            0xA => {
                let (n, p) = self.length(at, lo)?;
                let items = self.refs(p, n)?;
                items
                    .into_iter()
                    .map(|i| self.object(i, depth + 1))
                    .collect::<Result<Vec<_>>>()
                    .map(PlistValue::Array)
            }
            0xD => {
                let (n, p) = self.length(at, lo)?;
                let keys = self.refs(p, n)?;
                let vals_at = n
                    .checked_mul(self.ref_size)
                    .and_then(|x| x.checked_add(p))
                    .ok_or_else(|| perr("bplist: overflow"))?;
                let vals = self.refs(vals_at, n)?;
                let mut d = Dict::new();
                for (k, v) in keys.into_iter().zip(vals) {
                    let key = match self.object(k, depth + 1)? {
                        PlistValue::String(s) => s,
                        other => return Err(perr(format!("bplist: dict key is {}", other.kind()))),
                    };
                    // Same duplicate-key policy as the XML reader: later value wins.
                    d.insert(key, self.object(v, depth + 1)?);
                }
                Ok(PlistValue::Dict(d))
            }
            _ => Err(perr(format!("bplist: unsupported marker 0x{marker:02x}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>com.example.Demo</string>
	<key>Zeta</key>
	<integer>-42</integer>
	<key>Alpha</key>
	<real>1.5</real>
	<key>LSRequiresIPhoneOS</key>
	<true/>
	<key>Off</key>
	<false/>
	<key>When</key>
	<date>2027-03-01T12:34:56Z</date>
	<key>Blob</key>
	<data>
	AAEC/w==
	</data>
	<key>UIDeviceFamily</key>
	<array>
		<integer>1</integer>
		<integer>2</integer>
	</array>
	<key>Empty</key>
	<array/>
	<key>UILaunchScreen</key>
	<dict/>
	<key>Nested</key>
	<dict>
		<key>Inner</key>
		<string>  spaced &amp; &lt;escaped&gt; "q" </string>
	</dict>
</dict>
</plist>
"#;

    #[test]
    fn parses_all_types_in_order() {
        let v = parse_xml(SAMPLE).unwrap();
        let d = v.as_dict().unwrap();
        let keys: Vec<_> = d.keys().collect();
        assert_eq!(
            keys,
            [
                "CFBundleIdentifier",
                "Zeta",
                "Alpha",
                "LSRequiresIPhoneOS",
                "Off",
                "When",
                "Blob",
                "UIDeviceFamily",
                "Empty",
                "UILaunchScreen",
                "Nested"
            ]
        );
        assert_eq!(d.get_str("CFBundleIdentifier"), Some("com.example.Demo"));
        assert_eq!(d.get("Zeta").unwrap().as_integer(), Some(-42));
        assert_eq!(d.get("Alpha").unwrap().as_real(), Some(1.5));
        assert_eq!(d.get("LSRequiresIPhoneOS").unwrap().as_bool(), Some(true));
        assert_eq!(d.get("Off").unwrap().as_bool(), Some(false));
        assert_eq!(
            d.get("When").unwrap().as_date(),
            Some("2027-03-01T12:34:56Z")
        );
        assert_eq!(
            d.get("Blob").unwrap().as_data(),
            Some(&[0u8, 1, 2, 255][..])
        );
        assert_eq!(
            d.get("UIDeviceFamily").unwrap().as_array().unwrap().len(),
            2
        );
        assert!(d.get("Empty").unwrap().as_array().unwrap().is_empty());
        assert!(d
            .get("UILaunchScreen")
            .unwrap()
            .as_dict()
            .unwrap()
            .is_empty());
        let inner = d
            .get("Nested")
            .unwrap()
            .as_dict()
            .unwrap()
            .get_str("Inner")
            .unwrap();
        assert_eq!(inner, "  spaced & <escaped> \"q\" ");
    }

    #[test]
    fn round_trip_is_stable() {
        let v = parse_xml(SAMPLE).unwrap();
        let x1 = to_xml(&v);
        let v2 = parse_xml(&x1).unwrap();
        assert_eq!(v, v2);
        assert_eq!(x1, to_xml(&v2));
        assert!(
            x1.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC")
        );
        assert!(x1.contains("\t<key>LSRequiresIPhoneOS</key>\n\t<true/>\n"));
        assert!(x1.contains("\t<key>Empty</key>\n\t<array/>\n"));
        assert!(x1.contains("<string>  spaced &amp; &lt;escaped&gt; \"q\" </string>"));
        assert!(x1.contains("\t\t<integer>2</integer>\n\t</array>\n"));
    }

    #[test]
    fn entities_cdata_comments_bom() {
        let x = "\u{feff}<?xml version=\"1.0\"?><!-- c --><plist version=\"1.0\"><dict><!-- k --><key>A&#x26;B</key><string>x&#65;<![CDATA[<raw>&]]><!-- skip -->y&apos;</string></dict></plist>";
        let v = parse_xml(x).unwrap();
        assert_eq!(v.as_dict().unwrap().get_str("A&B"), Some("xA<raw>&y'"));
    }

    #[test]
    fn self_closing_leaves_and_bare_root() {
        let v =
            parse_xml("<dict><key>s</key><string/><key>d</key><data/><key>a</key><dict/></dict>")
                .unwrap();
        let d = v.as_dict().unwrap();
        assert_eq!(d.get_str("s"), Some(""));
        assert_eq!(d.get("d").unwrap().as_data(), Some(&[][..]));
    }

    #[test]
    fn duplicate_keys_last_value_wins_like_corefoundation() {
        let v = parse_xml(
            "<plist><dict><key>a</key><string>x</string><key>b</key><true/><key>a</key><false/></dict></plist>",
        )
        .unwrap();
        let d = v.as_dict().unwrap();
        assert_eq!(d.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(d.get("a").unwrap().as_bool(), Some(false));
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            "<plist><dict><key>a</key></dict></plist>", // key without value
            "<plist><integer>12x</integer></plist>",
            "<plist><integer>99999999999999999999</integer></plist>",
            "<plist><date>2027-13-01T00:00:00Z</date></plist>",
            "<plist><data>@@@@</data></plist>",
            "<plist><string>x</string></plist>trailing",
            "<plist><string>x</plist>",
            "<plist><foo/></plist>",
            "<plist><string>&bogus;</string></plist>",
            "<plist><dict><string>nokey</string></dict></plist>",
        ] {
            assert!(parse_xml(bad).is_err(), "should reject: {bad}");
        }
        let e = parse_xml("bplist00xxxx").unwrap_err().to_string();
        assert!(e.contains("binary"), "{e}");
    }

    #[test]
    fn integers_and_reals() {
        assert_eq!(parse_integer("0x1F"), Some(31));
        assert_eq!(parse_integer("-9223372036854775808"), Some(i64::MIN));
        assert_eq!(parse_integer(""), None);
        assert_eq!(format_real(2.0), "2");
        assert_eq!(format_real(0.1), "0.1");
        assert_eq!(format_real(f64::INFINITY), "+infinity");
        let v = parse_xml("<array><real>1e3</real><real>-infinity</real><real>nan</real></array>")
            .unwrap();
        let a = v.as_array().unwrap();
        assert_eq!(a[0].as_real(), Some(1000.0));
        assert_eq!(a[1].as_real(), Some(f64::NEG_INFINITY));
        assert!(a[2].as_real().unwrap().is_nan());
    }

    #[test]
    fn dates_convert() {
        assert_eq!(parse_date("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(parse_date("2001-01-01T00:00:00Z").unwrap(), CF_EPOCH_UNIX);
        assert_eq!(parse_date("2024-02-29T23:59:59Z").unwrap(), 1_709_251_199);
        assert!(parse_date("2023-02-29T00:00:00Z").is_err());
        assert!(parse_date("2023-02-01 00:00:00").is_err());
        for t in [0i64, 1_709_251_199, 1_900_000_000, -86_401] {
            assert_eq!(parse_date(&format_date(t)).unwrap(), t);
        }
    }

    #[test]
    fn base64_round_trip() {
        for n in 0..20u8 {
            let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_decode("TW\n  E=").unwrap(), b"Ma");
        assert!(base64_decode("T").is_err());
    }

    #[test]
    fn dict_insert_keeps_position() {
        let mut d = Dict::new();
        d.insert("a", "1");
        d.insert("b", true);
        assert_eq!(d.insert("a", 2i64), Some(PlistValue::from("1")));
        assert_eq!(d.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(d.remove("a").unwrap().as_integer(), Some(2));
        assert_eq!(d.len(), 1);
        assert!(
            Dict::from_pairs(vec![("x".into(), true.into()), ("x".into(), false.into())]).is_err()
        );
    }

    /// A hand-assembled bplist00: {"Name": "Demo", "Count": 3, "Ok": true,
    /// "List": ["é"], "Pi": 3.5, "When": date(2001-01-02), "Raw": <01 02>}.
    fn sample_bplist() -> Vec<u8> {
        let mut objs: Vec<Vec<u8>> = Vec::new();
        // 0: dict with 7 pairs: keys 1..=7, values 8..=14
        let mut dict = vec![0xD7];
        dict.extend(1u8..=7);
        dict.extend(8u8..=14);
        objs.push(dict);
        for k in ["Name", "Count", "Ok", "List", "Pi", "When", "Raw"] {
            let mut o = vec![0x50 | k.len() as u8];
            o.extend(k.as_bytes());
            objs.push(o);
        }
        objs.push({
            let mut o = vec![0x54];
            o.extend(b"Demo");
            o
        }); // 8
        objs.push(vec![0x10, 3]); // 9 int
        objs.push(vec![0x09]); // 10 true
        objs.push(vec![0xA1, 15]); // 11 array -> obj 15
        objs.push({
            let mut o = vec![0x23];
            o.extend(3.5f64.to_be_bytes());
            o
        }); // 12 real
        objs.push({
            let mut o = vec![0x33];
            o.extend(86400f64.to_be_bytes());
            o
        }); // 13 date
        objs.push(vec![0x42, 1, 2]); // 14 data
        objs.push(vec![0x61, 0x00, 0xE9]); // 15 UTF-16 "é"
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for o in &objs {
            offsets.push(out.len() as u8);
            out.extend(o);
        }
        let table_off = out.len() as u64;
        out.extend(&offsets);
        let mut trailer = vec![0u8; 6];
        trailer.push(1); // offset size
        trailer.push(1); // ref size
        trailer.extend((objs.len() as u64).to_be_bytes());
        trailer.extend(0u64.to_be_bytes());
        trailer.extend(table_off.to_be_bytes());
        out.extend(trailer);
        out
    }

    #[test]
    fn binary_plist_reader() {
        let v = parse(&sample_bplist()).unwrap();
        let d = v.as_dict().unwrap();
        assert_eq!(
            d.keys().collect::<Vec<_>>(),
            ["Name", "Count", "Ok", "List", "Pi", "When", "Raw"]
        );
        assert_eq!(d.get_str("Name"), Some("Demo"));
        assert_eq!(d.get("Count").unwrap().as_integer(), Some(3));
        assert_eq!(d.get("Ok").unwrap().as_bool(), Some(true));
        assert_eq!(
            d.get("List").unwrap().as_array().unwrap()[0].as_str(),
            Some("é")
        );
        assert_eq!(d.get("Pi").unwrap().as_real(), Some(3.5));
        assert_eq!(
            d.get("When").unwrap().as_date(),
            Some("2001-01-02T00:00:00Z")
        );
        assert_eq!(d.get("Raw").unwrap().as_data(), Some(&[1u8, 2][..]));
        // And it converts to XML that re-parses identically.
        assert_eq!(parse_xml(&to_xml(&v)).unwrap(), v);
    }

    #[test]
    fn binary_plist_rejects_garbage() {
        let mut b = sample_bplist();
        let n = b.len();
        b[n - 8] = 0xff; // table offset far out of range
        assert!(parse(&b).is_err());
        assert!(parse(b"bplist00").is_err());
    }
}
