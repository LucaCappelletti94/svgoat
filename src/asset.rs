//! Drawables with named parts, states, anchors and colour slots.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::geom::{Affine, Point, Rect};
use crate::xml::{Element, XmlError};

/// A named group of an asset that animations can move on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    /// Name without the `part-` prefix.
    pub name: String,
    /// Bounds in asset units.
    pub bounds: Rect,
    /// Centre for rotation and scale, from an `anchor-pivot-NAME` marker or the bounds centre.
    pub pivot: Point,
    /// Angle in degrees of the axis scale stretches along, from the pivot to an
    /// `anchor-axis-NAME` marker, or 0.
    pub axis: f64,
    /// Anchors drawn inside this part and no part nested in it, so they move with it.
    pub anchors: Vec<String>,
    /// Innermost part this part is drawn inside, absent at the asset's top level.
    pub within: Option<String>,
}

/// What an asset offers to scenes and animations.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AssetInfo {
    /// Asset coordinate frame and bounding box.
    pub view_box: Rect,
    /// Point placed at an instance's position: `anchor-origin` or the bottom centre.
    pub origin: Point,
    /// Centre for whole-asset rotation and scale: `anchor-pivot` or the box centre.
    pub pivot: Point,
    /// Animatable parts.
    pub parts: Vec<Part>,
    /// Mutually exclusive `state-*` groups.
    pub states: Vec<String>,
    /// State shown when a scene names none.
    pub default_state: Option<String>,
    /// Named points in asset units.
    pub anchors: BTreeMap<String, Point>,
    /// `slot:NAME` colour slots a scene binds to theme roles.
    pub slots: Vec<String>,
}

impl AssetInfo {
    /// A part by name.
    #[must_use]
    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.name == name)
    }

    /// Whether the asset has the named state.
    #[must_use]
    pub fn has_state(&self, name: &str) -> bool {
        self.states.iter().any(|state| state == name)
    }
}

/// A drawable the compositor can place, recolour and animate.
///
/// [`Asset::render`] returns a `<g>` in asset units holding every state group; groups follow the
/// `part-NAME` and `state-NAME` id convention so the compositor can wrap and toggle them.
pub trait Asset: Send + Sync {
    /// Geometry, parts, states, anchors and slots.
    fn info(&self) -> &AssetInfo;

    /// The drawing with every state group present.
    fn render(&self) -> Element;

    /// The drawing with only `state` shown.
    fn render_state(&self, state: &str) -> Element {
        let mut root = self.render();
        root.walk_mut(&mut |element| {
            if let Some(name) = element.id().and_then(|id| id.strip_prefix("state-"))
                && name != state
            {
                element.set("display", "none");
            }
        });
        root
    }
}

/// An SVG file that cannot be used as an asset.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    /// The XML is malformed or not SVG.
    #[error(transparent)]
    Xml(#[from] XmlError),
    /// The root lacks a valid `viewBox`.
    #[error("asset root needs a viewBox")]
    MissingViewBox,
    /// Two groups declare the same part, state or anchor.
    #[error("duplicate {kind} `{name}`")]
    Duplicate {
        /// `part`, `state` or `anchor`.
        kind: &'static str,
        /// The repeated name.
        name: String,
    },
    /// An anchor marker without coordinates.
    #[error("anchor `{0}` needs context/cy or x/y")]
    BadAnchor(String),
    /// A part axis marker on the part's pivot, so it gives no direction.
    #[error("anchor `axis-{0}` sits on the pivot of part `{0}`")]
    AxisOnPivot(String),
    /// The default state names no state group.
    #[error("default state `{0}` has no state group")]
    UnknownDefaultState(String),
    /// Active content, or references leaving the asset.
    #[error("asset content is not allowed:{}", Offence::list(.0))]
    Unsafe(Vec<Offence>),
}

/// Content an asset may not carry, at a path such as `svg/g[2]/use`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offence {
    /// Element names from the root, with a 1-based position among same-named siblings when there are several.
    pub path: String,
    /// What is not allowed there.
    pub kind: OffenceKind,
}

impl Offence {
    /// One indented line per offence.
    fn list(offences: &[Self]) -> String {
        use std::fmt::Write as _;
        offences.iter().fold(String::new(), |mut text, offence| {
            let _ = write!(text, "\n  {}: {}", offence.path, offence.kind);
            text
        })
    }
}

/// Why content is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OffenceKind {
    /// An element outside the allow-list.
    #[error("element `{0}` is not allowed")]
    Element(String),
    /// An attribute outside the allow-list for its element.
    #[error("attribute `{0}` is not allowed")]
    Attribute(String),
    /// A reference that is not `#id` or `url(#id)` naming an element of the asset.
    #[error("`{attribute}` must be `#id` of an element in the asset, found `{value}`")]
    Reference {
        /// The attribute holding it.
        attribute: String,
        /// The value as written.
        value: String,
    },
    /// A style declaration outside the presentation properties, or with a value that could leave the asset.
    #[error("style declaration `{property}:{value}` is not allowed")]
    Style {
        /// The property as written.
        property: String,
        /// The value as written.
        value: String,
    },
}

