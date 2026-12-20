//! JSON text of a result, written without building a `serde_json::Value`
//! first and byte for byte equal to `serde_json::to_vec(&serde_json::to_value(x)?)`.
//!
//! A `Value` object is a `BTreeMap`: its keys come out in byte order, and a
//! repeated key keeps its last value. A derived `Serialize` writes fields in
//! declaration order, so each object here is written in place and then
//! reordered when its keys are not already in order. Scalars are written by
//! `serde_json`'s own serializer; an `f32` is widened to `f64` first, as
//! `Value` stores it, and an integer of 128 bits outside the 64-bit range
//! is refused, as `Value` refuses it.

use serde::Serialize;
use serde::ser::{self, Serializer as _};
use serde_json::{Error, Value};

/// Largest buffer a thread keeps for its next result: a page is
/// encoded into it instead of into a new buffer, so that paging through
/// history does not leave freed large buffers with the allocator
/// (ADR 0089).
const MAX_SPARE_BYTES: usize = 4 << 20;

thread_local! {
    static SPARE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The JSON text of `value`, with the bytes `serde_json::to_value` and then
/// `serde_json::to_vec` would give.
#[cfg(test)]
pub(super) fn to_vec<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut writer = Writer {
        out: SPARE.take(),
        ..Writer::default()
    };
    value.serialize(&mut writer)?;
    Ok(writer.out)
}

/// The JSON text of `value`, with the bytes `serde_json::to_value` and then
/// `serde_json::to_vec` would give, except that each long identity is
/// written once, in a table beside the
/// text, and named in the text by `~` and its index; a string that starts
/// with `~` gets one more. A page of hybrid messages names each author's
/// 4 KB key once instead of twice per message (ADR 0089). Pass the text to
/// [`give_back`] once it is written.
pub(super) fn to_interned<T: Serialize + ?Sized>(value: &T) -> Result<Encoded, Error> {
    let mut writer = Writer {
        out: SPARE.take(),
        intern: true,
        ..Writer::default()
    };
    value.serialize(&mut writer)?;
    let identities = (writer.escaped || !writer.identities.is_empty()).then_some(writer.identities);
    Ok(Encoded {
        text: writer.out,
        identities,
    })
}

/// Keeps `text`, written, for the next result encoded on this thread,
/// unless it is larger than [`MAX_SPARE_BYTES`] or a larger one is kept.
pub(super) fn give_back(mut text: Vec<u8>) {
    if text.capacity() > MAX_SPARE_BYTES {
        return;
    }
    text.clear();
    SPARE.with_borrow_mut(|spare| {
        if spare.capacity() < text.capacity() {
            *spare = text;
        }
    });
}

/// An object key: a field name, or a map key kept in [`Writer::keys`].
#[derive(Clone, Copy)]
enum Key {
    Field(&'static str),
    Kept(usize, usize),
}

impl Key {
    fn text(self, keys: &str) -> &str {
        match self {
            Self::Field(name) => name,
            Self::Kept(start, end) => &keys[start..end],
        }
    }
}

/// One `"key":value` member written to [`Writer::out`].
struct Member {
    key: Key,
    start: usize,
    end: usize,
}

#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    /// Members of the objects being written, innermost last.
    members: Vec<Member>,
    /// Map keys of the objects being written.
    keys: String,
    /// Where an object is reordered before it replaces its text in `out`.
    scratch: Vec<u8>,
    order: Vec<usize>,
    /// The members to write of objects whose keys are these field names,
    /// or `None` when they are in order already.
    orders: Vec<(Vec<&'static str>, Option<Vec<usize>>)>,
    /// Long identities written once, each string naming one as `~` and its
    /// index; and whether a string was escaped (ADR 0089).
    identities: Vec<String>,
    identity_index: std::collections::HashMap<String, usize>,
    escaped: bool,
    /// Whether strings are interned and escaped, by [`to_interned`].
    intern: bool,
}

/// The JSON text of a result, and the table of identities its strings
/// name, when it names any or escapes a string.
pub(super) struct Encoded {
    pub(super) text: Vec<u8>,
    pub(super) identities: Option<Vec<String>>,
}

/// Shortest identity text written once per result: a classic key's, 69
/// characters, the shortest of any suite. A hybrid key's is 4,103.
const MIN_INTERNED_IDENTITY: usize = 69;

/// Whether `text` is an identity's text form long enough to intern:
/// four hexadecimal digits of suite, a colon, and the key in hexadecimal.
fn long_identity(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= MIN_INTERNED_IDENTITY
        && bytes[4] == b':'
        && bytes[..4]
            .iter()
            .chain(&bytes[5..])
            .all(u8::is_ascii_hexdigit)
}

impl Writer {
    fn json(&mut self) -> serde_json::Serializer<&mut Vec<u8>> {
        serde_json::Serializer::new(&mut self.out)
    }

