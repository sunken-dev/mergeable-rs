//! JSON as `JSON.parse` reads it, at any depth.
//!
//! V8's `JSON.parse` has no nesting limit (measured in mergeable-js-sut:6f55264: a signed
//! webhook body nested 5,000,000 arrays deep is accepted). `serde_json` stops at 128 levels
//! unless its `unbounded_depth` feature lifts the limit, and then needs `serde_stacker` to
//! grow the stack while it recurses (`serde_json`'s `disable_recursion_limit` documentation).
//! A deep [`serde_json::Value`] also overflows the stack when it is dropped, printed or
//! compared recursively, so a parsed document is held as a [`Json`], whose drop is iterative
//! and whose `Debug` does not descend (decision 8 item 6).

use std::fmt;
use std::ops::Deref;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// A parsed JSON document of any depth.
#[derive(Default)]
pub struct Json(Value);

impl Json {
    /// Parses `text` as `JSON.parse` accepts it, without a depth limit.
    ///
    /// The text is read into a tree of private nodes whose drop is iterative, so values that a syntax
    /// error leaves half built are dropped without recursion; the tree is then moved into a
    /// [`Value`] without recursion, a repeated object name keeping its last value as in
    /// `JSON.parse`.
    ///
    /// # Errors
    /// Fails where `serde_json` rejects the text: invalid JSON, and also a lone surrogate escape
    /// or a number outside the `f64` range, which `JSON.parse` accepts (decision 8 item 6).
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        deserializer.disable_recursion_limit();
        let node = Node::deserialize(serde_stacker::Deserializer::new(&mut deserializer))?;
        deserializer.end()?;
        Ok(Self(node.into_value()))
    }
}

/// A parsed JSON value before it becomes a [`Value`]; objects keep every member as read.
#[derive(Default)]
enum Node {
    #[default]
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl Drop for Node {
    fn drop(&mut self) {
        let mut pending = match self {
            Self::Array(items) => std::mem::take(items),
            Self::Object(members) => std::mem::take(members)
                .into_iter()
                .map(|(_, member)| member)
                .collect(),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) => return,
        };
        while let Some(mut node) = pending.pop() {
            match &mut node {
                Self::Array(items) => pending.append(items),
                Self::Object(members) => {
                    pending.extend(
                        std::mem::take(members)
                            .into_iter()
                            .map(|(_, member)| member),
                    );
                }
                Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) => {}
            }
        }
    }
}

/// An array or object whose children are being moved into [`Value`]s.
enum Building {
    Array(std::vec::IntoIter<Node>, Vec<Value>),
    Object(
        std::vec::IntoIter<(String, Node)>,
        Option<String>,
        Map<String, Value>,
    ),
}

