//! JSON as the gate reads it: keys in their order, and, where a request is checked, each key once
//! (so a service that reads a repeated key another way can't be told one thing while the gate
//! sees another). Written back as Python's `json.dumps` writes it, so the answers the box gets and
//! the log read as they did.

use std::collections::HashMap;
use std::fmt;
use std::fmt::Write as _;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};

/// A JSON value, its objects' keys in the order they came.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Num(serde_json::Number),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Self>),
    /// An object: its keys in order, each once.
    Obj(Vec<(String, Self)>),
}

impl Json {
    /// The value at `key`, for an object.
    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The string, for a string.
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Whether Python reads it as true: not null, false, zero or empty.
    pub(crate) fn truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Num(n) => n.as_f64().is_some_and(|f| f != 0.0),
            Self::Str(s) => !s.is_empty(),
            Self::Arr(items) => !items.is_empty(),
            Self::Obj(fields) => !fields.is_empty(),
        }
    }

    /// An object from these fields.
    pub(crate) fn obj(fields: &[(&str, Self)]) -> Self {
        Self::Obj(
            fields
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect(),
        )
    }

    /// A string value.
    pub(crate) fn str(s: &str) -> Self {
        Self::Str(s.to_string())
    }
}

/// Reads JSON with each key once in every object; None if it isn't that.
pub(crate) fn strict(raw: &[u8]) -> Option<Json> {
    parse(raw, true)
}

/// Reads JSON as Python does: a repeated key keeps its first place and its last value.
pub(crate) fn lenient(raw: &[u8]) -> Option<Json> {
    parse(raw, false)
}

fn parse(raw: &[u8], strict: bool) -> Option<Json> {
    let mut de = serde_json::Deserializer::from_slice(raw);
    let value = Seed { strict }.deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(value)
}

/// How a value is read: strict refuses a repeated key.
#[derive(Clone, Copy)]
struct Seed {
    strict: bool,
}

impl<'de> DeserializeSeed<'de> for Seed {
    type Value = Json;

    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Seed {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, b: bool) -> Result<Json, E> {
        Ok(Json::Bool(b))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Json, E> {
        Ok(Json::Num(n.into()))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Json, E> {
        Ok(Json::Num(n.into()))
    }

    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Json, E> {
        serde_json::Number::from_f64(n)
            .map(Json::Num)
            .ok_or_else(|| E::custom("not a number"))
    }

    fn visit_str<E>(self, s: &str) -> Result<Json, E> {
        Ok(Json::Str(s.to_string()))
    }

    fn visit_string<E>(self, s: String) -> Result<Json, E> {
        Ok(Json::Str(s))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        Ok(Json::Arr(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut fields: Vec<(String, Json)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(self)?;
            if let Some(&i) = at.get(&key) {
                if self.strict {
                    return Err(de::Error::custom("a key repeats"));
                }
                fields[i].1 = value;
            } else {
                at.insert(key.clone(), fields.len());
                fields.push((key, value));
            }
        }
        Ok(Json::Obj(fields))
    }
}

/// The value as Python's `json.dumps` writes it: `", "` and `": "` between, and every character
/// past ASCII escaped.
pub(crate) fn dumps(value: &Json) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

fn write(out: &mut String, value: &Json) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => out.push_str(&n.to_string()),
        Json::Str(s) => write_str(out, s),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write(out, item);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (i, (k, v)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_str(out, k);
                out.push_str(": ");
                write(out, v);
            }
            out.push('}');
        }
    }
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

/// A string as Python's `repr` shows it: in single quotes unless it holds one and no double.
pub(crate) fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if c == quote => {
                out.push('\\');
                out.push(c);
            }
            _ if c.is_control() => out.push_str(&escaped(c)),
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn escaped(c: char) -> String {
    let n = u32::from(c);
    if n < 0x100 {
        format!("\\x{n:02x}")
    } else if n < 0x10000 {
        format!("\\u{n:04x}")
    } else {
        format!("\\U{n:08x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_key_is_refused_where_requests_are_checked() {
        assert!(strict(br#"{"tools": [], "tools": [{"type": "mcp"}]}"#).is_none());
        assert!(strict(br#"{"a": {"b": 1, "b": 2}}"#).is_none());
        let kept = lenient(br#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
        assert_eq!(dumps(&kept), r#"{"a": 3, "b": 2}"#);
        assert!(strict(b"{\"a\": 1} x").is_none());
        assert!(strict(b"NaN").is_none());
    }

    #[test]
    fn it_writes_as_python_does() {
        let v = strict("{\"z\": [1, 2.5, true, null], \"é\": \"a\\\"\\n\u{1F600}\"}".as_bytes())
            .unwrap();
        assert_eq!(
            dumps(&v),
            r#"{"z": [1, 2.5, true, null], "\u00e9": "a\"\n\ud83d\ude00"}"#
        );
        assert_eq!(py_repr("mcp"), "'mcp'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("a\u{1}b"), "'a\\x01b'");
    }

    #[test]
    fn truth_is_pythons() {
        for (raw, truth) in [
            ("null", false),
            ("0", false),
            ("0.0", false),
            ("\"\"", false),
            ("[]", false),
            ("{}", false),
            ("1", true),
            ("\"x\"", true),
            ("[0]", true),
            ("{\"a\": 0}", true),
        ] {
            assert_eq!(strict(raw.as_bytes()).unwrap().truthy(), truth, "{raw}");
        }
    }
}
