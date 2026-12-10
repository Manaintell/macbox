//! `NSKeyedArchiver` encoder and decoder over a generic object model.
//!
//! An archive is a binary plist dictionary:
//!
//! ```text
//! { "$version": 100000, "$archiver": "NSKeyedArchiver",
//!   "$top": { "root": UID(1) },
//!   "$objects": [ "$null", <object 1>, <object 2>, ... ] }
//! ```
//!
//! `$objects[0]` is always the string `"$null"`, and a reference to UID 0
//! means nil. Strings and numbers are stored directly in `$objects`. Every
//! other object is a dictionary whose `$class` UID points at a class record
//! `{ "$classname": "NSURL", "$classes": ["NSURL", "NSObject"] }`; its other
//! keys are the values the class wrote with `encodeWithCoder:`. Values written
//! with `encodeBool:`/`encodeInteger:`/`encodeDouble:` sit inline in that
//! dictionary; values written with `encodeObject:` are UID references.
//!
//! The encoder follows the order Foundation's archiver produces (checked
//! against an Xcode-written `XCTestConfiguration`): an object's slot is
//! reserved first, its children are appended in field order, and its class
//! record is appended last; class records, strings and numbers are shared.

use std::collections::HashMap;

use crate::bplist::{self, Plist};
use crate::Error;

/// The `$version` written by Foundation.
pub const ARCHIVE_VERSION: i64 = 100_000;
/// The `$archiver` written by Foundation.
pub const ARCHIVER: &str = "NSKeyedArchiver";

/// A class record: `$classname` plus the `$classes` chain (most derived first).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Class {
    pub name: String,
    pub chain: Vec<String>,
}

impl Class {
    /// `Class::new(&["NSMutableArray", "NSArray", "NSObject"])`.
    pub fn new(chain: &[&str]) -> Self {
        assert!(!chain.is_empty(), "class chain must not be empty");
        Class {
            name: chain[0].to_string(),
            chain: chain.iter().map(|s| s.to_string()).collect(),
        }
    }

    pub fn ns_array() -> Self {
        Class::new(&["NSArray", "NSObject"])
    }
    pub fn ns_mutable_array() -> Self {
        Class::new(&["NSMutableArray", "NSArray", "NSObject"])
    }
    pub fn ns_set() -> Self {
        Class::new(&["NSSet", "NSObject"])
    }
    pub fn ns_dictionary() -> Self {
        Class::new(&["NSDictionary", "NSObject"])
    }
    pub fn ns_mutable_dictionary() -> Self {
        Class::new(&["NSMutableDictionary", "NSDictionary", "NSObject"])
    }
}

/// An archived object graph, decoded into a tree.
///
/// Shared references are decoded as separate copies; reference cycles are
/// rejected.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// nil: UID 0, `$objects[0] == "$null"`.
    Null,
    /// An `NSNull` instance (an archived object, not nil).
    NsNull,
    /// NSNumber holding a boolean, stored directly in `$objects`.
    Bool(bool),
    /// NSNumber holding an integer, stored directly in `$objects`.
    Integer(i64),
    /// NSNumber holding a double, stored directly in `$objects`.
    Real(f64),
    /// NSString, stored directly in `$objects`.
    String(String),
    /// NSData, stored directly in `$objects`.
    Data(Vec<u8>),
    /// A bare `CF$UID` stored as an `$objects` entry. Foundation never writes
    /// this; some third-party encoders do (see docs/XCTEST.md).
    Uid(u64),
    /// NSArray family: `NS.objects`.
    Array { class: Class, items: Vec<Value> },
    /// NSSet family: `NS.objects`.
    Set { class: Class, items: Vec<Value> },
    /// NSDictionary family: `NS.keys` + `NS.objects`.
    Dict {
        class: Class,
        entries: Vec<(Value, Value)>,
    },
    /// NSURL: `NS.base` (usually nil) and `NS.relative` (usually a string).
    Url {
        base: Box<Value>,
        relative: Box<Value>,
    },
    /// NSUUID: `NS.uuidbytes`, 16 bytes.
    Uuid([u8; 16]),
    /// Any other class, with its keyed fields in order.
    Object {
        class: Class,
        fields: Vec<(String, Field)>,
    },
}

