//! Animation parameters and values, both loaded from caller data.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::geom::Point;

/// A parameter bound to a value, optionally mapped linearly from `from` to `to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    /// Value key, as in `freezer.temperature`.
    pub value: String,
    /// Input range of the linear map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f64; 2]>,
    /// Output range of the linear map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f64; 2]>,
}

/// A point of another instance, in a scene file a table of `anchor`, written `INSTANCE/NAME`, and
/// `by`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "AnchorTable", into = "AnchorTable")]
pub struct AnchorPoint {
    /// Instance the anchor is drawn on, in a [`Composite`](crate::composite::Composite) the role
    /// it is bound to.
    pub instance: String,
    /// Anchor of its drawing.
    pub anchor: String,
    /// Shift from the anchor, in the units the point is read in.
    pub by: [f64; 2],
}

/// [`AnchorPoint`] as a scene file writes it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnchorTable {
    anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<[f64; 2]>,
}

/// Text that names no anchor of an instance.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not written `INSTANCE/NAME`")]
pub struct AnchorNameError(pub String);

impl TryFrom<AnchorTable> for AnchorPoint {
    type Error = AnchorNameError;

    fn try_from(table: AnchorTable) -> Result<Self, AnchorNameError> {
        match table.anchor.split_once('/') {
            Some((instance, anchor)) if !instance.is_empty() && !anchor.is_empty() => {
                Ok(Self::new(instance, anchor).by(table.by.unwrap_or_default()))
            }
            _ => Err(AnchorNameError(table.anchor)),
        }
    }
}

impl From<AnchorPoint> for AnchorTable {
    fn from(point: AnchorPoint) -> Self {
        Self {
            anchor: format!("{}/{}", point.instance, point.anchor),
            by: point
                .by
                .iter()
                .any(|shift| shift.abs() > 0.0)
                .then_some(point.by),
        }
    }
}

impl AnchorPoint {
    /// The place of `anchor` of `instance`.
    #[must_use]
    pub fn new(instance: impl Into<String>, anchor: impl Into<String>) -> Self {
        Self {
            instance: instance.into(),
            anchor: anchor.into(),
            by: [0.0; 2],
        }
    }

    /// Shifts it by `by`.
    #[must_use]
    pub fn by(mut self, by: [f64; 2]) -> Self {
        self.by = by;
        self
    }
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
    /// The place of an anchor of another instance as the step starts.
    Anchor(AnchorPoint),
    /// A number read from the scene's values.
    Bind(Binding),
    /// Several values.
    List(Vec<ParamValue>),
}

impl From<f64> for ParamValue {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl ParamValue {
    /// The anchors it names, itself or in its values.
    pub(crate) fn anchors(&self) -> Vec<&AnchorPoint> {
        match self {
            Self::Anchor(point) => vec![point],
            Self::List(values) => values.iter().flat_map(Self::anchors).collect(),
            _ => Vec::new(),
        }
    }

    /// The texts it holds, itself or in its values.
    pub(crate) fn texts(&self) -> Vec<&str> {
        match self {
            Self::Text(text) => vec![text],
            Self::List(values) => values.iter().flat_map(Self::texts).collect(),
            _ => Vec::new(),
        }
    }
}

impl From<AnchorPoint> for ParamValue {
    fn from(value: AnchorPoint) -> Self {
        Self::Anchor(value)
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

/// A value set by whoever owns the procedure.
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

/// Values by key.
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

/// Rendered in place of a missing value.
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
            r#"{"to":[1,2],"n":3,"dir":"left","on":true,"heat":{"value":"oven.t","from":[0,100],"to":[1,5]}}"#,
        )
        .unwrap();
        assert_eq!(params.get("to"), Some(&ParamValue::Pair([1.0, 2.0])));
        assert_eq!(params.get("dir"), Some(&ParamValue::Text("left".into())));
        assert!(matches!(params.get("heat"), Some(ParamValue::Bind(_))));
    }
}
