//! Readers for emitted animation classes and keyframes.

use std::collections::BTreeMap;
use svgoat::xml::Element;

/// Percentages and declarations of one animation.
pub type Keyframes = Vec<(f64, BTreeMap<String, String>)>;

/// Returns the last class selecting an element's animation.
///
/// # Panics
/// Panics if the class attribute is empty.
#[must_use]
pub fn animation_class(classes: &str) -> &str {
    classes.split_whitespace().last().unwrap()
}

/// Returns a named animation's body including its final declaration brace.
///
/// # Panics
/// Panics if the named animation or its closing braces are absent.
#[must_use]
pub fn keyframe_body<'text>(css: &'text str, name: &str) -> &'text str {
    let start = format!("@keyframes {name}{{");
    let body = &css[css.find(&start).unwrap() + start.len()..];
    &body[..=body.find("}}").unwrap()]
}

/// Returns the animation names selected by a class.
fn animation_names<'text>(css: &'text str, class: &str) -> &'text str {
    let start = format!(".{class}{{animation-name:");
    let names = &css[css.find(&start).unwrap() + start.len()..];
    &names[..names.find('}').unwrap()]
}

/// Returns the transform set by an element's animation class.
///
/// # Panics
/// Panics if the emitted document, element, class, or transform rule is missing or malformed.
#[must_use]
pub fn transform_rule(svg: &str, identifier: &str) -> String {
    let drawing = Element::parse(svg).unwrap();
    let class = animation_class(drawing.find(identifier).unwrap().get("class").unwrap());
    let start = format!(".{class}{{transform:");
    let rule = &svg[svg.find(&start).unwrap() + start.len()..];
    rule[..rule.find('}').unwrap()].to_owned()
}

/// Concatenates the keyframe bodies driving an element in animation-name order.
///
/// # Panics
/// Panics if the emitted document, element, stylesheet, or animation rules are missing or malformed.
#[must_use]
pub fn keyframes_of(svg: &str, identifier: &str) -> String {
    let document = roxmltree::Document::parse(svg).unwrap();
    let element = document
        .descendants()
        .find(|node| node.attribute("id") == Some(identifier))
        .unwrap_or_else(|| panic!("no `{identifier}` in {svg}"));
    let class = animation_class(element.attribute("class").unwrap());
    let css = document
        .descendants()
        .find(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "style")))
        .and_then(|node| node.text())
        .unwrap();
    animation_names(css, class)
        .split(',')
        .map(|name| keyframe_body(css, name))
        .collect()
}

/// Reads each animation's percentages and declarations, indexed by animated property.
///
/// # Panics
/// Panics if the emitted document, element, stylesheet, or keyframe declarations are missing or malformed.
#[must_use]
pub fn keyframes(svg: &str, identifier: &str) -> BTreeMap<String, Keyframes> {
    let drawing = Element::parse(svg).unwrap();
    let class = animation_class(drawing.find(identifier).unwrap().get("class").unwrap());
    let css = &svg[svg.find("<style>").unwrap() + 7..svg.find("</style>").unwrap()];
    let mut animations = BTreeMap::new();
    for name in animation_names(css, class).split(',') {
        let mut frames = Keyframes::new();
        let mut rest = keyframe_body(css, name);
        while let Some(open) = rest.find('{') {
            let percent: f64 = rest[..open].trim_end_matches('%').parse().unwrap();
            let close = rest.find('}').unwrap();
            let declarations = rest[open + 1..close]
                .split(';')
                .map(|declaration| {
                    let (property, value) = declaration.split_once(':').unwrap();
                    (property.to_owned(), value.to_owned())
                })
                .collect();
            frames.push((percent, declarations));
            rest = &rest[close + 1..];
        }
        let property = frames[0]
            .1
            .keys()
            .find(|key| *key != "animation-timing-function");
        animations.insert(property.unwrap().clone(), frames);
    }
    animations
}

/// Returns opacity keyframes without the final declaration brace.
///
/// # Panics
/// Panics if the element, class, or opacity keyframes are missing or malformed.
#[must_use]
pub fn opacity_keyframes<'text>(
    svg: &'text str,
    drawing: &Element,
    identifier: &str,
) -> &'text str {
    let class = drawing
        .find(identifier)
        .unwrap()
        .get("class")
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .replacen("svgoat-a", "svgoat-k", 1);
    let body = keyframe_body(svg, &format!("{class}o"));
    &body[..body.len() - 1]
}
