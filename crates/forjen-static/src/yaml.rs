//! YAML read as untrusted data, into a JSON value: for the CI files a repository holds. Nothing in a
//! document is executed or fetched.
//!
//! - Aliases are expanded, merge keys (`<<`) are applied without overriding a key the mapping has, and
//!   a later duplicate key wins.
//! - The total of nodes, aliases included, is bounded: a document that expands past it (the "billion
//!   laughs") is refused, not truncated.
//! - A tag the CI systems give a meaning to stays visible: `!reference [job, key]` becomes
//!   `{"!reference": ["job", "key"]}` for the reader to resolve. Other application tags are dropped.
//! - Plain scalars are typed by YAML 1.2's core schema (`true`, `null`, numbers); everything else,
//!   `on`, `yes` and `off` included, is a string, as GitHub Actions reads them.

use granit_parser::{Event, Parser, ScalarStyle, Tag};
use serde_json::{Map, Value};

/// The most nodes one document may expand to, aliases included.
pub const MAX_NODES: usize = 200_000;
/// The deepest nesting accepted.
pub const MAX_DEPTH: usize = 128;

/// The key a `!reference` sequence becomes.
pub const REFERENCE: &str = "!reference";

/// The first document of `text`, or none for an empty stream.
pub fn parse(text: &str) -> Result<Value, String> {
    let options = granit_parser::options! { emit_comments: false };
    let mut reader = Reader { anchors: Vec::new(), nodes: 0, stack: Vec::new(), done: None };
    for next in Parser::new_from_str_with_options(text, options) {
        let (event, span) = next.map_err(|e| format!("line {}: {e}", e.marker().line()))?;
        if matches!(event, Event::DocumentEnd) && reader.done.is_some() {
            break;
        }
        if let Some((value, anchor)) = reader.node(event, span.start.line())? {
            reader.place(value, anchor)?;
        }
    }
    Ok(reader.done.unwrap_or(Value::Null))
}

enum Frame {
    /// Items, anchor, whether it is tagged `!reference`.
    Seq(Vec<Value>, usize, bool),
    /// Entries, the key waiting for its value, anchor.
    Map(Map<String, Value>, Option<String>, usize),
}

struct Reader {
    anchors: Vec<(usize, Value)>,
    nodes: usize,
    stack: Vec<Frame>,
    done: Option<Value>,
}

impl Reader {
    /// The value an event completes, with its anchor; none for an event that opens a collection or says
    /// nothing.
    fn node(&mut self, event: Event<'_>, line: usize) -> Result<Option<(Value, usize)>, String> {
        let node = match event {
            Event::Scalar(text, style, anchor, tag) => (scalar(&text, style, tag.as_deref()), anchor),
            Event::Alias(id) => {
                let value = self.anchors.iter().rev().find(|(a, _)| *a == id).map(|(_, v)| v.clone());
                let value = value.ok_or_else(|| format!("line {line}: an alias to an unknown anchor"))?;
                self.count(weight(&value))?;
                (value, 0)
            }
            Event::SequenceStart(_, anchor, tag) => {
                return push(&mut self.stack, Frame::Seq(Vec::new(), anchor, is_reference(tag.as_deref()))).map(|()| None);
            }
            Event::MappingStart(_, anchor, _) => return push(&mut self.stack, Frame::Map(Map::new(), None, anchor)).map(|()| None),
            Event::SequenceEnd => match self.stack.pop() {
                Some(Frame::Seq(items, anchor, true)) => (Value::Object(Map::from_iter([(REFERENCE.to_string(), Value::Array(items))])), anchor),
                Some(Frame::Seq(items, anchor, false)) => (Value::Array(items), anchor),
                _ => return Err(format!("line {line}: unbalanced sequence")),
            },
            Event::MappingEnd => match self.stack.pop() {
                Some(Frame::Map(map, _, anchor)) => (Value::Object(map), anchor),
                _ => return Err(format!("line {line}: unbalanced mapping")),
            },
            _ => return Ok(None),
        };
        Ok(Some(node))
    }