    fn string(&mut self, text: &str) -> Result<(), Error> {
        text.serialize(&mut self.json())
    }

    /// Writes a string value: a long identity as `~` and its index in the
    /// table, a string that starts with `~` with one more, any other as
    /// it is.
    fn value_string(&mut self, text: &str) -> Result<(), Error> {
        if !self.intern {
            return self.string(text);
        }
        if long_identity(text) {
            let next = self.identities.len();
            let index = *self.identity_index.entry(text.to_owned()).or_insert(next);
            if index == next {
                self.identities.push(text.to_owned());
            }
            return self.string(&format!("~{index}"));
        }
        if text.starts_with('~') {
            self.escaped = true;
            return self.string(&format!("~{text}"));
        }
        self.string(text)
    }

    fn object(&mut self) -> Object<'_> {
        let start = self.out.len();
        self.out.push(b'{');
        Object {
            members: self.members.len(),
            keys: self.keys.len(),
            writer: self,
            start,
            pending: None,
            variant: false,
        }
    }

    /// Writes `{"variant":` before a value that a closing brace ends.
    fn variant(&mut self, variant: &'static str) -> Result<(), Error> {
        self.out.push(b'{');
        self.string(variant)?;
        self.out.push(b':');
        Ok(())
    }
}

/// Orders of field sets kept per result; more are found anew each time.
const MAX_ORDERS: usize = 64;

/// Whether the keys of `own` are in byte order without repeats. When they
/// are not, `kept` becomes the members to write, in order: sorted by key,
/// and of a repeated key the last, the one a map keeps.
fn keep(own: &[Member], keys: &str, kept: &mut Vec<usize>) -> bool {
    let key = |at: usize| own[at].key.text(keys);
    if (1..own.len()).all(|at| key(at - 1) < key(at)) {
        return true;
    }
    // A stable sort keeps repeated keys in writing order.
    kept.clear();
    kept.extend(0..own.len());
    kept.sort_by(|&a, &b| key(a).cmp(key(b)));
    let mut write = 0;
    for read in 0..kept.len() {
        if kept
            .get(read + 1)
            .is_some_and(|&next| key(next) == key(kept[read]))
        {
            continue;
        }
        kept[write] = kept[read];
        write += 1;
    }
    kept.truncate(write);
    false
}

/// An object being written; its members are reordered when it ends.
struct Object<'a> {
    writer: &'a mut Writer,
    start: usize,
    /// The object's first entry in [`Writer::members`].
    members: usize,
    /// The object's first byte in [`Writer::keys`].
    keys: usize,
    /// A map key written before its value.
    pending: Option<Key>,
    /// Whether the object is the value of an enum variant's object.
    variant: bool,
}

impl Object<'_> {
    fn member<T: Serialize + ?Sized>(&mut self, key: Key, value: &T) -> Result<(), Error> {
        let writer = &mut *self.writer;
        if writer.members.len() > self.members {
            writer.out.push(b',');
        }
        let start = writer.out.len();
        match key {
            Key::Field(name) => writer.string(name)?,
            Key::Kept(from, to) => {
                // `keys` is not borrowed while `out` is written.
                let keys = std::mem::take(&mut writer.keys);
                let written = writer.string(&keys[from..to]);
                writer.keys = keys;
                written?;
            }
        }
        writer.out.push(b':');
        value.serialize(&mut *writer)?;
        let end = writer.out.len();
        writer.members.push(Member { key, start, end });
        Ok(())
    }

    fn finish(self) -> Result<(), Error> {
        let Writer {
            out,
            members,
            keys,
            scratch,
            order,
            orders,
            ..
        } = self.writer;
        let own = &members[self.members..];
        // Objects of one type with the same fields present are reordered
        // alike, so their order is found once per result.
        let fields = own.iter().all(|member| matches!(member.key, Key::Field(_)));
        let same = |names: &[&'static str]| {
            names.len() == own.len()
                && names.iter().zip(own).all(|(name, member)| {
                    matches!(member.key, Key::Field(field) if std::ptr::eq(field, *name))
                })
        };
        let cached = fields
            .then(|| orders.iter().find(|(names, _)| same(names)))
            .flatten();
        let kept = match cached {
            Some((_, kept)) => kept.as_deref(),
            None => {
                let sorted = keep(own, keys, order);
                if fields && orders.len() < MAX_ORDERS {
                    let names = own
                        .iter()
                        .filter_map(|member| match member.key {
                            Key::Field(name) => Some(name),
                            Key::Kept(..) => None,
                        })
                        .collect();
                    orders.push((names, (!sorted).then(|| order.clone())));
                }
                (!sorted).then_some(order.as_slice())
            }
        };
        match kept {
            None => out.push(b'}'),
            Some(kept) => {
                scratch.clear();
                scratch.push(b'{');
                for (index, &at) in kept.iter().enumerate() {
                    if index != 0 {
                        scratch.push(b',');
                    }
                    scratch.extend_from_slice(&out[own[at].start..own[at].end]);
                }
                scratch.push(b'}');
                if self.start == 0 {
                    // The result itself: its text is all of `out`.
                    std::mem::swap(out, scratch);
                } else {
                    out.truncate(self.start);
                    out.extend_from_slice(scratch);
                }
            }
        }
        members.truncate(self.members);
        keys.truncate(self.keys);
        if self.variant {
            out.push(b'}');
        }
        Ok(())
    }
}

