//! The element and attribute allow-list applied to every asset at load.

use std::collections::BTreeSet;

use crate::asset::{AssetError, Offence, OffenceKind};
use crate::xml::{Element, Node};

/// Elements an asset may contain below its root.
const ELEMENTS: &[&str] = &[
    "g",
    "defs",
    "use",
    "symbol",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "title",
    "desc",
    "clipPath",
    "mask",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "marker",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feFuncR",
    "feFuncG",
    "feFuncB",
    "feFuncA",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
];

/// Elements removed without complaint because they never render.
const INERT: &[&str] = &["metadata"];

/// Attributes outside `style` that carry geometry, units, text layout or filter inputs.
const ATTRIBUTES: &[&str] = &[
    "id",
    "version",
    "x",
    "y",
    "width",
    "height",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "fx",
    "fy",
    "fr",
    "d",
    "points",
    "pathLength",
    "viewBox",
    "preserveAspectRatio",
    "offset",
    "refX",
    "refY",
    "markerWidth",
    "markerHeight",
    "orient",
    "transform",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "patternUnits",
    "patternContentUnits",
    "patternTransform",
    "clipPathUnits",
    "maskUnits",
    "maskContentUnits",
    "markerUnits",
    "filterUnits",
    "primitiveUnits",
    "dx",
    "dy",
    "rotate",
    "textLength",
    "lengthAdjust",
    "startOffset",
    "xml:space",
    "in",
    "in2",
    "result",
    "stdDeviation",
    "operator",
    "k1",
    "k2",
    "k3",
    "k4",
    "mode",
    "type",
    "values",
    "tableValues",
    "slope",
    "intercept",
    "amplitude",
    "exponent",
    "baseFrequency",
    "numOctaves",
    "seed",
    "stitchTiles",
    "scale",
    "xChannelSelector",
    "yChannelSelector",
    "radius",
    "kernelMatrix",
    "order",
    "divisor",
    "bias",
    "targetX",
    "targetY",
    "edgeMode",
    "preserveAlpha",
    "surfaceScale",
    "specularConstant",
    "specularExponent",
    "diffuseConstant",
    "kernelUnitLength",
    "azimuth",
    "elevation",
    "z",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "limitingConeAngle",
];

/// Presentation and text properties, allowed as attributes and inside `style`.
const PROPERTIES: &[&str] = &[
    "fill",
    "stroke",
    "stop-color",
    "flood-color",
    "lighting-color",
    "color",
    "opacity",
    "fill-opacity",
    "fill-rule",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-opacity",
    "stop-opacity",
    "flood-opacity",
    "clip-path",
    "clip-rule",
    "mask",
    "filter",
    "marker-start",
    "marker-mid",
    "marker-end",
    "display",
    "visibility",
    "overflow",
    "paint-order",
    "vector-effect",
    "shape-rendering",
    "mix-blend-mode",
    "color-interpolation-filters",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-variant",
    "font-stretch",
    "line-height",
    "text-anchor",
    "dominant-baseline",
    "letter-spacing",
    "word-spacing",
];

/// Attributes naming another element, and the elements that may carry them.
const REFERENCES: &[&str] = &["href", "xlink:href"];
const REFERRING: &[&str] = &[
    "use",
    "textPath",
    "linearGradient",
    "radialGradient",
    "pattern",
];

/// Attributes only the root may carry.
const ROOT_ATTRIBUTES: &[&str] = &[
    "data-default-state",
    "data-closure",
    "data-act",
    "data-tags",
];

/// Drops inert elements, then refuses everything outside the allow-list, listing every offence in document order.
pub(crate) fn check(root: &mut Element) -> Result<(), AssetError> {
    drop_inert(root);
    let mut ids = BTreeSet::new();
    referenceable_ids(root, &mut ids);
    let mut offences = Vec::new();
    let mut arc_budget = ARC_PIECES;
    for (name, value) in &root.attrs {
        if !ROOT_ATTRIBUTES.contains(&name.as_str()) {
            check_attribute(
                root,
                name,
                value,
                &ids,
                &root.name,
                &mut offences,
                &mut arc_budget,
            );
        }
    }
    check_children(root, &root.name, &ids, &mut offences, &mut arc_budget);
    if offences.is_empty() && !crate::asset::geometry_within_budget(root) {
        offences.push(Offence {
            path: root.name.clone(),
            kind: OffenceKind::GeometryBudget,
        });
    }
    if offences.is_empty() {
        Ok(())
    } else {
        Err(AssetError::Unsafe(offences))
    }
}