    /// A finished value, into the collection that holds it (or as the document).
    fn place(&mut self, value: Value, anchor: usize) -> Result<(), String> {
        self.count(1)?;
        if anchor != 0 {
            self.anchors.push((anchor, value.clone()));
        }
        match self.stack.last_mut() {
            None => self.done = Some(value),
            Some(Frame::Seq(items, _, _)) => items.push(value),
            Some(Frame::Map(_, key @ None, _)) => *key = Some(key_text(&value)),
            Some(Frame::Map(map, key, _)) => match key.take().unwrap_or_default() {
                merge_key if merge_key == "<<" => merge(map, value),
                key => {
                    map.insert(key, value);
                }
            },
        }
        Ok(())
    }

    fn count(&mut self, n: usize) -> Result<(), String> {
        self.nodes = self.nodes.saturating_add(n);
        if self.nodes > MAX_NODES { Err(format!("the document expands past {MAX_NODES} nodes")) } else { Ok(()) }
    }
}

fn push(stack: &mut Vec<Frame>, frame: Frame) -> Result<(), String> {
    if stack.len() >= MAX_DEPTH {
        return Err(format!("nested deeper than {MAX_DEPTH}"));
    }
    stack.push(frame);
    Ok(())
}

/// How many nodes a value holds: an alias costs what it expands to.
fn weight(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(weight).sum::<usize>(),
        Value::Object(map) => 1 + map.values().map(weight).sum::<usize>(),
        _ => 1,
    }
}

fn is_reference(tag: Option<&Tag>) -> bool {
    tag.is_some_and(|t| t.handle() == "!" && t.suffix() == "reference")
}

/// `<<: *a` or `<<: [*a, *b]`: keys the mapping does not have yet, the first source winning.
fn merge(map: &mut Map<String, Value>, value: Value) {
    let sources = match value {
        Value::Array(items) => items,
        other => vec![other],
    };
    for source in sources {
        if let Value::Object(entries) = source {
            for (k, v) in entries {
                map.entry(k).or_insert(v);
            }
        }
    }
}

fn key_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> Value {
    if style != ScalarStyle::Plain || tag.is_some_and(|t| t.suffix() == "str") {
        return Value::String(text.to_string());
    }
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        _ => {}
    }
    let looks_numeric = text.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+' || c == '.');
    if looks_numeric {
        if let Ok(n) = text.parse::<i64>() {
            return Value::from(n);
        }
        if let Ok(f) = text.parse::<f64>()
            && f.is_finite()
            && text.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c))
        {
            return Value::from(f);
        }
    }
    Value::String(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn on_stays_a_key_and_scalars_are_typed_by_the_core_schema() {
        let v = parse("on:\n  push:\n    branches: [main]\nflag: yes\nn: 3\nt: true\nq: '3'\nf: 1.5\nz:\n").unwrap();
        assert_eq!(v, json!({"on": {"push": {"branches": ["main"]}}, "flag": "yes", "n": 3, "t": true, "q": "3", "f": 1.5, "z": null}));
    }

    #[test]
    fn anchors_merge_keys_and_references() {
        let text = ".base: &base\n  image: py\n  script: [a]\njob:\n  <<: *base\n  script:\n    - !reference [.base, script]\n    - b\n";
        let v = parse(text).unwrap();
        assert_eq!(v["job"]["image"], "py");
        assert_eq!(v["job"]["script"], json!([{"!reference": [".base", "script"]}, "b"]));
    }

    #[test]
    fn an_expansion_past_the_budget_is_refused() {
        let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..8 {
            let prev = i - 1;
            text.push_str(&format!(
                "a{i}: &a{i} [*a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}]\n"
            ));
        }
        assert!(parse(&text).unwrap_err().contains("nodes"));
    }

    #[test]
    fn invalid_yaml_names_the_line() {
        assert!(parse("a: [1, 2\nb: c\n").unwrap_err().starts_with("line"));
        assert_eq!(parse("").unwrap(), Value::Null);
    }
}