impl ser::SerializeMap for Object<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        // The key text a `Value` map would hold, from `serde_json` itself.
        let mut map = serde_json::value::Serializer.serialize_map(Some(1))?;
        map.serialize_entry(key, &())?;
        let Value::Object(map) = map.end()? else {
            unreachable!("a map serializes as an object");
        };
        let text = map.keys().next().expect("one entry");
        let start = self.writer.keys.len();
        self.writer.keys.push_str(text);
        self.pending = Some(Key::Kept(start, self.writer.keys.len()));
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .pending
            .take()
            .expect("serialize_key before serialize_value");
        self.member(key, value)
    }

    fn end(self) -> Result<(), Error> {
        self.finish()
    }
}

impl ser::SerializeStruct for Object<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.member(Key::Field(key), value)
    }

    fn end(self) -> Result<(), Error> {
        self.finish()
    }
}

impl ser::SerializeStructVariant for Object<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.member(Key::Field(key), value)
    }

    fn end(self) -> Result<(), Error> {
        self.finish()
    }
}

/// An array being written, or with `variant`, the array of an enum
/// variant's object.
struct Array<'a> {
    writer: &'a mut Writer,
    first: bool,
    variant: bool,
}

impl Array<'_> {
    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        if !self.first {
            self.writer.out.push(b',');
        }
        self.first = false;
        value.serialize(&mut *self.writer)
    }

    fn finish(self) -> Result<(), Error> {
        self.writer.out.push(b']');
        if self.variant {
            self.writer.out.push(b'}');
        }
        Ok(())
    }
}

macro_rules! array {
    ($trait:ident, $method:ident) => {
        impl ser::$trait for Array<'_> {
            type Ok = ();
            type Error = Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
                self.element(value)
            }

            fn end(self) -> Result<(), Error> {
                self.finish()
            }
        }
    };
}

array!(SerializeSeq, serialize_element);
array!(SerializeTuple, serialize_element);
array!(SerializeTupleStruct, serialize_field);
array!(SerializeTupleVariant, serialize_field);

macro_rules! scalar {
    ($($method:ident: $type:ty),* $(,)?) => {
        $(
            fn $method(self, value: $type) -> Result<(), Error> {
                value.serialize(&mut self.json())
            }
        )*
    };
}

impl<'a> ser::Serializer for &'a mut Writer {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Array<'a>;
    type SerializeTuple = Array<'a>;
    type SerializeTupleStruct = Array<'a>;
    type SerializeTupleVariant = Array<'a>;
    type SerializeMap = Object<'a>;
    type SerializeStruct = Object<'a>;
    type SerializeStructVariant = Object<'a>;

    scalar!(
        serialize_bool: bool,
        serialize_i8: i8,
        serialize_i16: i16,
        serialize_i32: i32,
        serialize_i64: i64,
        serialize_u8: u8,
        serialize_u16: u16,
        serialize_u32: u32,
        serialize_u64: u64,
        serialize_f64: f64,
    );

    fn serialize_str(self, value: &str) -> Result<(), Error> {
        self.value_string(value)
    }

    fn serialize_i128(self, value: i128) -> Result<(), Error> {
        if let Ok(value) = u64::try_from(value) {
            self.serialize_u64(value)
        } else if let Ok(value) = i64::try_from(value) {
            self.serialize_i64(value)
        } else {
            Err(ser::Error::custom("number out of range"))
        }
    }