impl Node {
    /// Moves the tree into a [`Value`], depth first, with an explicit stack.
    fn into_value(mut self) -> Value {
        let mut building: Vec<Building> = Vec::new();
        let mut next = Some(std::mem::take(&mut self));
        loop {
            let mut done = next.take().and_then(|mut node| match &mut node {
                Self::Null => Some(Value::Null),
                Self::Bool(value) => Some(Value::Bool(*value)),
                Self::Number(number) => Some(Value::Number(number.clone())),
                Self::String(text) => Some(Value::String(std::mem::take(text))),
                Self::Array(items) => {
                    let items = std::mem::take(items);
                    let capacity = items.len();
                    building.push(Building::Array(
                        items.into_iter(),
                        Vec::with_capacity(capacity),
                    ));
                    None
                }
                Self::Object(members) => {
                    let members = std::mem::take(members);
                    building.push(Building::Object(members.into_iter(), None, Map::new()));
                    None
                }
            });
            loop {
                if let Some(value) = done.take() {
                    match building.last_mut() {
                        None => return value,
                        Some(Building::Array(_, values)) => values.push(value),
                        Some(Building::Object(_, name, map)) => {
                            let name = name.take().unwrap_or_default();
                            if let Some(replaced) = map.insert(name, value) {
                                drop(Json(replaced));
                            }
                        }
                    }
                }
                let child = match building.last_mut() {
                    None => return Value::Null,
                    Some(Building::Array(items, _)) => items.next(),
                    Some(Building::Object(members, name, _)) => {
                        members.next().map(|(key, member)| {
                            *name = Some(key);
                            member
                        })
                    }
                };
                if let Some(child) = child {
                    next = Some(child);
                    break;
                }
                done = building.pop().map(|finished| match finished {
                    Building::Array(_, values) => Value::Array(values),
                    Building::Object(_, _, map) => Value::Object(map),
                });
            }
        }
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Node, E> {
        Ok(Node::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Node, E> {
        Ok(Node::Number(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Node, E> {
        Ok(Node::Number(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Node, E> {
        Ok(Number::from_f64(value).map_or(Node::Null, Node::Number))
    }

    fn visit_str<E>(self, value: &str) -> Result<Node, E> {
        Ok(Node::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Node, E> {
        Ok(Node::String(value))
    }

    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Node::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut members = Vec::new();
        while let Some(name) = map.next_key()? {
            members.push((name, map.next_value()?));
        }
        Ok(Node::Object(members))
    }
}

impl Deref for Json {
    type Target = Value;

    fn deref(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for Json {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl fmt::Debug for Json {
    /// Names the kind of value only, so that a deep document is never walked.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.0 {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        write!(formatter, "Json({kind})")
    }
}

impl Drop for Json {
    fn drop(&mut self) {
        let mut pending = vec![std::mem::take(&mut self.0)];
        while let Some(mut value) = pending.pop() {
            match &mut value {
                Value::Array(items) => pending.append(items),
                Value::Object(members) => {
                    pending.extend(
                        std::mem::take(members)
                            .into_iter()
                            .map(|(_, member)| member),
                    );
                }
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Json;

    fn nested(depth: usize, open: &str, close: &str) -> String {
        format!("{}0{}", open.repeat(depth), close.repeat(depth))
    }

    /// Runs `check` on a thread with the 2 MiB stack of tokio's workers.
    fn on_a_worker_stack(check: impl FnOnce() + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(check)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn deep_values_left_by_a_syntax_error_or_a_repeated_name_drop_safely() {
        on_a_worker_stack(|| {
            let deep = nested(100_000, "[", "]");
            assert!(Json::parse(&format!("[{deep}, x]")).is_err());
            assert!(Json::parse(&format!("{{\"a\":{deep}}} x")).is_err());
            // JSON.parse keeps the last value of a repeated name.
            let json = Json::parse(&format!("{{\"a\":{deep},\"a\":1}}")).unwrap();
            assert_eq!(json["a"], 1);
        });
    }

    #[test]
    fn deep_documents_parse_and_drop() {
        on_a_worker_stack(deep_documents);
    }

    fn deep_documents() {
        for depth in [129, 100_000] {
            let arrays = Json::parse(&nested(depth, "[", "]")).unwrap();
            assert!(arrays.is_array(), "{depth}");
            let objects = Json::parse(&nested(depth, "{\"a\":", "}")).unwrap();
            assert!(objects.is_object(), "{depth}");
            assert_eq!(format!("{objects:?}"), "Json(object)");
        }
    }

    #[test]
    fn parses_like_serde_json_otherwise() {
        let json = Json::parse(" {\"a\":[1,\"x\",null],\"a\":2} ").unwrap();
        assert_eq!(*json, serde_json::json!({"a": 2}));
        for text in ["", "{", "{} x", "[1,]", "\u{feff}{}"] {
            assert!(Json::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn decimals_round_like_json_parse() {
        // JSON.stringify(JSON.parse(text)) in mergeable-js-sut:6f55264 (Node 20.20.2).
        let json = Json::parse("[9.013289605635609,7.6109899058273065]").unwrap();
        assert_eq!(json.to_string(), "[9.01328960563561,7.6109899058273065]");
    }

    #[test]
    fn lone_surrogates_and_numbers_beyond_f64_are_rejected() {
        let lone = format!("{{\"a\":\"{}ud800\"}}", '\\');
        assert!(Json::parse(&lone).is_err());
        assert!(Json::parse("{\"a\":1e400}").is_err());
    }
}