/// An asset parsed from SVG text.
///
/// Conventions: `id="part-NAME"` groups are parts, `id="state-NAME"` groups are states,
/// elements with `id="anchor-NAME"` mark points and are removed, `data-default-state` on the root
/// picks the default state, and colours use `role:NAME`, `role:NAME/PCT` or `slot:NAME` tokens.
/// Loading refuses content outside an element and attribute allow-list (scripts, event handlers,
/// `<style>`, `<foreignObject>`, links, raster images, SMIL animation) and references that do not
/// name an element of the same asset, so a drawing from an untrusted author is safe to inline.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgAsset {
    info: AssetInfo,
    root: Element,
}

const PAINT_ATTRIBUTES: [&str; 6] = [
    "fill",
    "stroke",
    "stop-color",
    "flood-color",
    "lighting-color",
    "color",
];

/// Attribute names holding colours, either directly or inside `style`.
#[must_use]
pub fn paint_attributes() -> &'static [&'static str] {
    &PAINT_ATTRIBUTES
}

impl SvgAsset {
    /// Parses an asset.
    ///
    /// # Errors
    /// [`AssetError`] for malformed SVG, content outside the allow-list, a missing `viewBox`, duplicate names, or unusable anchors.
    pub fn parse(text: &str) -> Result<Self, AssetError> {
        let mut root = Element::parse(text)?;
        crate::sanitise::check(&mut root)?;
        let view_box = root
            .get("viewBox")
            .and_then(|text| {
                let numbers: Vec<f64> = text
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|piece| !piece.is_empty())
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .ok()?;
                match numbers.as_slice() {
                    [x, y, width, height] if *width > 0.0 && *height > 0.0 => {
                        Some(Rect::new(*x, *y, *width, *height))
                    }
                    _ => None,
                }
            })
            .ok_or(AssetError::MissingViewBox)?;
        let default_state = root.remove("data-default-state");
        for key in [
            "viewBox",
            "width",
            "height",
            "xmlns",
            "version",
            "preserveAspectRatio",
        ] {
            root.remove(key);
        }
        "g".clone_into(&mut root.name);

        let FoundAnchors {
            points: anchors,
            carried,
        } = anchors_of(&mut root)?;

        let mut parts = Vec::new();
        let mut states = Vec::new();
        let mut seen = BTreeSet::new();
        collect_groups(
            &root,
            Affine::default(),
            None,
            &anchors,
            &mut parts,
            &mut states,
            &mut seen,
        )?;
        for (anchor, part) in carried {
            if let Some(part) = parts.iter_mut().find(|candidate| candidate.name == part) {
                part.anchors.push(anchor);
            }
        }

        let mut slots = BTreeSet::new();
        root.walk(&mut |element| {
            for (key, value) in &element.attrs {
                if PAINT_ATTRIBUTES.contains(&key.as_str()) {
                    if let Some(slot) = value.trim().strip_prefix("slot:") {
                        slots.insert(slot.to_owned());
                    }
                } else if key == "style" {
                    for declaration in value.split(';') {
                        if let Some((_, value)) = declaration.split_once(':')
                            && let Some(slot) = value.trim().strip_prefix("slot:")
                        {
                            slots.insert(slot.to_owned());
                        }
                    }
                }
            }
        });

        if let Some(state) = &default_state
            && !states.contains(state)
        {
            return Err(AssetError::UnknownDefaultState(state.clone()));
        }
        let default_state = default_state.or_else(|| states.first().cloned());
        let origin = anchors
            .get("origin")
            .copied()
            .unwrap_or_else(|| Point::new(view_box.center().x, view_box.bottom()));
        let pivot = anchors
            .get("pivot")
            .copied()
            .unwrap_or_else(|| view_box.center());
        Ok(Self {
            info: AssetInfo {
                view_box,
                origin,
                pivot,
                parts,
                states,
                default_state,
                anchors,
                slots: slots.into_iter().collect(),
            },
            root,
        })
    }
}

impl Asset for SvgAsset {
    fn info(&self) -> &AssetInfo {
        &self.info
    }

    fn render(&self) -> Element {
        self.root.clone()
    }
}