/// One keyed field of an archived object.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// `encodeBool:forKey:` (inline).
    Bool(bool),
    /// `encodeInteger:forKey:` / `encodeInt64:forKey:` (inline).
    Integer(i64),
    /// `encodeDouble:forKey:` (inline).
    Real(f64),
    /// `encodeBytes:length:forKey:` (inline).
    Data(Vec<u8>),
    /// `encodeObject:forKey:` (UID reference; `Value::Null` is UID 0).
    Ref(Value),
    /// An inline array of references (how collection classes store members).
    RefArray(Vec<Value>),
    /// Any other inline plist value (for example the `NS.string` of an
    /// archived `NSMutableString`).
    Raw(Plist),
}

impl Value {
    pub fn string(s: impl Into<String>) -> Value {
        Value::String(s.into())
    }

    /// NSArray of values.
    pub fn array(items: Vec<Value>) -> Value {
        Value::Array {
            class: Class::ns_array(),
            items,
        }
    }

    /// NSSet of values.
    pub fn set(items: Vec<Value>) -> Value {
        Value::Set {
            class: Class::ns_set(),
            items,
        }
    }

    /// NSDictionary with string keys.
    pub fn dict<K: Into<String>>(entries: impl IntoIterator<Item = (K, Value)>) -> Value {
        Value::Dict {
            class: Class::ns_dictionary(),
            entries: entries
                .into_iter()
                .map(|(k, v)| (Value::String(k.into()), v))
                .collect(),
        }
    }

    /// NSMutableDictionary with string keys.
    pub fn mutable_dict<K: Into<String>>(entries: impl IntoIterator<Item = (K, Value)>) -> Value {
        match Value::dict(entries) {
            Value::Dict { entries, .. } => Value::Dict {
                class: Class::ns_mutable_dictionary(),
                entries,
            },
            _ => unreachable!(),
        }
    }

