//! Reading a FORJEN document: valid JSON, a `schema` this desktop was written for, then a shape.

use crate::trf;
use serde::de::DeserializeOwned;

/// The newest `schema` of each document the desktop reads. A newer one is refused, as the contract asks.
pub const KNOWN_SCHEMA: u64 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum DocError {
    NotJson(String),
    /// The document is newer than this desktop: it must not be read as if it were an older one.
    Newer {
        name: &'static str,
        schema: u64,
    },
    Shape {
        name: &'static str,
        error: String,
    },
}

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocError::NotJson(e) => f.write_str(&trf!("the answer is not JSON: {error}", error = e)),
            DocError::Newer { name, schema } => {
                f.write_str(&trf!(
                    "{name} schema {schema} is newer than this desktop reads ({known}): update FORJEN Desktop",
                    name = name,
                    schema = schema,
                    known = KNOWN_SCHEMA
                ))
            }
            DocError::Shape { name, error } => f.write_str(&trf!("{name} is not in the shape expected: {error}", name = name, error = error)),
        }
    }
}

/// Parses `bytes` as the document `name`. Documents without `schema` (a few bare lists) are accepted.
pub fn read<T: DeserializeOwned>(bytes: &[u8], name: &'static str) -> Result<T, DocError> {
    let value = serde_json::from_slice(bytes).map_err(|e| DocError::NotJson(e.to_string()))?;
    from_value(value, name)
}

pub fn from_value<T: DeserializeOwned>(value: serde_json::Value, name: &'static str) -> Result<T, DocError> {
    if let Some(schema) = value.get("schema").and_then(serde_json::Value::as_u64)
        && schema > KNOWN_SCHEMA
    {
        return Err(DocError::Newer { name, schema });
    }
    serde_json::from_value(value).map_err(|e| DocError::Shape { name, error: e.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize, Debug)]
    struct Doc {
        a: u32,
    }

    #[test]
    fn a_newer_schema_is_refused() {
        assert_eq!(read::<Doc>(br#"{"schema":2,"a":1}"#, "x").unwrap_err(), DocError::Newer { name: "x", schema: 2 });
        assert_eq!(read::<Doc>(br#"{"schema":1,"a":1,"later":true}"#, "x").unwrap().a, 1);
        assert!(matches!(read::<Doc>(b"nope", "x"), Err(DocError::NotJson(_))));
        assert!(matches!(read::<Doc>(br#"{"schema":1}"#, "x"), Err(DocError::Shape { .. })));
    }
}
