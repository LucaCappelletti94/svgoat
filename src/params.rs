//! Animation parameters and placeholder values, both loaded from caller data.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::geom::Point;

/// A parameter bound to a placeholder value, optionally mapped linearly from `from` to `to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Placeholder key, as in `freezer.temperature`.
    pub placeholder: String,
    /// Input range of the linear map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f64; 2]>,
    /// Output range of the linear map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f64; 2]>,
}

/// One parameter value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    /// A flag.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string: a name, a direction, a label.
    Text(String),
    /// A point or a pair.
    Pair([f64; 2]),
    /// A number read from a placeholder.
    Bind(Binding),
    /// Several values.
    List(Vec<ParamValue>),
}

impl From<f64> for ParamValue {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<bool> for ParamValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for ParamValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<[f64; 2]> for ParamValue {
    fn from(value: [f64; 2]) -> Self {
        Self::Pair(value)
    }
}

impl From<Point> for ParamValue {
    fn from(value: Point) -> Self {
        Self::Pair([value.x, value.y])
    }
}

impl From<Binding> for ParamValue {
    fn from(value: Binding) -> Self {
        Self::Bind(value)
    }
}

/// Named parameters of one scene step.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Params(pub BTreeMap<String, ParamValue>);

impl Params {
    /// No parameters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a parameter.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<ParamValue>) -> Self {
        self.0.insert(name.into(), value.into());
        self
    }

    /// A parameter by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.0.get(name)
    }
}

/// A placeholder value set by whoever owns the procedure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    /// A measurement.
    Number(f64),
    /// Free text.
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => formatter.write_str(&crate::time::fmt_num(*number)),
            Self::Text(text) => formatter.write_str(text),
        }
    }
}

/// Placeholder values by key.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Values(pub BTreeMap<String, Value>);

impl Values {
    /// No values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a value.
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: Value) -> Self {
        self.0.insert(key.into(), value);
        self
    }

    /// A value by key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }
}

/// Rendered in place of a missing placeholder value.
pub const MISSING: &str = "—";

/// Replaces `{key}` tokens through `lookup`, returning the text and the keys `lookup` lacked.
pub fn substitute(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut missing = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let key_length = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
            .unwrap_or(after.len());
        if key_length > 0 && after[key_length..].starts_with('}') {
            let key = &after[..key_length];
            if let Some(value) = lookup(key) {
                out.push_str(&value);
            } else {
                out.push_str(MISSING);
                missing.push(key.to_owned());
            }
            rest = &after[key_length + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    (out, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitution_marks_missing_keys() {
        let lookup = |key: &str| (key == "a.b").then(|| "7".to_owned());
        let (text, missing) = substitute("{a.b} °C, {c} rpm, {not a key}", &lookup);
        assert_eq!(text, "7 °C, — rpm, {not a key}");
        assert_eq!(missing, ["c"]);
    }

    #[test]
    fn untagged_params_parse_from_json() {
        let params: Params = serde_json::from_str(
            r#"{"to":[1,2],"n":3,"dir":"left","on":true,"heat":{"placeholder":"oven.t","from":[0,100],"to":[1,5]}}"#,
        )
        .unwrap();
        assert_eq!(params.get("to"), Some(&ParamValue::Pair([1.0, 2.0])));
        assert_eq!(params.get("dir"), Some(&ParamValue::Text("left".into())));
        assert!(matches!(params.get("heat"), Some(ParamValue::Bind(_))));
    }
}