/// Collects ids outside marker subtrees removed by asset loading.
fn referenceable_ids(element: &Element, ids: &mut BTreeSet<String>) {
    if let Some(id) = element.id() {
        if ["anchor", "spine"]
            .iter()
            .any(|kind| crate::asset::marker_name(id, kind).is_some())
        {
            return;
        }
        ids.insert(id.to_owned());
    }
    for child in element.elements() {
        referenceable_ids(child, ids);
    }
}

/// Removes inert elements and editor declarations throughout the asset.
fn drop_inert(element: &mut Element) {
    for (name, value) in &mut element.attrs {
        if name == "style"
            && value
                .split(';')
                .any(|declaration| declaration.trim_start().starts_with("-inkscape-"))
        {
            let mut retained = String::with_capacity(value.len());
            for declaration in value
                .split(';')
                .filter(|declaration| !declaration.trim_start().starts_with("-inkscape-"))
            {
                if !retained.is_empty() {
                    retained.push(';');
                }
                retained.push_str(declaration);
            }
            *value = retained;
        }
    }
    element.children.retain(|child| match child {
        Node::Element(child) => !INERT.contains(&child.name.as_str()),
        Node::Text(_) => true,
    });
    for child in &mut element.children {
        if let Node::Element(child) = child {
            drop_inert(child);
        }
    }
}

/// Checks the children of the element at `path`.
fn check_children(
    element: &Element,
    path: &str,
    ids: &BTreeSet<String>,
    offences: &mut Vec<Offence>,
    arc_budget: &mut f64,
) {
    let children: Vec<&Element> = element
        .children
        .iter()
        .filter_map(|child| match child {
            Node::Element(child) => Some(child),
            Node::Text(_) => None,
        })
        .collect();
    for (index, child) in children.iter().enumerate() {
        let namesakes = children
            .iter()
            .filter(|sibling| sibling.name == child.name)
            .count();
        let child_path = if namesakes > 1 {
            let position = children[..=index]
                .iter()
                .filter(|sibling| sibling.name == child.name)
                .count();
            format!("{path}/{}[{position}]", child.name)
        } else {
            format!("{path}/{}", child.name)
        };
        if !ELEMENTS.contains(&child.name.as_str()) {
            offences.push(Offence {
                path: child_path,
                kind: OffenceKind::Element(child.name.clone()),
            });
            continue;
        }
        for (name, value) in &child.attrs {
            check_attribute(child, name, value, ids, &child_path, offences, arc_budget);
        }
        check_children(child, &child_path, ids, offences, arc_budget);
    }
}

/// Checks one attribute of `element`.
fn check_attribute(
    element: &Element,
    name: &str,
    value: &str,
    ids: &BTreeSet<String>,
    path: &str,
    offences: &mut Vec<Offence>,
    arc_budget: &mut f64,
) {
    let kind = if name == "style" {
        for declaration in value
            .split(';')
            .filter(|declaration| !declaration.trim().is_empty())
        {
            let (property, declared) = declaration
                .split_once(':')
                .map_or((declaration.trim(), ""), |(property, declared)| {
                    (property.trim(), declared.trim())
                });
            if !PROPERTIES.contains(&property) || !style_value_stays_inside(declared, ids) {
                offences.push(Offence {
                    path: path.to_owned(),
                    kind: OffenceKind::Style {
                        property: property.to_owned(),
                        value: declared.to_owned(),
                    },
                });
            }
        }
        return;
    } else if REFERENCES.contains(&name) {
        if !REFERRING.contains(&element.name.as_str()) {
            OffenceKind::Attribute(name.to_owned())
        } else if value
            .strip_prefix('#')
            .is_some_and(|target| ids.contains(target))
        {
            return;
        } else {
            reference(name, value)
        }
    } else if ATTRIBUTES.contains(&name) || PROPERTIES.contains(&name) {
        if name == "d" && element.name == "path" && arc_too_large(value, arc_budget) {
            OffenceKind::OversizedArc
        } else if value_stays_inside(value, ids) {
            return;
        } else {
            reference(name, value)
        }
    } else {
        OffenceKind::Attribute(name.to_owned())
    };
    offences.push(Offence {
        path: path.to_owned(),
        kind,
    });
}

/// A reference offence for `name="value"`.
fn reference(name: &str, value: &str) -> OffenceKind {
    OffenceKind::Reference {
        attribute: name.to_owned(),
        value: value.to_owned(),
    }
}

const ARC_PIECES: f64 = 65_536.0;