    fn serialize_u128(self, value: u128) -> Result<(), Error> {
        match u64::try_from(value) {
            Ok(value) => self.serialize_u64(value),
            Err(_) => Err(ser::Error::custom("number out of range")),
        }
    }

    fn serialize_f32(self, value: f32) -> Result<(), Error> {
        self.serialize_f64(f64::from(value))
    }

    fn serialize_char(self, value: char) -> Result<(), Error> {
        self.serialize_str(value.encode_utf8(&mut [0; 4]))
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        use ser::SerializeSeq as _;
        let mut array = self.serialize_seq(Some(value.len()))?;
        for byte in value {
            array.serialize_element(byte)?;
        }
        array.end()
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        ().serialize(&mut self.json())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<(), Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.variant(variant)?;
        value.serialize(&mut *self)?;
        self.out.push(b'}');
        Ok(())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Array<'a>, Error> {
        self.out.push(b'[');
        Ok(Array {
            writer: self,
            first: true,
            variant: false,
        })
    }

    fn serialize_tuple(self, len: usize) -> Result<Array<'a>, Error> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<Array<'a>, Error> {
        self.serialize_seq(Some(len))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Array<'a>, Error> {
        self.variant(variant)?;
        let mut array = self.serialize_seq(Some(len))?;
        array.variant = true;
        Ok(array)
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Object<'a>, Error> {
        Ok(self.object())
    }

