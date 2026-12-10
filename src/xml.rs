//! A small owned SVG tree: parsed from text, edited by the compositor, written back out.

use std::fmt;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// A child of an [`Element`].
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A nested element.
    Element(Element),
    /// Character data, stored unescaped.
    Text(String),
}

/// An SVG element with ordered attributes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    /// Tag name, with an `xlink:` or `xml:` prefix where the attribute needs one.
    pub name: String,
    /// Attributes in document order, values unescaped.
    pub attrs: Vec<(String, String)>,
    /// Children in document order.
    pub children: Vec<Node>,
}

/// Malformed XML or a document that is not SVG.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum XmlError {
    /// The parser rejected the text.
    #[error("invalid XML: {0}")]
    Syntax(String),
    /// The root element is outside the SVG namespace or is not `<svg>`.
    #[error("root element is `{0}`, expected `svg` in the SVG namespace")]
    NotSvg(String),
    /// The document has more nodes than [`NODES_LIMIT`].
    #[error("document has more than {0} nodes")]
    TooManyNodes(u32),
}

/// Most nodes an SVG document may have.
pub const NODES_LIMIT: u32 = 20_000;

impl Element {
    /// An element with no attributes or children.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attrs: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Builder form of [`Self::set`].
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.set(key, value);
        self
    }

    /// Builder form of [`Self::push`].
    #[must_use]
    pub fn child(mut self, child: impl Into<Node>) -> Self {
        self.children.push(child.into());
        self
    }

    /// Attribute value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// Sets or replaces an attribute, keeping its position.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();
        match self.attrs.iter_mut().find(|(name, _)| *name == key) {
            Some(slot) => slot.1 = value,
            None => self.attrs.push((key, value)),
        }
    }

    /// Removes an attribute, returning its value.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        let index = self.attrs.iter().position(|(name, _)| name == key)?;
        Some(self.attrs.remove(index).1)
    }

    /// Appends a child.
    pub fn push(&mut self, child: impl Into<Node>) {
        self.children.push(child.into());
    }

    /// The `id` attribute.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.get("id")
    }

    /// Child elements, skipping text.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    /// Mutable child elements, skipping text.
    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    /// Visits this element and every descendant, parents first.
    pub fn walk(&self, visit: &mut impl FnMut(&Element)) {
        visit(self);
        for child in self.elements() {
            child.walk(visit);
        }
    }

    /// Mutably visits this element and every descendant, parents first.
    pub fn walk_mut(&mut self, visit: &mut impl FnMut(&mut Element)) {
        visit(self);
        for child in self.elements_mut() {
            child.walk_mut(visit);
        }
    }

    /// Mutably visits every text node below this element.
    pub fn walk_text_mut(&mut self, visit: &mut impl FnMut(&mut String)) {
        for child in &mut self.children {
            match child {
                Node::Element(element) => element.walk_text_mut(visit),
                Node::Text(text) => visit(text),
            }
        }
    }

    /// The first element, this one included, whose `id` is `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Element> {
        if self.id() == Some(id) {
            return Some(self);
        }
        self.elements().find_map(|child| child.find(id))
    }

    /// Mutable form of [`Self::find`].
    pub fn find_mut(&mut self, id: &str) -> Option<&mut Element> {
        if self.id() == Some(id) {
            return Some(self);
        }
        self.elements_mut().find_map(|child| child.find_mut(id))
    }

    /// Number of elements in the subtree, this one included.
    #[must_use]
    pub fn count(&self) -> usize {
        1 + self.elements().map(Element::count).sum::<usize>()
    }

    /// Concatenated text of the subtree.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                Node::Element(element) => out.push_str(&element.text()),
                Node::Text(text) => out.push_str(text),
            }
        }
        out
    }

    /// Prefixes every `id` in the subtree and every `#id` reference to it.
    pub fn prefix_ids(&mut self, prefix: &str) {
        let mut ids = Vec::new();
        self.walk(&mut |element| {
            if let Some(id) = element.id() {
                ids.push(id.to_owned());
            }
        });
        if ids.is_empty() {
            return;
        }
        self.walk_mut(&mut |element| {
            for (key, value) in &mut element.attrs {
                if key == "id" {
                    *value = format!("{prefix}{value}");
                } else if key == "href" || key == "xlink:href" {
                    if let Some(target) = value.strip_prefix('#')
                        && ids.iter().any(|id| id == target)
                    {
                        *value = format!("#{prefix}{target}");
                    }
                } else if value.contains("url(#") {
                    *value = rewrite_urls(value, prefix, &ids);
                }
            }
        });
    }

    /// Parses an SVG document, keeping only SVG-namespace elements and plain or `xlink`/`xml` attributes.
    ///
    /// # Errors
    /// Returns [`XmlError`] on malformed XML, a DTD, more than [`NODES_LIMIT`] nodes or a non-`svg` root.
    pub fn parse(text: &str) -> Result<Self, XmlError> {
        let options = roxmltree::ParsingOptions {
            nodes_limit: NODES_LIMIT,
            ..roxmltree::ParsingOptions::default()
        };
        let document =
            roxmltree::Document::parse_with_options(text, options).map_err(
                |error| match error {
                    roxmltree::Error::NodesLimitReached => XmlError::TooManyNodes(NODES_LIMIT),
                    other => XmlError::Syntax(other.to_string()),
                },
            )?;
        let root = document.root_element();
        if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NS) {
            return Err(XmlError::NotSvg(root.tag_name().name().to_owned()));
        }
        Ok(convert(root))
    }

    /// Writes the subtree as XML.
    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attrs {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            escape(value, true, out);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for child in &self.children {
            match child {
                Node::Element(element) => element.write(out),
                Node::Text(text) => escape(text, false, out),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

impl fmt::Display for Element {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        self.write(&mut out);
        formatter.write_str(&out)
    }
}

impl From<Element> for Node {
    fn from(element: Element) -> Self {
        Self::Element(element)
    }
}

impl From<&str> for Node {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Node {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

/// Splits the first local URL into its preceding text, target and remaining text.
pub(crate) fn local_url(value: &str) -> Option<(&str, &str, &str)> {
    let start = value.find("url(#")?;
    let target = &value[start + 5..];
    let end = target.find(')').unwrap_or(target.len());
    Some((&value[..start], &target[..end], &target[end..]))
}

/// The target of a value that opens with a closed local URL.
pub(crate) fn leading_local_url(value: &str) -> Option<&str> {
    local_url(value)
        .filter(|(before, _, after)| before.is_empty() && after.starts_with(')'))
        .map(|(_, target, _)| target)
}

fn rewrite_urls(value: &str, prefix: &str, ids: &[String]) -> String {
    let mut out = String::with_capacity(value.len() + prefix.len());
    let mut rest = value;
    while let Some((before, target, after)) = local_url(rest) {
        out.push_str(before);
        out.push_str("url(#");
        if ids.iter().any(|id| id == target) {
            out.push_str(prefix);
        }
        out.push_str(target);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn convert(node: roxmltree::Node<'_, '_>) -> Element {
    let mut element = Element::new(node.tag_name().name());
    for attribute in node.attributes() {
        let name = match attribute.namespace() {
            None => attribute.name().to_owned(),
            Some(XLINK_NS) => format!("xlink:{}", attribute.name()),
            Some(XML_NS) => format!("xml:{}", attribute.name()),
            Some(_) => continue,
        };
        element.attrs.push((name, attribute.value().to_owned()));
    }
    for child in node.children() {
        if child.is_element() {
            if child.tag_name().namespace() == Some(SVG_NS) {
                element.children.push(Node::Element(convert(child)));
            }
        } else if let Some(text) = child.text().filter(|_| child.is_text())
            && (!text.trim().is_empty()
                || matches!(element.name.as_str(), "text" | "tspan" | "textPath"))
        {
            element.children.push(Node::Text(text.to_owned()));
        }
    }
    element
}

/// Appends XML-escaped text or an attribute value.
pub(crate) fn escape(text: &str, attribute: bool, out: &mut String) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' if !attribute => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
}

/// A complete SVG document as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Svg(String);

impl Svg {
    /// Serialises a root `<svg>` element with the XML namespaces it needs.
    #[must_use]
    pub fn from_root(mut root: Element) -> Self {
        root.set("xmlns", SVG_NS);
        let mut uses_xlink = false;
        root.walk(&mut |element| {
            uses_xlink |= element
                .attrs
                .iter()
                .any(|(key, _)| key.starts_with("xlink:"));
        });
        if uses_xlink {
            root.set("xmlns:xlink", XLINK_NS);
        }
        let mut out = String::new();
        root.write(&mut out);
        Self(out)
    }

    /// The document text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes into the document text.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for Svg {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_run_separators_survive_parsing() {
        let root = Element::parse(r#"<svg xmlns="http://www.w3.org/2000/svg"><text><tspan>a</tspan> <tspan>b</tspan></text></svg>"#).unwrap();
        assert_eq!(
            root.to_string(),
            "<svg><text><tspan>a</tspan> <tspan>b</tspan></text></svg>"
        );
    }

    #[test]
    fn root_requires_the_svg_namespace() {
        for text in [
            r#"<svg><rect width="5" height="5"/></svg>"#,
            r#"<svg xmlns="urn:other"/>"#,
        ] {
            assert!(Element::parse(text).is_err());
        }
    }

    #[test]
    fn round_trips_and_drops_foreign_namespaces() {
        let text = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:x="urn:x" viewBox="0 0 1 1"><x:meta/><g id="a" x:k="1"><text>a &amp; b</text></g></svg>"#;
        let root = Element::parse(text).unwrap();
        assert_eq!(
            root.to_string(),
            r#"<svg viewBox="0 0 1 1"><g id="a"><text>a &amp; b</text></g></svg>"#
        );
    }

    #[test]
    fn prefixing_rewrites_internal_references_only() {
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg"><linearGradient id="g"/><rect fill="url(#g)" stroke="url(#other)"/><use href="#g"/></svg>"##;
        let mut root = Element::parse(text).unwrap();
        root.prefix_ids("p-");
        let out = root.to_string();
        assert!(out.contains(r#"id="p-g""#));
        assert!(out.contains(r#"fill="url(#p-g)""#));
        assert!(out.contains(r#"stroke="url(#other)""#));
        assert!(out.contains(r##"href="#p-g""##));
    }
}