    /// Absolute NSURL (`NS.base` nil, `NS.relative` the URL string).
    pub fn url(absolute: impl Into<String>) -> Value {
        Value::Url {
            base: Box::new(Value::Null),
            relative: Box::new(Value::String(absolute.into())),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// Class name as it appears in `$classname` (None for nil and plain
    /// strings/numbers/data, which carry no class record).
    pub fn class_name(&self) -> Option<&str> {
        match self {
            Value::NsNull => Some("NSNull"),
            Value::Url { .. } => Some("NSURL"),
            Value::Uuid(_) => Some("NSUUID"),
            Value::Array { class, .. }
            | Value::Set { class, .. }
            | Value::Dict { class, .. }
            | Value::Object { class, .. } => Some(&class.name),
            _ => None,
        }
    }

    /// Field `key` of an [`Value::Object`].
    pub fn field(&self, key: &str) -> Option<&Field> {
        match self {
            Value::Object { fields, .. } => fields.iter().find(|(k, _)| k == key).map(|(_, f)| f),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Encoder
// ---------------------------------------------------------------------------

#[derive(PartialEq, Eq, Hash)]
enum Shared {
    Str(String),
    Bool(bool),
    Int(i64),
    Real(u64),
    NsNull,
}

struct Encoder {
    objects: Vec<Plist>,
    shared: HashMap<Shared, u64>,
    classes: HashMap<Class, u64>,
}

impl Encoder {
    fn push(&mut self, p: Plist) -> u64 {
        self.objects.push(p);
        (self.objects.len() - 1) as u64
    }

    fn shared(&mut self, key: Shared, p: Plist) -> u64 {
        if let Some(&uid) = self.shared.get(&key) {
            return uid;
        }
        let uid = self.push(p);
        self.shared.insert(key, uid);
        uid
    }

    fn class(&mut self, class: &Class) -> u64 {
        if let Some(&uid) = self.classes.get(class) {
            return uid;
        }
        let uid = self.push(Plist::Dict(vec![
            (
                "$classes".into(),
                Plist::Array(class.chain.iter().cloned().map(Plist::String).collect()),
            ),
            ("$classname".into(), Plist::String(class.name.clone())),
        ]));
        self.classes.insert(class.clone(), uid);
        uid
    }

    /// Reserve a slot, encode the fields with `body`, then append the class.
    fn object(
        &mut self,
        class: &Class,
        body: impl FnOnce(&mut Self) -> Vec<(String, Plist)>,
    ) -> u64 {
        let slot = self.push(Plist::Bool(false));
        let mut fields = body(self);
        let class_uid = self.class(class);
        fields.push(("$class".into(), Plist::Uid(class_uid)));
        self.objects[slot as usize] = Plist::Dict(fields);
        slot
    }

    fn refs(&mut self, items: &[Value]) -> Plist {
        Plist::Array(items.iter().map(|v| Plist::Uid(self.encode(v))).collect())
    }

    fn encode(&mut self, value: &Value) -> u64 {
        match value {
            Value::Null => 0,
            Value::Bool(b) => self.shared(Shared::Bool(*b), Plist::Bool(*b)),
            Value::Integer(i) => self.shared(Shared::Int(*i), Plist::Integer(*i)),
            Value::Real(r) => self.shared(Shared::Real(r.to_bits()), Plist::Real(*r)),
            Value::String(s) => self.shared(Shared::Str(s.clone()), Plist::String(s.clone())),
            Value::Data(d) => self.push(Plist::Data(d.clone())),
            Value::Uid(u) => self.push(Plist::Uid(*u)),
            Value::NsNull => {
                if let Some(&uid) = self.shared.get(&Shared::NsNull) {
                    return uid;
                }
                let uid = self.object(&Class::new(&["NSNull", "NSObject"]), |_| vec![]);
                self.shared.insert(Shared::NsNull, uid);
                uid
            }
            Value::Array { class, items } | Value::Set { class, items } => {
                self.object(class, |e| vec![("NS.objects".into(), e.refs(items))])
            }
            Value::Dict { class, entries } => self.object(class, |e| {
                let keys: Vec<Value> = entries.iter().map(|(k, _)| k.clone()).collect();
                let vals: Vec<Value> = entries.iter().map(|(_, v)| v.clone()).collect();
                let k = e.refs(&keys);
                let v = e.refs(&vals);
                vec![("NS.keys".into(), k), ("NS.objects".into(), v)]
            }),
            Value::Url { base, relative } => {
                self.object(&Class::new(&["NSURL", "NSObject"]), |e| {
                    let b = e.encode(base);
                    let r = e.encode(relative);
                    vec![
                        ("NS.base".into(), Plist::Uid(b)),
                        ("NS.relative".into(), Plist::Uid(r)),
                    ]
                })
            }
            Value::Uuid(bytes) => self.object(&Class::new(&["NSUUID", "NSObject"]), |_| {
                vec![("NS.uuidbytes".into(), Plist::Data(bytes.to_vec()))]
            }),
            Value::Object { class, fields } => self.object(class, |e| {
                fields
                    .iter()
                    .map(|(k, f)| {
                        let p = match f {
                            Field::Bool(b) => Plist::Bool(*b),
                            Field::Integer(i) => Plist::Integer(*i),
                            Field::Real(r) => Plist::Real(*r),
                            Field::Data(d) => Plist::Data(d.clone()),
                            Field::Ref(v) => Plist::Uid(e.encode(v)),
                            Field::RefArray(items) => e.refs(items),
                            Field::Raw(p) => p.clone(),
                        };
                        (k.clone(), p)
                    })
                    .collect()
            }),
        }
    }
}

/// Archive `root` under the `$top` key `"root"` and return the plist.
pub fn archive_plist(root: &Value) -> Plist {
    let mut e = Encoder {
        objects: vec![Plist::String("$null".into())],
        shared: HashMap::new(),
        classes: HashMap::new(),
    };
    let root_uid = e.encode(root);
    Plist::Dict(vec![
        ("$version".into(), Plist::Integer(ARCHIVE_VERSION)),
        ("$archiver".into(), Plist::String(ARCHIVER.into())),
        (
            "$top".into(),
            Plist::Dict(vec![("root".into(), Plist::Uid(root_uid))]),
        ),
        ("$objects".into(), Plist::Array(e.objects)),
    ])
}

/// Archive `root` as a binary plist, like
/// `+[NSKeyedArchiver archivedDataWithRootObject:requiringSecureCoding:]`.
pub fn archive(root: &Value) -> Vec<u8> {
    bplist::to_bytes(&archive_plist(root))
}

// ---------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------

fn schema(msg: impl Into<String>) -> Error {
    Error::Archive(msg.into())
}

struct Decoder<'a> {
    objects: &'a [Plist],
    visiting: Vec<bool>,
    depth: usize,
    nodes: usize,
}

impl<'a> Decoder<'a> {
    fn uid(p: &Plist) -> Option<u64> {
        match p {
            Plist::Uid(u) => Some(*u),
            _ => None,
        }
    }

    fn class(&self, uid: u64) -> Result<Class, Error> {
        let rec = self
            .objects
            .get(uid as usize)
            .ok_or_else(|| schema(format!("class UID {uid} out of range")))?;
        let name = rec
            .get("$classname")
            .and_then(Plist::as_str)
            .ok_or_else(|| schema(format!("object {uid} is not a class record")))?;
        let chain = match rec.get("$classes") {
            Some(Plist::Array(a)) => a
                .iter()
                .map(|c| c.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| schema("non-string entry in $classes"))?,
            None => vec![name.to_string()],
            Some(_) => return Err(schema("$classes is not an array")),
        };
        Ok(Class {
            name: name.to_string(),
            chain,
        })
    }

    fn refs(&mut self, items: &[Plist]) -> Result<Vec<Value>, Error> {
        items
            .iter()
            .map(|p| match p {
                Plist::Uid(u) => self.decode(*u),
                other => Err(schema(format!(
                    "expected UID in reference array, got {other:?}"
                ))),
            })
            .collect()
    }

    fn decode(&mut self, uid: u64) -> Result<Value, Error> {
        if uid == 0 {
            return Ok(Value::Null);
        }
        self.nodes += 1;
        if self.nodes > bplist::MAX_NODES {
            return Err(schema("too many decoded values"));
        }
        let idx = uid as usize;
        let obj = self
            .objects
            .get(idx)
            .ok_or_else(|| schema(format!("UID {uid} out of range")))?;
        let entries = match obj {
            Plist::Bool(b) => return Ok(Value::Bool(*b)),
            Plist::Integer(i) => return Ok(Value::Integer(*i)),
            Plist::Real(r) => return Ok(Value::Real(*r)),
            Plist::String(s) => return Ok(Value::String(s.clone())),
            Plist::Data(d) => return Ok(Value::Data(d.clone())),
            Plist::Uid(u) => return Ok(Value::Uid(*u)),
            Plist::Date(_) | Plist::Array(_) => {
                return Err(schema(format!(
                    "unexpected bare {obj:?} in $objects[{uid}]"
                )))
            }
            Plist::Dict(d) => d,
        };
        if self.visiting[idx] {
            return Err(schema(format!("reference cycle through $objects[{uid}]")));
        }
        let class_uid = obj
            .get("$class")
            .and_then(Self::uid)
            .ok_or_else(|| schema(format!("$objects[{uid}] has no $class")))?;
        let class = self.class(class_uid)?;

        if self.depth >= bplist::MAX_DEPTH {
            return Err(schema("object graph nested too deeply"));
        }
        self.depth += 1;
        self.visiting[idx] = true;
        let mut fields = Vec::with_capacity(entries.len());
        for (k, p) in entries {
            if k == "$class" {
                continue;
            }
            let f = match p {
                Plist::Uid(u) => Field::Ref(self.decode(*u)?),
                Plist::Bool(b) => Field::Bool(*b),
                Plist::Integer(i) => Field::Integer(*i),
                Plist::Real(r) => Field::Real(*r),
                Plist::Data(d) => Field::Data(d.clone()),
                Plist::Array(a) if a.iter().all(|x| matches!(x, Plist::Uid(_))) => {
                    Field::RefArray(self.refs(a)?)
                }
                other => Field::Raw(other.clone()),
            };
            fields.push((k.clone(), f));
        }
        self.visiting[idx] = false;
        self.depth -= 1;
        Ok(specialize(class, fields))
    }
}

/// Map well-known Foundation classes to dedicated variants when their fields
/// have exactly the expected shape; otherwise keep the generic object.
fn specialize(class: Class, fields: Vec<(String, Field)>) -> Value {
    let get = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, f)| f);
    let n = fields.len();
    match class.name.as_str() {
        "NSArray" | "NSMutableArray" | "NSSet" | "NSMutableSet" if n == 1 => {
            if let Some(Field::RefArray(items)) = get("NS.objects") {
                let items = items.clone();
                return if class.name.ends_with("Array") {
                    Value::Array { class, items }
                } else {
                    Value::Set { class, items }
                };
            }
        }
        "NSDictionary" | "NSMutableDictionary" if n == 2 => {
            if let (Some(Field::RefArray(k)), Some(Field::RefArray(v))) =
                (get("NS.keys"), get("NS.objects"))
            {
                if k.len() == v.len() {
                    let entries = k.iter().cloned().zip(v.iter().cloned()).collect();
                    return Value::Dict { class, entries };
                }
            }
        }
        "NSURL" if n == 2 => {
            if let (Some(Field::Ref(b)), Some(Field::Ref(r))) = (get("NS.base"), get("NS.relative"))
            {
                return Value::Url {
                    base: Box::new(b.clone()),
                    relative: Box::new(r.clone()),
                };
            }
        }
        "NSUUID" if n == 1 => {
            if let Some(Field::Data(d)) = get("NS.uuidbytes") {
                if let Ok(bytes) = <[u8; 16]>::try_from(d.as_slice()) {
                    return Value::Uuid(bytes);
                }
            }
        }
        "NSNull" if n == 0 => return Value::NsNull,
        "NSString" | "NSMutableString" if n == 1 => {
            if let Some(Field::Raw(Plist::String(s))) = get("NS.string") {
                return Value::String(s.clone());
            }
        }
        "NSData" | "NSMutableData" if n == 1 => {
            if let Some(Field::Data(d)) = get("NS.data") {
                return Value::Data(d.clone());
            }
        }
        _ => {}
    }
    Value::Object { class, fields }
}

/// Decode a keyed archive plist and return its `$top` entries.
pub fn unarchive_top(plist: &Plist) -> Result<Vec<(String, Value)>, Error> {
    match plist.get("$archiver").and_then(Plist::as_str) {
        Some(ARCHIVER) => {}
        Some(other) => return Err(schema(format!("unexpected $archiver {other:?}"))),
        None => return Err(schema("missing $archiver")),
    }
    match plist.get("$version") {
        Some(Plist::Integer(ARCHIVE_VERSION)) => {}
        other => return Err(schema(format!("unexpected $version {other:?}"))),
    }
    let objects = plist
        .get("$objects")
        .and_then(Plist::as_array)
        .ok_or_else(|| schema("missing $objects array"))?;
    if objects.first().and_then(Plist::as_str) != Some("$null") {
        return Err(schema("$objects[0] is not \"$null\""));
    }
    let top = plist
        .get("$top")
        .and_then(Plist::as_dict)
        .ok_or_else(|| schema("missing $top dictionary"))?;
    let mut d = Decoder {
        objects,
        visiting: vec![false; objects.len()],
        depth: 0,
        nodes: 0,
    };
    top.iter()
        .map(|(k, p)| {
            let uid = Decoder::uid(p).ok_or_else(|| schema(format!("$top.{k} is not a UID")))?;
            Ok((k.clone(), d.decode(uid)?))
        })
        .collect()
}

/// Decode a binary keyed archive and return the object under `$top.root`.
pub fn unarchive(bytes: &[u8]) -> Result<Value, Error> {
    let plist = bplist::from_bytes(bytes)?;
    unarchive_top(&plist)?
        .into_iter()
        .find(|(k, _)| k == "root")
        .map(|(_, v)| v)
        .ok_or_else(|| schema("$top has no \"root\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_foundation_conventions() {
        let v = Value::Object {
            class: Class::new(&["Thing", "NSObject"]),
            fields: vec![
                ("flag".into(), Field::Bool(true)),
                ("n".into(), Field::Integer(3)),
                ("name".into(), Field::Ref(Value::string("x"))),
                ("none".into(), Field::Ref(Value::Null)),
            ],
        };
        let p = archive_plist(&v);
        let objs = p.get("$objects").unwrap().as_array().unwrap();
        assert_eq!(objs[0], Plist::String("$null".into()));
        // slot 1 = Thing, 2 = "x", 3 = class record (class appended last)
        assert_eq!(objs[2], Plist::String("x".into()));
        assert_eq!(
            objs[3].get("$classname"),
            Some(&Plist::String("Thing".into()))
        );
        let thing = &objs[1];
        assert_eq!(thing.get("$class"), Some(&Plist::Uid(3)));
        assert_eq!(thing.get("flag"), Some(&Plist::Bool(true)));
        assert_eq!(thing.get("none"), Some(&Plist::Uid(0)));
        assert_eq!(p.get("$top").unwrap().get("root"), Some(&Plist::Uid(1)));
    }

    #[test]
    fn round_trips_foundation_types() {
        let v = Value::array(vec![
            Value::Null,
            Value::NsNull,
            Value::Bool(true),
            Value::Integer(-7),
            Value::Real(2.5),
            Value::string("s"),
            Value::Data(vec![1, 2]),
            Value::set(vec![Value::string("a"), Value::string("b")]),
            Value::dict([("k", Value::Integer(1))]),
            Value::mutable_dict([("m", Value::mutable_dict(Vec::<(String, Value)>::new()))]),
            Value::url("file:///tmp/x"),
            Value::Uuid([7; 16]),
            Value::Object {
                class: Class::new(&["Custom", "Base", "NSObject"]),
                fields: vec![
                    ("r".into(), Field::Real(1.0)),
                    ("d".into(), Field::Data(vec![9])),
                    ("o".into(), Field::Ref(Value::NsNull)),
                ],
            },
        ]);
        assert_eq!(unarchive(&archive(&v)).unwrap(), v);
    }

    #[test]
    fn shares_classes_strings_and_numbers() {
        let v = Value::array(vec![
            Value::dict([("k", Value::Integer(1))]),
            Value::dict([("k", Value::Integer(1))]),
        ]);
        let p = archive_plist(&v);
        let objs = p.get("$objects").unwrap().as_array().unwrap();
        // $null, array, dict1, "k", 1, NSDictionary class, dict2, NSArray class
        assert_eq!(objs.len(), 8, "{objs:#?}");
    }

    #[test]
    fn rejects_deep_reference_chains() {
        // $objects[i] = Obj{next: UID(i+1)} for 10_000 objects: deep but acyclic.
        let n = 10_000u64;
        let mut objs = vec![Plist::String("$null".into())];
        for i in 1..=n {
            let next = if i == n { 0 } else { i + 1 };
            objs.push(Plist::Dict(vec![
                ("next".into(), Plist::Uid(next)),
                ("$class".into(), Plist::Uid(n + 1)),
            ]));
        }
        objs.push(Plist::Dict(vec![(
            "$classname".into(),
            Plist::String("C".into()),
        )]));
        let p = Plist::Dict(vec![
            ("$version".into(), Plist::Integer(ARCHIVE_VERSION)),
            ("$archiver".into(), Plist::String(ARCHIVER.into())),
            (
                "$top".into(),
                Plist::Dict(vec![("root".into(), Plist::Uid(1))]),
            ),
            ("$objects".into(), Plist::Array(objs)),
        ]);
        let err = unarchive(&bplist::to_bytes(&p)).unwrap_err();
        assert!(err.to_string().contains("deeply"), "{err}");
    }

    #[test]
    fn rejects_bad_archives() {
        let bad_archiver = Plist::Dict(vec![("$archiver".into(), Plist::String("X".into()))]);
        assert!(unarchive_top(&bad_archiver).is_err());
        // object 1 refers to itself through a field
        let cyclic = Plist::Dict(vec![
            ("$version".into(), Plist::Integer(ARCHIVE_VERSION)),
            ("$archiver".into(), Plist::String(ARCHIVER.into())),
            (
                "$top".into(),
                Plist::Dict(vec![("root".into(), Plist::Uid(1))]),
            ),
            (
                "$objects".into(),
                Plist::Array(vec![
                    Plist::String("$null".into()),
                    Plist::Dict(vec![
                        ("self".into(), Plist::Uid(1)),
                        ("$class".into(), Plist::Uid(2)),
                    ]),
                    Plist::Dict(vec![("$classname".into(), Plist::String("C".into()))]),
                ]),
            ),
        ]);
        let err = unarchive_top(&cyclic).unwrap_err();
        assert!(err.to_string().contains("cycle"), "{err}");
    }
}