fn local_transform(element: &Element) -> Affine {
    let mut transform = element
        .get("transform")
        .and_then(Affine::parse)
        .unwrap_or_default();
    if element.name == "use" {
        let number = |key| {
            element
                .get(key)
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        transform = transform.then(&Affine::translate(number("x"), number("y")));
    }
    transform
}

/// Anchor points of an asset, and the part carrying each anchor drawn inside one.
struct FoundAnchors {
    points: BTreeMap<String, Point>,
    carried: BTreeMap<String, String>,
}

/// Anchors of `root`, markers removed.
fn anchors_of(root: &mut Element) -> Result<FoundAnchors, AssetError> {
    let mut points = BTreeMap::new();
    let mut carried = BTreeMap::new();
    extract_anchors(root, Affine::default(), None, &mut points, &mut carried)?;
    Ok(FoundAnchors { points, carried })
}

/// Removes `anchor-NAME` markers, recording their points and the innermost part each sits in.
fn extract_anchors(
    element: &mut Element,
    transform: Affine,
    part: Option<&str>,
    anchors: &mut BTreeMap<String, Point>,
    carried: &mut BTreeMap<String, String>,
) -> Result<(), AssetError> {
    let transform = transform.then(&local_transform(element));
    let part = element
        .id()
        .and_then(|id| id.strip_prefix("part-"))
        .map(str::to_owned)
        .or_else(|| part.map(str::to_owned));
    let mut index = 0;
    while index < element.children.len() {
        let crate::xml::Node::Element(child) = &mut element.children[index] else {
            index += 1;
            continue;
        };
        if let Some(name) = child
            .id()
            .and_then(|id| id.strip_prefix("anchor-"))
            .map(str::to_owned)
        {
            let number = |key| child.get(key).and_then(|value| value.parse::<f64>().ok());
            let point = number("cx")
                .zip(number("cy"))
                .or_else(|| number("x").zip(number("y")))
                .ok_or_else(|| AssetError::BadAnchor(name.clone()))?;
            let mapped = transform
                .then(&local_transform(child))
                .apply(Point::new(point.0, point.1));
            if anchors.insert(name.clone(), mapped).is_some() {
                return Err(AssetError::Duplicate {
                    kind: "anchor",
                    name,
                });
            }
            if let Some(part) = &part {
                carried.insert(name, part.clone());
            }
            element.children.remove(index);
            continue;
        }
        extract_anchors(child, transform, part.as_deref(), anchors, carried)?;
        index += 1;
    }
    Ok(())
}

fn collect_groups(
    element: &Element,
    transform: Affine,
    within: Option<&str>,
    anchors: &BTreeMap<String, Point>,
    parts: &mut Vec<Part>,
    states: &mut Vec<String>,
    seen: &mut BTreeSet<(&'static str, String)>,
) -> Result<(), AssetError> {
    for child in element.elements() {
        let mut child_within = within;
        let child_transform = transform.then(&local_transform(child));
        if let Some(id) = child.id() {
            if let Some(name) = id.strip_prefix("part-") {
                if !seen.insert(("part", name.to_owned())) {
                    return Err(AssetError::Duplicate {
                        kind: "part",
                        name: name.to_owned(),
                    });
                }
                let bounds = bounds(child, transform).unwrap_or_default();
                let pivot = anchors
                    .get(&format!("pivot-{name}"))
                    .copied()
                    .unwrap_or_else(|| bounds.center());
                let axis = match anchors.get(&format!("axis-{name}")) {
                    Some(&end) if end == pivot => {
                        return Err(AssetError::AxisOnPivot(name.to_owned()));
                    }
                    Some(end) => (end.y - pivot.y).atan2(end.x - pivot.x).to_degrees(),
                    None => 0.0,
                };
                parts.push(Part {
                    name: name.to_owned(),
                    bounds,
                    pivot,
                    axis,
                    anchors: Vec::new(),
                    within: within.map(str::to_owned),
                });
                child_within = Some(name);
            } else if let Some(name) = id.strip_prefix("state-") {
                if !seen.insert(("state", name.to_owned())) {
                    return Err(AssetError::Duplicate {
                        kind: "state",
                        name: name.to_owned(),
                    });
                }
                states.push(name.to_owned());
            }
        }
        collect_groups(
            child,
            child_transform,
            child_within,
            anchors,
            parts,
            states,
            seen,
        )?;
    }
    Ok(())
}

/// Approximate bounds of an element subtree in the coordinates `transform` maps to.
///
/// Curves contribute their control points, so the box may be slightly loose.
#[must_use]
pub fn bounds(element: &Element, transform: Affine) -> Option<Rect> {
    let transform = transform.then(&local_transform(element));
    let number = |key: &str| {
        element
            .get(key)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let own: Vec<Point> = match element.name.as_str() {
        "rect" | "image" | "use" if element.get("width").is_some() => {
            let (x, y) = if element.name == "use" {
                (0.0, 0.0)
            } else {
                (number("x"), number("y"))
            };
            Rect::new(x, y, number("width"), number("height"))
                .corners()
                .to_vec()
        }
        "circle" => {
            let radius = number("r");
            Rect::new(
                number("cx") - radius,
                number("cy") - radius,
                2.0 * radius,
                2.0 * radius,
            )
            .corners()
            .to_vec()
        }
        "ellipse" => {
            let (radius_x, radius_y) = (number("rx"), number("ry"));
            Rect::new(
                number("cx") - radius_x,
                number("cy") - radius_y,
                2.0 * radius_x,
                2.0 * radius_y,
            )
            .corners()
            .to_vec()
        }
        "line" => vec![
            Point::new(number("x1"), number("y1")),
            Point::new(number("x2"), number("y2")),
        ],
        "polyline" | "polygon" => element
            .get("points")
            .map(|points| {
                svgtypes::PointsParser::from(points)
                    .map(|(x, y)| Point::new(x, y))
                    .collect()
            })
            .unwrap_or_default(),
        "path" => element.get("d").map(path_points).unwrap_or_default(),
        "text" => {
            let size = element
                .get("font-size")
                .and_then(|value| value.trim_end_matches("px").parse::<f64>().ok())
                .unwrap_or(16.0);
            let characters = element.text().chars().count();
            let width = size * 0.6 * f64::from(u32::try_from(characters).unwrap_or(u32::MAX));
            let anchor_shift = match element.get("text-anchor") {
                Some("middle") => width / 2.0,
                Some("end") => width,
                _ => 0.0,
            };
            Rect::new(
                number("x") - anchor_shift,
                number("y") - size,
                width,
                size * 1.2,
            )
            .corners()
            .to_vec()
        }
        _ => Vec::new(),
    };
    let own = Rect::from_points(own.into_iter().map(|point| transform.apply(point)));
    if matches!(
        element.name.as_str(),
        "defs" | "clipPath" | "mask" | "pattern" | "linearGradient" | "radialGradient" | "symbol"
    ) {
        return None;
    }
    element
        .elements()
        .filter_map(|child| bounds(child, transform))
        .chain(own)
        .reduce(|first, second| first.union(&second))
}

fn path_points(data: &str) -> Vec<Point> {
    use svgtypes::SimplePathSegment as Segment;
    let mut points = Vec::new();
    for segment in svgtypes::SimplifyingPathParser::from(data).flatten() {
        match segment {
            Segment::MoveTo { x, y } | Segment::LineTo { x, y } => points.push(Point::new(x, y)),
            Segment::Quadratic { x1, y1, x, y } => {
                points.extend([Point::new(x1, y1), Point::new(x, y)]);
            }
            Segment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                points.extend([Point::new(x1, y1), Point::new(x2, y2), Point::new(x, y)]);
            }
            Segment::ClosePath => {}
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-default-state="full">
        <g id="part-body"><rect x="5" y="10" width="30" height="50" fill="role:paper" stroke="role:ink"/></g>
        <g id="part-liquid" transform="translate(0 30)"><rect x="6" y="0" width="28" height="29" fill="slot:content"/></g>
        <g id="state-empty"/><g id="state-full"/>
        <circle id="anchor-mouth" cx="20" cy="10" r="1"/>
        <g transform="translate(10 0)"><circle id="anchor-pivot-liquid" cx="10" cy="45" r="1"/></g>
    </svg>"#;

    #[test]
    fn conventions_are_extracted() {
        let asset = SvgAsset::parse(JAR).unwrap();
        let info = asset.info();
        assert_eq!(info.view_box, Rect::new(0.0, 0.0, 40.0, 60.0));
        assert_eq!(info.origin, Point::new(20.0, 60.0));
        assert_eq!(info.states, ["empty", "full"]);
        assert_eq!(info.default_state.as_deref(), Some("full"));
        assert_eq!(info.slots, ["content"]);
        assert_eq!(info.anchors["mouth"], Point::new(20.0, 10.0));
        let liquid = info.part("liquid").unwrap();
        assert_eq!(liquid.bounds, Rect::new(6.0, 30.0, 28.0, 29.0));
        assert_eq!(liquid.pivot, Point::new(20.0, 45.0));
        assert!(asset.render().find("anchor-mouth").is_none());
    }

    #[test]
    fn render_state_hides_other_states() {
        let asset = SvgAsset::parse(JAR).unwrap();
        let root = asset.render_state("empty");
        assert_eq!(
            root.find("state-full").unwrap().get("display"),
            Some("none")
        );
        assert_eq!(root.find("state-empty").unwrap().get("display"), None);
    }

    #[test]
    fn duplicate_parts_are_rejected() {
        let text = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><g id="part-a"/><g><g id="part-a"/></g></svg>"#;
        assert_eq!(
            SvgAsset::parse(text),
            Err(AssetError::Duplicate {
                kind: "part",
                name: "a".into()
            })
        );
    }
}
