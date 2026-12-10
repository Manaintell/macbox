//! A deliberately small XML property-list reader: enough to pull top-level `<string>` values
//! (CFBundleIdentifier, CFBundleExecutable, ...) out of an `Info.plist`. Binary plists
//! (`bplist00`) are rejected with a hint to convert them.

use std::collections::BTreeMap;

use macbox_core::{Error, Result};

/// Top-level `key -> string` pairs of an XML plist whose root is a `<dict>`. Non-string values
/// (nested dicts, arrays, numbers, booleans) are skipped.
pub fn parse_top_level_strings(data: &[u8]) -> Result<BTreeMap<String, String>> {
    if data.starts_with(b"bplist") {
        return Err(Error::Config(
            "Info.plist is a binary plist; convert it to XML first, e.g. `plutil -convert xml1 Info.plist` \
             (or Python: plistlib.dump(plistlib.load(f), out, fmt=plistlib.FMT_XML))"
                .into(),
        ));
    }
    let text = std::str::from_utf8(data)
        .map_err(|_| Error::Config("Info.plist is not UTF-8 XML".into()))?;
    let mut lx = Lexer { s: text, i: 0 };
    // Find the root <dict>.
    loop {
        match lx.next_tag()? {
            Some(Tag::Open(n)) if n == "dict" => break,
            Some(Tag::Open(n)) if n == "plist" => continue,
            Some(Tag::Open(n)) => {
                return Err(Error::Config(format!(
                    "Info.plist root is <{n}>, expected <dict>"
                )))
            }
            Some(_) => continue,
            None => return Err(Error::Config("Info.plist has no <dict>".into())),
        }
    }
    let mut out = BTreeMap::new();
    loop {
        match lx.next_tag()? {
            Some(Tag::Close(n)) if n == "dict" => return Ok(out),
            Some(Tag::Open(n)) if n == "key" => {
                let key = lx.text_until_close("key")?;
                match lx.next_tag()? {
                    Some(Tag::Open(v)) if v == "string" => {
                        let val = lx.text_until_close("string")?;
                        out.insert(key, val);
                    }
                    Some(Tag::Empty(v)) if v == "string" => {
                        out.insert(key, String::new());
                    }
                    Some(Tag::Open(v)) => lx.skip_element(&v)?,
                    Some(Tag::Empty(_)) => {}
                    Some(Tag::Close(n)) => {
                        return Err(Error::Config(format!(
                            "Info.plist: unexpected </{n}> after <key>"
                        )))
                    }
                    None => return Err(Error::Config("Info.plist: truncated after <key>".into())),
                }
            }
            Some(Tag::Open(n)) => {
                return Err(Error::Config(format!(
                    "Info.plist: unexpected <{n}> in <dict>"
                )))
            }
            Some(_) => continue,
            None => return Err(Error::Config("Info.plist: unterminated <dict>".into())),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Tag {
    Open(String),
    Close(String),
    Empty(String),
}

struct Lexer<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    /// Advance to and consume the next element tag, skipping text, comments, `<?..?>` and
    /// `<!DOCTYPE ..>`.
    fn next_tag(&mut self) -> Result<Option<Tag>> {
        loop {
            let Some(off) = self.rest().find('<') else {
                return Ok(None);
            };
            self.i += off;
            let r = self.rest();
            if r.starts_with("<!--") {
                let end = r
                    .find("-->")
                    .ok_or_else(|| Error::Config("Info.plist: unterminated comment".into()))?;
                self.i += end + 3;
                continue;
            }
            if r.starts_with("<?") || r.starts_with("<!") {
                let end = r
                    .find('>')
                    .ok_or_else(|| Error::Config("Info.plist: unterminated declaration".into()))?;
                self.i += end + 1;
                continue;
            }
            let end = r
                .find('>')
                .ok_or_else(|| Error::Config("Info.plist: unterminated tag".into()))?;
            let inner = &r[1..end];
            self.i += end + 1;
            let (close, inner) = match inner.strip_prefix('/') {
                Some(x) => (true, x),
                None => (false, inner),
            };
            let (empty, inner) = match inner.strip_suffix('/') {
                Some(x) => (true, x),
                None => (false, inner),
            };
            let name = inner.split_whitespace().next().unwrap_or("").to_string();
            return Ok(Some(if close {
                Tag::Close(name)
            } else if empty {
                Tag::Empty(name)
            } else {
                Tag::Open(name)
            }));
        }
    }

    /// Text up to `</name>`, entity-decoded; consumes the closing tag.
    fn text_until_close(&mut self, name: &str) -> Result<String> {
        let close = format!("</{name}>");
        let end = self
            .rest()
            .find(&close)
            .ok_or_else(|| Error::Config(format!("Info.plist: missing {close}")))?;
        let raw = &self.rest()[..end];
        self.i += end + close.len();
        decode_entities(raw)
    }

    /// Skip a (possibly nested) element whose open tag `<name>` was just consumed.
    fn skip_element(&mut self, name: &str) -> Result<()> {
        let mut depth = 1usize;
        while depth > 0 {
            match self.next_tag()? {
                Some(Tag::Open(n)) if n == name => depth += 1,
                Some(Tag::Close(n)) if n == name => depth -= 1,
                Some(_) => {}
                None => return Err(Error::Config(format!("Info.plist: unterminated <{name}>"))),
            }
        }
        Ok(())
    }
}

fn decode_entities(raw: &str) -> Result<String> {
    if let Some(cdata) = raw
        .trim()
        .strip_prefix("<![CDATA[")
        .and_then(|r| r.strip_suffix("]]>"))
    {
        return Ok(cdata.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after
            .find(';')
            .filter(|&n| n <= 10)
            .ok_or_else(|| Error::Config("Info.plist: bad entity".into()))?;
        let ent = &after[..semi];
        let ch = match ent {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code =
                    if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                        u32::from_str_radix(h, 16).ok()
                    } else if let Some(d) = ent.strip_prefix('#') {
                        d.parse().ok()
                    } else {
                        None
                    };
                code.and_then(char::from_u32)
                    .ok_or_else(|| Error::Config(format!("Info.plist: unknown entity &{ent};")))?
            }
        };
        out.push(ch);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <!-- a comment with <dict> inside -->
  <key>CFBundleIdentifier</key>
  <string>dev.macbox.Hello</string>
  <key>CFBundleDocumentTypes</key>
  <array><dict><key>CFBundleTypeName</key><string>nested</string></dict></array>
  <key>LSUIElement</key><true/>
  <key>Nested</key><dict><key>CFBundleExecutable</key><string>WRONG</string><dict></dict></dict>
  <key>CFBundleExecutable</key>
  <string>Hello &amp; Co&#33;</string>
  <key>Empty</key><string/>
  <key>CData</key><string><![CDATA[a<b]]></string>
</dict>
</plist>"#;

    #[test]
    fn reads_top_level_strings() {
        let m = parse_top_level_strings(SAMPLE.as_bytes()).unwrap();
        assert_eq!(m["CFBundleIdentifier"], "dev.macbox.Hello");
        assert_eq!(m["CFBundleExecutable"], "Hello & Co!");
        assert_eq!(m["Empty"], "");
        assert_eq!(m["CData"], "a<b");
        assert!(!m.contains_key("CFBundleTypeName"));
        assert!(!m.contains_key("LSUIElement"));
    }

    #[test]
    fn rejects_binary_and_garbage() {
        let e = parse_top_level_strings(b"bplist00\x00\x01")
            .unwrap_err()
            .to_string();
        assert!(e.contains("plutil -convert xml1"), "{e}");
        assert!(parse_top_level_strings(b"<plist><array></array></plist>").is_err());
        assert!(parse_top_level_strings(b"<plist><dict><key>A</key><string>x").is_err());
        assert!(parse_top_level_strings(b"no xml here").is_err());
        assert!(parse_top_level_strings(&[0xff, 0xfe]).is_err());
        assert!(
            parse_top_level_strings(b"<dict><key>A</key><string>&bogus;</string></dict>").is_err()
        );
    }
}