    fn serialize_struct(self, name: &'static str, _len: usize) -> Result<Object<'a>, Error> {
        if name == "$serde_json::private::RawValue" {
            // `Value` parses raw JSON text; this writer does not.
            return Err(ser::Error::custom("raw JSON values are not supported"));
        }
        Ok(self.object())
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<Object<'a>, Error> {
        self.variant(variant)?;
        let mut object = self.object();
        object.variant = true;
        Ok(object)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn interned_identities_restore_to_the_same_value() {
        let long = format!("0003:{}", "ab".repeat(2049));
        let value = serde_json::json!({
            "items": [
                {"author": long, "owner": long, "text": "~2"},
                {"author": long, "text": "~~x", "note": "~"},
            ],
        });
        let encoded = super::to_interned(&value).unwrap();
        assert_eq!(
            encoded.identities.as_deref(),
            Some(std::slice::from_ref(&long))
        );
        assert!(encoded.text.len() < long.len());
        let response = airc_api::api::Response {
            ok: true,
            result: Some(serde_json::from_slice(&encoded.text).unwrap()),
            error: None,
            identities: encoded.identities,
        };
        assert_eq!(response.into_result().unwrap().unwrap(), value);
    }
    use std::collections::{BTreeMap, HashMap};

    use serde::Serialize;
    use serde_json::json;

    use super::to_vec;
    use crate::api;

    /// Asserts that `value` is written as `serde_json` writes its `Value`.
    #[track_caller]
    fn same<T: Serialize + ?Sized>(value: &T) {
        let expected = serde_json::to_vec(&serde_json::to_value(value).unwrap()).unwrap();
        let written = to_vec(value).unwrap();
        assert_eq!(
            String::from_utf8(written).unwrap(),
            String::from_utf8(expected).unwrap()
        );
    }

    fn message(position: u64) -> serde_json::Value {
        json!({
            "position": position,
            "id": format!("msg:{position:064x}"),
            "sub": position.is_multiple_of(3).then_some("msg:00ff"),
            "author": "0003:ab\u{e9}\"\\\n\u{1}",
            "owner": "0003:cd",
            "author_kind": position.is_multiple_of(2).then_some("agent"),
            "timestamp_ms": u64::MAX - position,
            "kind": if position % 8 == 3 { "retracted" } else { "chat" },
            "text": "text with \"quotes\", \t tabs, \u{7f} and \u{1f600}",
            "refers_to": null,
            "mentions": ["0003:ef", "0003:01"],
            "attachments": if position.is_multiple_of(4) {
                json!([{ "blob": "blob:1", "size": 3, "media_type": "text/plain", "name": null }])
            } else {
                json!([])
            },
            "forwarded": position.is_multiple_of(5)
                .then(|| json!({ "channel": "chan:1", "message": "msg:2" })),
            "addressed": position.is_multiple_of(7),
            "hops": 255,
            "edited": (position % 4 == 1)
                .then(|| json!({ "revision": "msg:3", "timestamp_ms": 0, "edits": 2 })),
            "retraction": (position % 8 == 3).then(|| json!({
                "id": "msg:4", "by": "0003:ab", "kind": "moderation", "visibility": "hidden",
                "reason": { "code": "spam", "text": "\u{0}" },
            })),
            "notice": position.is_multiple_of(6).then(|| json!({
                "channel": "chan:1", "message": "msg:5", "reason": { "code": "other" },
            })),
        })
    }

    #[test]
    fn pages_are_written_as_their_values() {
        let items: Vec<api::Message> = (0..24)
            .map(|position| serde_json::from_value(message(position)).unwrap())
            .collect();
        let changes: Vec<api::MessageChange> = serde_json::from_value(json!([
            { "message": "msg:6", "edited": { "revision": "msg:7", "timestamp_ms": 1, "edits": 1 } },
            { "message": "msg:8" },
        ]))
        .unwrap();
        same(&api::Messages {
            items: items.clone(),
            omitted: 2,
            cursor: 7,
            next: 23,
            more: true,
            changes,
        });
        let page = api::HistoryPage {
            items,
            omitted: 0,
            cursor: 0,
            older: false,
        };
        same(&page);
        same(&api::HistoryPage {
            items: Vec::new(),
            omitted: 4,
            cursor: 0,
            older: true,
        });
        let activity: Vec<api::MessageActivity> = serde_json::from_value(json!([{
            "message": "msg:9", "root": null, "replies": 2, "last_reply_ms": 5,
            "participants": ["0003:ab"],
            "reactions": [{ "emoji": "\u{1f44d}", "count": 1, "reactors": ["0003:ab"], "mine": true }],
            "watched": false,
        }]))
        .unwrap();
        same(&api::TimelinePage {
            page,
            newer: true,
            activity,
        });
    }

    #[derive(Serialize)]
    enum Variant {
        Unit,
        Newtype(u8),
        Tuple(i8, f32),
        Struct { z: bool, a: Option<char> },
    }

    #[derive(Serialize)]
    #[serde(tag = "type")]
    enum Tagged {
        Zebra { b: u16, a: i128 },
    }

    #[derive(Serialize)]
    struct Ordered {
        a: u32,
        b: (),
        #[serde(with = "serde_bytes_like")]
        c: Vec<u8>,
    }

    mod serde_bytes_like {
        pub(super) fn serialize<S: serde::Serializer>(
            bytes: &[u8],
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            serializer.serialize_bytes(bytes)
        }
    }

    #[derive(Serialize)]
    struct Flattened {
        z: u8,
        #[serde(flatten)]
        rest: BTreeMap<String, u8>,
        y: u128,
    }

    #[test]
    fn other_shapes_are_written_as_their_values() {
        same(&vec![
            Variant::Unit,
            Variant::Newtype(1),
            Variant::Tuple(-1, 0.1),
            Variant::Struct {
                z: true,
                a: Some('\u{1f600}'),
            },
            Variant::Struct { z: false, a: None },
        ]);
        same(&Tagged::Zebra { b: 1, a: -5 });
        same(&Ordered {
            a: 1,
            b: (),
            c: vec![0, 255],
        });
        same(&[f64::NAN, f64::INFINITY, 1e300, -0.0, 0.3]);
        same(&[f32::NAN, 1.1, 16_777_217.0]);
        same(&HashMap::from([(3i64, "c"), (-1, "a"), (20, "b")]));
        same(&HashMap::from([(true, 1), (false, 2)]));
        same(&BTreeMap::from([
            ("b\"", json!({ "y": 1, "x": [{}] })),
            ("a", json!(null)),
        ]));
        // A key written twice keeps its last value, as a map does.
        same(&Flattened {
            z: 1,
            rest: BTreeMap::from([("z".to_owned(), 2), ("a".to_owned(), 3)]),
            y: u128::from(u64::MAX),
        });
        same(&json!({}));
        same(&Vec::<u8>::new());
        // Objects of one field set share a found order, which also keeps
        // the last of a repeated field.
        same(&vec![
            Repeated { z: 1, x: 2, a: 3 },
            Repeated { z: 4, x: 5, a: 6 },
        ]);
    }

    #[derive(Serialize)]
    struct Repeated {
        z: u8,
        #[serde(rename = "a")]
        x: u8,
        a: u8,
    }

    #[test]
    fn integers_a_value_cannot_hold_are_refused() {
        assert!(serde_json::to_value(u128::MAX).is_err());
        assert!(to_vec(&u128::MAX).is_err());
        assert!(to_vec(&i128::MIN).is_err());
    }
}