/// Must match the tolerance `svgtypes::SimplifyingPathParser` flattens arcs with.
const ARC_TOLERANCE: f64 = 0.1;

/// Whether any arc exceeds the parser's cubic expansion budget.
fn arc_too_large(data: &str, remaining: &mut f64) -> bool {
    use svgtypes::PathSegment as Segment;
    let mut current = kurbo::Point::ZERO;
    let mut start = current;
    let end = |current: kurbo::Point, abs: bool, x: f64, y: f64| {
        if abs {
            kurbo::Point::new(x, y)
        } else {
            kurbo::Point::new(x + current.x, y + current.y)
        }
    };
    for segment in svgtypes::PathParser::from(data).flatten() {
        current = match segment {
            Segment::MoveTo { abs, x, y } => {
                start = end(current, abs, x, y);
                start
            }
            Segment::LineTo { abs, x, y }
            | Segment::CurveTo { abs, x, y, .. }
            | Segment::SmoothCurveTo { abs, x, y, .. }
            | Segment::Quadratic { abs, x, y, .. }
            | Segment::SmoothQuadratic { abs, x, y } => end(current, abs, x, y),
            Segment::HorizontalLineTo { abs, x } => {
                kurbo::Point::new(if abs { x } else { x + current.x }, current.y)
            }
            Segment::VerticalLineTo { abs, y } => {
                kurbo::Point::new(current.x, if abs { y } else { y + current.y })
            }
            Segment::ClosePath { .. } => start,
            Segment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                let to = end(current, abs, x, y);
                let Some(arc) = kurbo::Arc::from_svg_arc(&kurbo::SvgArc {
                    from: current,
                    to,
                    radii: kurbo::Vec2::new(rx, ry),
                    x_rotation: x_axis_rotation.to_radians(),
                    large_arc,
                    sweep,
                }) else {
                    current = to;
                    continue;
                };
                let per_turn = (1.1163 * arc.radii.x.max(arc.radii.y) / ARC_TOLERANCE)
                    .powf(1.0 / 6.0)
                    .max(3.999_999);
                let pieces = (per_turn * arc.sweep_angle.abs() / std::f64::consts::TAU).ceil();
                if !pieces.is_finite() || pieces > *remaining {
                    return true;
                }
                *remaining -= pieces;
                arc.to_cubic_beziers(ARC_TOLERANCE, |_, _, point| current = point);
                current
            }
        };
    }
    false
}

/// Whether functions in `value` are allowed, no `expression(` appears even quoted, and every
/// `url(`, quoted or not and in any letter case, is a lowercase `url(#id)` naming an element of
/// the asset.
fn value_stays_inside(value: &str, ids: &BTreeSet<String>) -> bool {
    if value.contains('\\') || value.contains("/*") {
        return false;
    }
    let lowered = value.to_ascii_lowercase();
    if lowered.contains("expression(") {
        return false;
    }
    let local = |start: usize| {
        value[start..]
            .strip_prefix("url(#")
            .and_then(|rest| rest.split_once(')'))
            .is_some_and(|(target, _)| ids.contains(target))
    };
    if !lowered.match_indices("url(").all(|(start, _)| local(start)) {
        return false;
    }
    let mut characters = value.char_indices().peekable();
    while let Some((start, character)) = characters.next() {
        if matches!(character, '\'' | '"') {
            for (_, quoted) in characters.by_ref() {
                if matches!(quoted, '\n' | '\r' | '\u{c}') {
                    return false;
                }
                if quoted == character {
                    break;
                }
            }
        } else if character.is_alphanumeric() || matches!(character, '-' | '_') {
            let mut end = start + character.len_utf8();
            while let Some(&(position, next)) = characters.peek() {
                if !next.is_alphanumeric() && !matches!(next, '-' | '_') {
                    break;
                }
                end = position + next.len_utf8();
                characters.next();
            }
            if characters.peek().is_some_and(|&(_, next)| next == '(') {
                let function = &value[start..end];
                if ![
                    "url",
                    "rgb",
                    "rgba",
                    "hsl",
                    "hsla",
                    "matrix",
                    "translate",
                    "scale",
                    "rotate",
                    "skewx",
                    "skewy",
                ]
                .iter()
                .any(|allowed| function.eq_ignore_ascii_case(allowed))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// [`value_stays_inside`], also refusing at-rules.
fn style_value_stays_inside(value: &str, ids: &BTreeSet<String>) -> bool {
    !value.contains('@') && value_stays_inside(value, ids)
}
