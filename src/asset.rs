//! Drawables with named parts, states, anchors and colour slots.

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Serialize;

use crate::geom::{Affine, Ellipse, Point, Rect, convex_hull};
use crate::light::{self, Lamp, Mark, Painted, Taken, is_lamp, mark_kind};
use crate::path::{self, Segment};
use crate::time::fmt_num;
use crate::xml::{Element, Node, XmlError};

mod sized;

pub(crate) use sized::sized;

/// How a closure moves onto its seat and off it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClosureKind {
    /// Turns on a thread.
    Cap,
    /// Travels straight.
    Plug,
}

impl ClosureKind {
    /// The kind as `data-closure` spells it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cap => "cap",
            Self::Plug => "plug",
        }
    }
}

/// What `data-closure` marks say of a drawing or part that shuts the mouth it sits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Closure {
    /// How it moves onto its seat.
    pub kind: ClosureKind,
    /// States it shuts the mouth in, empty when it does in every state.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
}

impl Closure {
    /// Whether it shuts the mouth it sits on while it shows `state`.
    #[must_use]
    pub fn shuts_in(&self, state: &str) -> bool {
        self.states.is_empty() || self.states.iter().any(|shut| shut == state)
    }
}

/// A named group of an asset that animations can move on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    /// Name without the `part-` prefix.
    pub name: String,
    /// Bounds in asset units.
    pub bounds: Rect,
    /// Centre for rotation and scale, from an `anchor-pivot-NAME` marker, else the start of its
    /// spine, else the bounds centre.
    pub pivot: Point,
    /// Angle in degrees of the axis scale stretches along, from the pivot to an
    /// `anchor-axis-NAME` marker, or 0.
    pub axis: f64,
    /// Anchors drawn inside this part and no part nested in it, so they move with it.
    pub anchors: Vec<String>,
    /// Innermost part this part is drawn inside, absent at the asset's top level.
    pub within: Option<String>,
    /// Centre line of a part that bends, from its pivot to its tip in asset units, from a
    /// `spine-NAME` path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spine: Option<Vec<Point>>,
    /// What it shuts when a scene shows it alone, from `data-closure` on it or on states in it and
    /// in no part nested in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closure: Option<Closure>,
    /// Map from the units of the group holding the part to asset units, invertible.
    #[serde(skip)]
    pub(crate) frame: Affine,
}

/// A convex painted outline in asset units, widened by its stroke radius.
#[derive(Debug, Clone, PartialEq)]
pub struct PaintedHull {
    /// Innermost part carrying the outline, absent at the top level.
    pub part: Option<String>,
    /// State group it is drawn in, absent when it shows in every state.
    pub state: Option<String>,
    /// Convex hull vertices in asset units.
    pub points: Vec<Point>,
    /// Ellipse in asset units the stroke paints about each vertex, a point when unstroked.
    pub stroke: Ellipse,
    /// Vertex from which stroke-only extents are compensated.
    pub stroke_origin: Option<Point>,
    /// Regions a `clip-path` or `mask` confines the paint to, each the convex union of its hulls.
    pub clips: Vec<Arc<[PaintedHull]>>,
}

impl PaintedHull {
    /// Whether it shows while its drawing shows `state`.
    #[must_use]
    pub fn shows_in(&self, state: &str) -> bool {
        self.state.as_deref().is_none_or(|own| own == state)
    }

    /// Box in asset units around the outline and its stroke, what confines the paint ignored.
    fn extent(&self) -> Option<Rect> {
        let (across, down) = self.stroke.half_extents();
        Rect::from_points(self.points.iter().flat_map(|point| {
            [
                Point::new(point.x - across, point.y - down),
                Point::new(point.x + across, point.y + down),
            ]
        }))
    }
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
    /// Painted outlines grouped by innermost part, state and stroke ellipse in asset units.
    #[serde(skip)]
    pub painted_hulls: Vec<PaintedHull>,
    /// Mutually exclusive `state-*` groups.
    pub states: Vec<String>,
    /// Names of the `read-NAME` groups and shapes, what the viewer must be able to read, such as
    /// a code, in document order.
    pub reads: Vec<String>,
    /// State shown when a scene names none.
    pub default_state: Option<String>,
    /// Named points in asset units.
    pub anchors: BTreeMap<String, Point>,
    /// `slot:NAME` colour slots a scene binds to theme roles.
    pub slots: Vec<String>,
    /// What the drawing shuts, from `data-closure` on the root or on states outside its parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closure: Option<Closure>,
    /// Registry name of the animation `data-act` on the root says the drawing plays, for a
    /// composite's `act:ROLE` inner steps.
    pub act: Option<String>,
    /// Words `data-tags` on the root files the drawing under, in their order.
    pub tags: Vec<String>,
    /// Theme role of each paint `data-paints` on the root names, for what comes out of what is
    /// drawn, such as its powder.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub paints: BTreeMap<String, String>,
    /// Registry name of the material `data-material` on the root says it is made of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// The `id="inside"` shape marking where contents may show, the transforms around it folded
    /// into its own and its id dropped.
    #[serde(skip)]
    pub inside: Option<Element>,
    /// Centre line in asset units along which the drawing outside its parts bends, from a
    /// `spine` path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spine: Option<Vec<Point>>,
    /// Shines and shades the drawing marks, each an empty group in the drawing.
    #[serde(skip)]
    pub(crate) marks: Vec<Mark>,
    /// Lights the drawing carries at `anchor-light` and `anchor-light-NAME` markers.
    #[serde(skip)]
    pub(crate) lamps: Vec<Lamp>,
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
    /// Two groups declare the same part, state, read mark or anchor, or two words of
    /// `data-paints` the same paint.
    #[error("duplicate {kind} `{name}`")]
    Duplicate {
        /// `part`, `state`, `read`, `anchor`, `mark` or `paint`.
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
    /// A word of `data-paints` that is not a name and a theme role.
    #[error("paint `{0}` is not written `NAME:ROLE`")]
    BadPaint(String),
    /// The default state names no state group.
    #[error("default state `{0}` has no state group")]
    UnknownDefaultState(String),
    /// `data-closure` names no closure kind.
    #[error("closure kind `{0}` is neither `cap` nor `plug`")]
    UnknownClosure(String),
    /// Marks of one closure name different kinds.
    #[error("{} is marked both `cap` and `plug`", .0.as_ref().map_or_else(|| "the drawing".to_owned(), |part| format!("part `{part}`")))]
    MixedClosure(Option<String>),
    /// An `inside` or `front` convention id on an element of the wrong kind.
    #[error("`{id}` cannot be a `{element}`")]
    ConventionElement {
        /// `inside`, a shape, or `front`, a group.
        id: &'static str,
        /// The element carrying it.
        element: String,
    },
    /// A `stump-NAME` group without a `part-NAME` group it stands in for.
    #[error("stump `{0}` has no part `{0}`")]
    StumpWithoutPart(String),
    /// A part inside groups whose transforms flatten it, so no pose of it can be drawn.
    #[error("part `{0}` sits in groups whose transforms flatten it")]
    FlattenedPart(String),
    /// A `spine` or `spine-NAME` marker that draws no line of two points or more.
    #[error("spine `{0}` draws no line")]
    BadSpine(String),
    /// A `spine-NAME` marker without a `part-NAME` group.
    #[error("spine `{0}` has no part `{0}`")]
    SpineWithoutPart(String),
    /// A spine that does not start at the pivot its part's anchor sets.
    #[error("spine `{0}` does not start at the pivot of part `{0}`")]
    SpineOffPivot(String),
    /// A `shine`, `shade`, `shine-NAME` or `shade-NAME` mark on an element that is neither a
    /// group nor a shape, or on a group holding a `use` or `text`.
    #[error("mark `{id}` cannot be a `{element}`")]
    MarkElement {
        /// The mark's id.
        id: String,
        /// The element carrying it.
        element: String,
    },
    /// A mark on a part, or on the drawing outside parts, that paints no area for it to lie on.
    #[error("mark `{0}` lies on nothing painted")]
    MarkWithoutBody(String),
    /// Active content, references leaving the asset, or arcs too large to flatten.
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
    /// A path arc so large that flattening it into curves would exhaust memory.
    #[error("an arc in `d` is too large to flatten")]
    OversizedArc,
    /// The asset exceeds the total geometry sampling budget.
    #[error("asset geometry exceeds the sampling budget")]
    GeometryBudget,
}

/// An asset parsed from SVG text.
///
/// Conventions: `id="part-NAME"` groups are parts, `id="state-NAME"` groups are states, a group
/// or shape with `id="read-NAME"` holds what the viewer must be able to read, such as a code,
/// elements with `id="anchor-NAME"` mark points and are removed, an anchor named `light` or
/// `light-NAME` carries a light shining while its state group shows, a `spine-NAME` path marks the
/// centre line along which part `NAME` bends and `spine` the one of the drawing outside parts,
/// both removed, a group or shape with `id="shine"`, `shine-NAME`, `shade` or `shade-NAME` draws
/// the reflection of a light on the body it lies on or the side the lights leave dark, as they
/// look with the light on the side the mark lies on, `data-default-state` on the root
/// picks the default state, `data-closure` on the root, a part or a state marks what shuts the
/// `mouth` it is attached to, a state only while it shows, as a `cap` that turns or a `plug` that
/// does not, `data-act` on the root names the animation the drawing plays, `data-tags` on the root
/// lists whitespace-separated words the drawing is filed under, `data-paints` on the root lists
/// as `NAME:ROLE` the theme roles of what comes out of what is drawn, `data-material` on the root
/// names what it is made of, and colours use `role:NAME`, `role:NAME/PCT` or `slot:NAME` tokens.
/// Loading refuses content outside an element and attribute allow-list (scripts, event handlers,
/// `<style>`, `<foreignObject>`, links, raster images, SMIL animation) and references that do not
/// name an element of the same asset, so a drawing from an untrusted author is safe to inline.
/// It also refuses path arcs too large to flatten into curves.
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

/// Attributes that only the root of a whole document carries.
const DOCUMENT_ATTRIBUTES: [&str; 6] = [
    "viewBox",
    "width",
    "height",
    "xmlns",
    "version",
    "preserveAspectRatio",
];

impl SvgAsset {
    /// Parses an asset.
    ///
    /// # Errors
    /// [`AssetError`] for malformed SVG, content outside the allow-list, a missing `viewBox`, duplicate names, or unusable anchors.
    pub fn parse(text: &str) -> Result<Self, AssetError> {
        let mut root = Element::parse(text)?;
        crate::sanitise::check(&mut root)?;
        root.walk_mut(&mut normalise_strokes);
        let view_box = view_box_of(&root)?;
        let default_state = root.remove("data-default-state");
        let act = root.remove("data-act");
        let tags = root
            .remove("data-tags")
            .map(|words| words.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        let paints = paints_of(&root.remove("data-paints").unwrap_or_default())?;
        let material = root.remove("data-material");
        let mut closures = take_closures(&mut root)?;
        let mut inside = None;
        interior(&root, local_transform(&root), &mut inside)?;
        for key in DOCUMENT_ATTRIBUTES {
            root.remove(key);
        }
        "g".clone_into(&mut root.name);

        let lamp_states = light::lamp_states(&root);
        let FoundAnchors {
            points: anchors,
            carried,
        } = anchors_of(&mut root)?;
        let lamps = lamps_of(&anchors, &carried, &lamp_states);
        let mut spines = BTreeMap::new();
        extract_spines(&mut root, Affine::default(), &mut spines)?;
        let mut taken = Vec::new();
        take_marks(&mut root, Affine::default(), None, None, &mut taken)?;

        let mut parts = Vec::new();
        let mut states = Vec::new();
        let mut reads = Vec::new();
        let mut seen = BTreeSet::new();
        collect_groups(
            &root,
            local_transform(&root),
            None,
            &anchors,
            &mut Groups {
                parts: &mut parts,
                states: &mut states,
                reads: &mut reads,
                seen: &mut seen,
            },
        )?;
        for (anchor, part) in carried {
            if let Some(part) = parts.iter_mut().find(|candidate| candidate.name == part) {
                part.anchors.push(anchor);
            }
        }
        let spine = attach_spines(spines, &mut parts, &anchors)?;
        for part in &mut parts {
            part.closure = closures.remove(&Some(part.name.clone()));
        }
        let painted_hulls = painted_hulls(&root, view_box);
        let marks = marks_on(taken, &painted_hulls, &states)?;
        hide_stumps(&mut root, &parts)?;

        let slots = slots_of(&root);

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
                painted_hulls,
                states,
                reads,
                default_state,
                anchors,
                slots,
                closure: closures.remove(&None),
                act,
                tags,
                paints,
                material,
                inside,
                spine,
                marks,
                lamps,
            },
            root,
        })
    }
}

/// The role of each paint `words`, the value of `data-paints`, names.
///
/// # Errors
/// [`AssetError::BadPaint`] for a word that is not `NAME:ROLE`, its name free of `/`, and
/// [`AssetError::Duplicate`] for a name stated twice.
fn paints_of(words: &str) -> Result<BTreeMap<String, String>, AssetError> {
    let mut paints = BTreeMap::new();
    for word in words.split_whitespace() {
        let (name, role) = word
            .split_once(':')
            .filter(|(name, role)| {
                !name.is_empty() && !name.contains('/') && crate::theme::valid_name(role)
            })
            .ok_or_else(|| AssetError::BadPaint(word.to_owned()))?;
        if paints.insert(name.to_owned(), role.to_owned()).is_some() {
            return Err(AssetError::Duplicate {
                kind: "paint",
                name: name.to_owned(),
            });
        }
    }
    Ok(paints)
}

/// The `viewBox` of `root`.
///
/// # Errors
/// [`AssetError::MissingViewBox`] when it is absent, malformed or empty.
fn view_box_of(root: &Element) -> Result<Rect, AssetError> {
    root.get("viewBox")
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
        .ok_or(AssetError::MissingViewBox)
}

const STROKE_LENGTHS: [&str; 3] = ["stroke-width", "stroke-dasharray", "stroke-dashoffset"];

/// Divides every `stroke-width` of `drawing` by `scale`, giving the root the divided default, so
/// its strokes keep their width under that scale.
pub(crate) fn divide_strokes(drawing: &mut Element, scale: f64) {
    if drawing.get("stroke-width").is_none() {
        drawing.set("stroke-width", "1");
    }
    if (scale - 1.0).abs() < 1e-12 {
        return;
    }
    drawing.walk_mut(&mut |element| {
        if let Some(width) = element.get("stroke-width").and_then(stroke_width) {
            element.set("stroke-width", fmt_num(width / scale));
        }
    });
}

/// Multiplies the stroke width and the dash pattern `element` states by `factor`, giving it
/// `around`, the width it would inherit, when it states none.
pub(crate) fn stretch_strokes(element: &mut Element, around: f64, factor: f64) {
    if (factor - 1.0).abs() < 1e-9 {
        return;
    }
    if element.get("stroke-width").is_none() {
        element.set("stroke-width", fmt_num(around));
    }
    for name in STROKE_LENGTHS {
        let stretched = element.get(name).and_then(|value| {
            value
                .split(|character: char| character == ',' || character.is_ascii_whitespace())
                .filter(|length| !length.is_empty())
                .map(|length| stroke_width(length).map(|length| fmt_num(length * factor)))
                .collect::<Option<Vec<String>>>()
        });
        if let Some(stretched) = stretched {
            element.set(name, stretched.join(" "));
        }
    }
}

/// Stroke width what the element `id` of `drawing` holds takes unless it states its own.
pub(crate) fn width_within(drawing: &Element, id: &str) -> f64 {
    let mut path = Vec::new();
    path_to(drawing, id, &mut path);
    path.iter()
        .rev()
        .find_map(|element| element.get("stroke-width").and_then(stroke_width))
        .unwrap_or(1.0)
}

/// Moves inline stroke widths and dash patterns into attributes and converts pixel widths to
/// numbers.
fn normalise_strokes(element: &mut Element) {
    if element.get("style").is_some_and(|style| {
        STROKE_LENGTHS
            .iter()
            .any(|property| style.contains(property))
    }) && let Some(style) = element.remove("style")
    {
        let mut values: [Option<(&str, bool)>; STROKE_LENGTHS.len()] = [None; STROKE_LENGTHS.len()];
        let retained: Vec<_> = style
            .split(';')
            .filter(|declaration| {
                let Some((property, value)) = declaration.split_once(':') else {
                    return true;
                };
                let Some(index) = STROKE_LENGTHS
                    .iter()
                    .position(|name| *name == property.trim())
                else {
                    return true;
                };
                let (value, priority) = value
                    .rsplit_once('!')
                    .filter(|(_, priority)| priority.trim().eq_ignore_ascii_case("important"))
                    .map_or((value, false), |(value, _)| (value, true));
                if priority || !values[index].is_some_and(|(_, important)| important) {
                    values[index] = Some((value.trim(), priority));
                }
                false
            })
            .collect();
        for (name, value) in STROKE_LENGTHS.into_iter().zip(values) {
            if let Some((value, _)) = value {
                element.set(name, value);
            }
        }
        let retained = retained.join(";");
        if !retained.trim().is_empty() {
            element.set("style", retained);
        }
    }
    if let Some((_, width)) = element
        .attrs
        .iter_mut()
        .find(|(name, _)| name == "stroke-width")
        && let Some(number) = width.strip_suffix("px")
        && number.parse::<f64>().is_ok()
    {
        width.truncate(width.len() - 2);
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

/// `slot:NAME` names painted anywhere in `root`, sorted.
fn slots_of(root: &Element) -> Vec<String> {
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
    slots.into_iter().collect()
}

/// Elements the `inside` and `front` convention ids may sit on.
const CONVENTIONS: [(&str, &[&str]); 2] = [
    ("inside", &["path", "rect", "circle", "ellipse", "polygon"]),
    ("front", &["g"]),
];

/// Checks the convention ids below `element`, whose units `transform` maps to the asset's, and
/// keeps the `inside` shape in `found` with the transforms around it folded in.
fn interior(
    element: &Element,
    transform: Affine,
    found: &mut Option<Element>,
) -> Result<(), AssetError> {
    for child in element.elements() {
        let transform = transform.then(&local_transform(child));
        if let Some((id, kinds)) = CONVENTIONS.iter().find(|(id, _)| child.id() == Some(*id)) {
            if !kinds.contains(&child.name.as_str()) {
                return Err(AssetError::ConventionElement {
                    id,
                    element: child.name.clone(),
                });
            }
            if *id == "inside" {
                let mut shape = child.clone();
                shape.remove("id");
                shape.set(
                    "transform",
                    format!("matrix({})", transform.matrix().map(fmt_num).join(" ")),
                );
                *found = Some(shape);
            }
        }
        interior(child, transform, found)?;
    }
    Ok(())
}

/// The lights the anchors among `anchors` carry, each on the part `carried` names and shining in
/// the state `states` names.
fn lamps_of(
    anchors: &BTreeMap<String, Point>,
    carried: &BTreeMap<String, String>,
    states: &BTreeMap<String, String>,
) -> Vec<Lamp> {
    anchors
        .iter()
        .filter(|(name, _)| is_lamp(name))
        .map(|(name, &at)| Lamp {
            name: name.clone(),
            at,
            part: carried.get(name).cloned(),
            state: states.get(name).cloned(),
        })
        .collect()
}

/// The states what an element holds shows in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows<'e> {
    Always,
    /// Only in this state.
    In(&'e str),
    /// In none, as a state group drawn in the group of another state.
    Never,
}

impl<'e> Shows<'e> {
    /// When what `element`, drawn where this holds, holds shows.
    fn within(self, element: &'e Element) -> Self {
        match (self, element.id().and_then(|id| id.strip_prefix("state-"))) {
            (around, None) => around,
            (Self::Always, Some(state)) => Self::In(state),
            (Self::In(_) | Self::Never, Some(_)) => Self::Never,
        }
    }

    /// The only state it shows in, absent when it shows in every state or in none.
    fn state(self) -> Option<&'e str> {
        match self {
            Self::In(state) => Some(state),
            Self::Always | Self::Never => None,
        }
    }
}

/// Each of `taken` lying on the outline of what its body paints among `painted_hulls` in each of
/// the states `states` of the drawing.
///
/// # Errors
/// [`AssetError::MarkWithoutBody`] when a body paints nothing.
fn marks_on(
    taken: Vec<Taken>,
    painted_hulls: &[PaintedHull],
    states: &[String],
) -> Result<Vec<Mark>, AssetError> {
    taken
        .into_iter()
        .map(|taken| {
            let id = taken.id.clone();
            mark_on(taken, painted_hulls, states).ok_or(AssetError::MarkWithoutBody(id))
        })
        .collect()
}

/// `taken` lying on the outline of what its body paints among `painted_hulls` in each state it
/// shows in among `states`, `None` when that encloses no area in any.
fn mark_on(taken: Taken, painted_hulls: &[PaintedHull], states: &[String]) -> Option<Mark> {
    let body = || painted_hulls.iter().filter(|hull| hull.part == taken.part);
    let outlines = if body().all(|hull| hull.state.is_none()) {
        let outline = body().flat_map(|hull| hull.points.iter().copied());
        vec![(None, outline.collect())]
    } else {
        states
            .iter()
            .filter(|state| taken.state.as_ref().is_none_or(|own| own == *state))
            .map(|state| {
                let outline = body()
                    .filter(|hull| hull.shows_in(state))
                    .flat_map(|hull| hull.points.iter().copied());
                (Some(state.clone()), outline.collect())
            })
            .collect()
    };
    taken.on(outlines)
}

/// Takes every shine and shade mark below `element`, whose units `transform` maps to the
/// asset's and which lies in `part` and in the state group `state`, out of the drawing into `found`,
/// leaving its group empty. Definitions, clips, masks, paint servers, filters and what never shows
/// hold no mark.
fn take_marks(
    element: &mut Element,
    transform: Affine,
    part: Option<&str>,
    state: Option<&str>,
    found: &mut Vec<Taken>,
) -> Result<(), AssetError> {
    let shows = state.map_or(Shows::Always, Shows::In).within(element);
    if shows == Shows::Never {
        return Ok(());
    }
    let state = shows.state().map(str::to_owned);
    let transform = transform.then(&local_transform(element));
    let part = element
        .id()
        .and_then(|id| id.strip_prefix("part-"))
        .or(part)
        .map(str::to_owned);
    for child in element.elements_mut() {
        if skips_geometry(child) || child.name == "filter" {
            continue;
        }
        let Some((id, kind)) = child
            .id()
            .and_then(|id| Some((id.to_owned(), mark_kind(id)?)))
        else {
            take_marks(child, transform, part.as_deref(), state.as_deref(), found)?;
            continue;
        };
        if found.iter().any(|taken| taken.id == id) {
            return Err(AssetError::Duplicate {
                kind: "mark",
                name: id,
            });
        }
        let to_asset = transform.then(&local_transform(child));
        let tolerance = FLATTENING / libm::fmaximum_num(to_asset.stretch(), 1e-9);
        let mut shapes = Vec::new();
        if child.name == "g" {
            let mut unshaped = None;
            child.walk(&mut |element| {
                if matches!(element.name.as_str(), "use" | "text") {
                    unshaped.get_or_insert_with(|| element.name.clone());
                }
            });
            if let Some(element) = unshaped {
                return Err(AssetError::MarkElement { id, element });
            }
            let own: Vec<(String, String)> = child
                .attrs
                .iter()
                .filter(|(name, _)| !GEOMETRY.contains(&name.as_str()))
                .cloned()
                .collect();
            mark_shapes(child, Affine::default(), &own, tolerance, &mut shapes);
        } else if SHAPES.contains(&child.name.as_str()) {
            shapes.push((mark_paint(&[], child), shape_runs(child, tolerance)));
        } else {
            return Err(AssetError::MarkElement {
                id,
                element: child.name.clone(),
            });
        }
        let mut group = Element::new("g").with("id", id.as_str());
        if let Some(transform) = child.get("transform") {
            group.set("transform", transform);
        }
        *child = group;
        found.push(Taken {
            id,
            kind,
            part: part.clone(),
            state: state.clone(),
            to_asset,
            shapes,
        });
    }
    Ok(())
}

/// Collects into `shapes` each shape below mark group `group`, its paint and its runs of corners
/// in the group's units, which `transform` maps the units of `group` to, with the paints of the
/// groups around it, `inherited`, those of the innermost last.
fn mark_shapes(
    group: &Element,
    transform: Affine,
    inherited: &[(String, String)],
    tolerance: f64,
    shapes: &mut Vec<Painted>,
) {
    for child in group.elements() {
        if skips_geometry(child) || property(child, "display") == Some("none") {
            continue;
        }
        let inner = transform.then(&local_transform(child));
        if SHAPES.contains(&child.name.as_str()) {
            let runs = shape_runs(child, tolerance / libm::fmaximum_num(inner.stretch(), 1e-9))
                .into_iter()
                .map(|(corners, closed)| {
                    (
                        corners
                            .into_iter()
                            .map(|corner| inner.apply(corner))
                            .collect(),
                        closed,
                    )
                })
                .collect();
            shapes.push((mark_paint(inherited, child), runs));
        } else {
            let mut passed = inherited.to_vec();
            passed.extend(
                child
                    .attrs
                    .iter()
                    .filter(|(name, _)| name == "opacity" || !UNINHERITED.contains(&name.as_str()))
                    .filter(|(name, _)| !GEOMETRY.contains(&name.as_str()))
                    .cloned(),
            );
            mark_shapes(child, inner, &passed, tolerance, shapes);
        }
    }
}

/// A `path` painted as `shape` with the paints `inherited` from the groups around it, without
/// geometry.
fn mark_paint(inherited: &[(String, String)], shape: &Element) -> Element {
    let mut paint = Element::new("path");
    for (name, value) in inherited.iter().chain(&shape.attrs) {
        if GEOMETRY.contains(&name.as_str()) {
            continue;
        }
        let merged = match (name.as_str(), paint.get(name)) {
            ("opacity", Some(outer)) => outer
                .parse::<f64>()
                .ok()
                .zip(value.parse::<f64>().ok())
                .map_or_else(|| value.clone(), |(outer, inner)| fmt_num(outer * inner)),
            ("style", Some(outer)) => format!("{outer};{value}"),
            _ => value.clone(),
        };
        paint.set(name.as_str(), merged);
    }
    paint
}

/// Attributes of a shape that place or name it rather than paint it.
pub(crate) const GEOMETRY: [&str; 18] = [
    "id",
    "transform",
    "x",
    "y",
    "width",
    "height",
    "rx",
    "ry",
    "cx",
    "cy",
    "r",
    "d",
    "points",
    "x1",
    "y1",
    "x2",
    "y2",
    "pathLength",
];

/// Removes every `data-closure` from `root`, giving what they mark by the innermost part around
/// them.
fn take_closures(root: &mut Element) -> Result<BTreeMap<Option<String>, Closure>, AssetError> {
    let mut found = BTreeMap::new();
    read_closures(root, None, None, &mut found)?;
    root.walk_mut(&mut |element| {
        element.remove("data-closure");
    });
    Ok(found)
}

/// Records what every `data-closure` in `element`, which lies in `part` and in `state`, marks by
/// the innermost part around it.
fn read_closures(
    element: &Element,
    part: Option<&str>,
    state: Option<&str>,
    found: &mut BTreeMap<Option<String>, Closure>,
) -> Result<(), AssetError> {
    if let Some(kind) = element.get("data-closure") {
        let kind = [ClosureKind::Cap, ClosureKind::Plug]
            .into_iter()
            .find(|known| known.as_str() == kind)
            .ok_or_else(|| AssetError::UnknownClosure(kind.to_owned()))?;
        let part = part.map(str::to_owned);
        match found.entry(part.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(Closure {
                    kind,
                    states: state.map(str::to_owned).into_iter().collect(),
                });
            }
            Entry::Occupied(entry) if entry.get().kind != kind => {
                return Err(AssetError::MixedClosure(part));
            }
            // A mark on the whole comes before those on its states and covers them.
            Entry::Occupied(mut entry) => {
                if !entry.get().states.is_empty() {
                    entry.get_mut().states.extend(state.map(str::to_owned));
                }
            }
        }
    }
    for child in element.elements() {
        let id = child.id().unwrap_or_default();
        let (part, state) = if let Some(inner) = id.strip_prefix("part-") {
            (Some(inner), None)
        } else {
            (part, id.strip_prefix("state-").or(state))
        };
        read_closures(child, part, state, found)?;
    }
    Ok(())
}

/// Marks in `svg`, a drawing cut out of another as `part` with the parts `nested` in it, what they
/// shut.
fn mark_closures(svg: &mut Element, part: &Part, nested: &[&Part]) {
    if let Some(closure) = &part.closure
        && closure.states.is_empty()
    {
        svg.set("data-closure", closure.kind.as_str());
    }
    let whole = nested
        .iter()
        .filter_map(|inner| Some((format!("part-{}", inner.name), inner.closure.as_ref()?)))
        .filter(|(_, closure)| closure.states.is_empty())
        .map(|(id, closure)| (id, closure.kind));
    let states = std::iter::once(&part)
        .chain(nested)
        .filter_map(|marked| marked.closure.as_ref())
        .flat_map(|closure| {
            closure
                .states
                .iter()
                .map(|state| (format!("state-{state}"), closure.kind))
        });
    let marks: BTreeMap<String, ClosureKind> = whole.chain(states).collect();
    svg.walk_mut(&mut |element| {
        if let Some(kind) = element.id().and_then(|id| marks.get(id)) {
            element.set("data-closure", kind.as_str());
        }
    });
}

/// Hides every `stump-NAME` group, which the compositor shows once part `NAME` is released.
fn hide_stumps(root: &mut Element, parts: &[Part]) -> Result<(), AssetError> {
    let mut orphan = None;
    root.walk_mut(&mut |element| {
        let Some(name) = element.id().and_then(|id| id.strip_prefix("stump-")) else {
            return;
        };
        if parts.iter().all(|part| part.name != name) {
            orphan.get_or_insert_with(|| name.to_owned());
        }
        element.set("display", "none");
    });
    orphan.map_or(Ok(()), |name| Err(AssetError::StumpWithoutPart(name)))
}

/// Attributes of an enclosing group that do not pass to what it holds.
const UNINHERITED: [&str; 6] = ["id", "opacity", "display", "clip-path", "mask", "filter"];

/// The groups from `element` down to the one with `id`, both included.
fn path_to<'e>(element: &'e Element, id: &str, path: &mut Vec<&'e Element>) -> bool {
    path.push(element);
    let found =
        element.id() == Some(id) || element.elements().any(|child| path_to(child, id, path));
    if !found {
        path.pop();
    }
    found
}

/// Outline in asset units of the one shape of the `clipPath` on the innermost group around part
/// `name` of `drawing`, absent when no such clip confines the part.
pub(crate) fn confining_outline(
    drawing: &Element,
    name: &str,
    view_box: Rect,
) -> Option<Vec<Point>> {
    let mut path = Vec::new();
    path_to(drawing, &format!("part-{name}"), &mut path).then_some(())?;
    let (_, enclosing) = path.split_last()?;
    let mut transform = Affine::default();
    let mut clip = None;
    for group in enclosing {
        transform = transform.then(&local_transform(group));
        if let Some(id) = property(group, "clip-path").and_then(crate::xml::leading_local_url) {
            clip = Some((id, transform));
        }
    }
    let (id, transform) = clip?;
    let mut sources = BTreeMap::new();
    clip_sources(drawing, Paint::INITIAL, &mut sources);
    let &(source, _) = sources.get(id)?;
    if source.name != "clipPath" || source.get("clipPathUnits") == Some("objectBoundingBox") {
        return None;
    }
    let mut shapes = source.elements();
    let (Some(shape), None) = (shapes.next(), shapes.next()) else {
        return None;
    };
    let mut points = Vec::new();
    shape_points(
        shape,
        transform.then(&local_transform(source)),
        view_box,
        &mut points,
    );
    Some(points)
}

/// Outlines in asset units of the opaque filled shapes `drawing` paints after its part `name`,
/// each with the only state it shows in, if any.
pub(crate) fn covering_outlines(
    drawing: &Element,
    name: &str,
    view_box: Rect,
) -> Vec<(Option<String>, Vec<Point>)> {
    struct Inherited<'e> {
        transform: Affine,
        paint: Paint,
        opaque: bool,
        shows: Shows<'e>,
    }
    fn visit<'e>(
        element: &'e Element,
        id: &str,
        around: &Inherited<'e>,
        view_box: Rect,
        after: &mut bool,
        found: &mut Vec<(Option<String>, Vec<Point>)>,
    ) {
        if skips_geometry(element) || property(element, "display") == Some("none") {
            return;
        }
        let shows = around.shows.within(element);
        if shows == Shows::Never {
            return;
        }
        if element.id() == Some(id) {
            *after = true;
            return;
        }
        let paint = around.paint.inherited(element);
        let opaque = around.opaque
            && ["opacity", "fill-opacity"].into_iter().all(|name| {
                property(element, name)
                    .and_then(|value| value.parse::<f64>().ok())
                    .is_none_or(|value| value >= 1.0)
            });
        if *after
            && opaque
            && paint.fill
            && paint.visible
            && matches!(
                element.name.as_str(),
                "path" | "rect" | "circle" | "ellipse" | "polygon"
            )
        {
            let mut points = Vec::new();
            shape_points(element, around.transform, view_box, &mut points);
            found.push((shows.state().map(str::to_owned), points));
        }
        let inner = Inherited {
            transform: around.transform.then(&local_transform(element)),
            paint,
            opaque,
            shows,
        };
        for child in element.elements() {
            visit(child, id, &inner, view_box, after, found);
        }
    }
    let mut found = Vec::new();
    visit(
        drawing,
        &format!("part-{name}"),
        &Inherited {
            transform: Affine::default(),
            paint: Paint::INITIAL,
            opaque: true,
            shows: Shows::Always,
        },
        view_box,
        &mut false,
        &mut found,
    );
    found
}

/// Cuts part `name` out of `asset`, retaining inherited transforms, paints, definitions, nested
/// parts with the anchors drawn in them and what it and they shut. An `inside` shape among the
/// definitions or in the part lies where it does in `asset`.
///
/// Its view box holds the part's bounds, its pivot and all it paints, outlines included.
///
/// Returns `None` when the part has no drawing or bounds.
///
/// # Errors
/// Returns [`AssetError`] when the extracted drawing cannot form a valid asset.
pub fn cut(asset: &dyn Asset, name: &str) -> Result<Option<SvgAsset>, AssetError> {
    let info = asset.info();
    let Some(part) = info.part(name) else {
        return Ok(None);
    };
    let mut drawing = asset.render();
    light::restore(&mut drawing, &info.marks);
    let mut defs = Vec::new();
    take_defs(&mut drawing, &mut defs);
    let mut path = Vec::new();
    if !path_to(&drawing, &format!("part-{name}"), &mut path) {
        return Ok(None);
    }
    let Some((cut_out, enclosing)) = path.split_last() else {
        return Ok(None);
    };
    let mut piece = (*cut_out).clone();
    piece.remove("id");
    for group in enclosing.iter().rev() {
        let mut wrapper = Element::new("g");
        wrapper.attrs = group
            .attrs
            .iter()
            .filter(|(key, _)| !UNINHERITED.contains(&key.as_str()))
            .cloned()
            .collect();
        piece = wrapper.child(piece);
    }
    let nested: Vec<&Part> = info
        .parts
        .iter()
        .filter(|candidate| {
            let mut within = candidate.within.as_deref();
            while let Some(enclosing) = within {
                if enclosing == name {
                    return true;
                }
                within = info.part(enclosing).and_then(|part| part.within.as_deref());
            }
            false
        })
        .collect();
    drop_external_stumps(&mut piece, &nested);
    let Some(bounds) = Rect::from_points(part.bounds.corners().into_iter().chain([part.pivot]))
    else {
        return Ok(None);
    };
    let mut svg = Element::new("svg")
        .with("xmlns", "http://www.w3.org/2000/svg")
        .with(
            "viewBox",
            format!(
                "{} {} {} {}",
                fmt_num(bounds.x),
                fmt_num(bounds.y),
                fmt_num(libm::fmaximum_num(bounds.width, 1e-3)),
                fmt_num(libm::fmaximum_num(bounds.height, 1e-3))
            ),
        );
    svg.children.extend(defs.into_iter().map(Node::Element));
    svg.push(piece);
    push_anchors(&mut svg, info, part, &nested);
    push_spines(&mut svg, part, &nested);
    mark_closures(&mut svg, part, &nested);
    let mut piece = SvgAsset::parse(&svg.to_string())?;
    // The groups around definitions stay behind, and their transforms with them.
    if piece.info.inside.is_some() {
        piece.info.inside.clone_from(&info.inside);
    }
    piece.info.view_box = piece
        .info
        .painted_hulls
        .iter()
        .filter_map(PaintedHull::extent)
        .fold(piece.info.view_box, |reach, painted| reach.union(&painted));
    Ok(Some(piece))
}

/// The marker of anchor `name` at `at`.
fn anchor_marker(name: &str, at: Point) -> Element {
    Element::new("circle")
        .with("id", format!("anchor-{name}"))
        .with("cx", at.x.to_string())
        .with("cy", at.y.to_string())
        .with("r", "1")
}

/// Pushes onto `svg`, a drawing cut out of the one `info` describes as `part` with the parts
/// `nested` in it, a marker for its origin and pivot, for each anchor drawn in them, inside the
/// part that carries it, and for the pivot and axis of each nested part.
fn push_anchors(svg: &mut Element, info: &AssetInfo, part: &Part, nested: &[&Part]) {
    svg.push(anchor_marker("origin", part.pivot));
    svg.push(anchor_marker("pivot", part.pivot));
    let mut placed = BTreeSet::new();
    for carrier in std::iter::once(part).chain(nested.iter().copied()) {
        let anchors = carrier
            .anchors
            .iter()
            .filter(|anchor| !matches!(anchor.as_str(), "origin" | "pivot"))
            .filter_map(|anchor| Some((anchor, *info.anchors.get(anchor)?)));
        for (anchor, at) in anchors {
            placed.insert(anchor.as_str());
            let state = info
                .lamps
                .iter()
                .find(|lamp| lamp.name == *anchor)
                .and_then(|lamp| lamp.state.as_ref());
            let groups = [
                (carrier.name != part.name).then(|| format!("part-{}", carrier.name)),
                state.map(|state| format!("state-{state}")),
            ];
            push_anchor(svg, groups.into_iter().flatten(), anchor, at);
        }
    }
    for inner in nested {
        let (pivot, axis) = (
            format!("pivot-{}", inner.name),
            format!("axis-{}", inner.name),
        );
        if !placed.contains(pivot.as_str()) {
            svg.push(anchor_marker(&pivot, inner.pivot));
        }
        if inner.axis.abs() > f64::EPSILON && !placed.contains(axis.as_str()) {
            let (sin, cos) = libm::sincos(inner.axis.to_radians());
            let end = Point::new(inner.pivot.x + cos, inner.pivot.y + sin);
            svg.push(anchor_marker(&axis, end));
        }
    }
}

/// Puts the marker of `anchor`, at `at` in the units of `svg`, inside the innermost group of `svg`
/// that `ids` lead to, each looked for inside the one before and passed over when it is not there.
/// It goes into `svg` itself when none is there or the transforms around the group flatten it.
fn push_anchor(svg: &mut Element, ids: impl Iterator<Item = String>, anchor: &str, at: Point) {
    let mut path = vec![&*svg];
    let mut innermost = None;
    for id in ids {
        let mut deeper = Vec::new();
        if path
            .last()
            .is_some_and(|group| path_to(group, &id, &mut deeper))
        {
            path.pop();
            path.append(&mut deeper);
            innermost = Some(id);
        }
    }
    let undone = path
        .iter()
        .fold(Affine::default(), |transform, group| {
            transform.then(&local_transform(group))
        })
        .inverse();
    match undone.zip(innermost.and_then(|id| svg.find_mut(&id))) {
        Some((undone, group)) => group.push(anchor_marker(anchor, undone.apply(at))),
        None => svg.push(anchor_marker(anchor, at)),
    }
}

/// Moves definitions and paint servers into `defs`.
fn take_defs(element: &mut Element, defs: &mut Vec<Element>) {
    element.children.retain_mut(|child| match child {
        Node::Element(inner)
            if matches!(
                inner.name.as_str(),
                "defs"
                    | "clipPath"
                    | "mask"
                    | "filter"
                    | "linearGradient"
                    | "radialGradient"
                    | "pattern"
            ) =>
        {
            defs.push(std::mem::take(inner));
            false
        }
        Node::Element(inner) => {
            take_defs(inner, defs);
            true
        }
        Node::Text(_) => true,
    });
}

/// Removes stumps whose parts are absent from the extracted drawing.
fn drop_external_stumps(element: &mut Element, parts: &[&Part]) {
    element.children.retain_mut(|child| {
        let Node::Element(inner) = child else {
            return true;
        };
        if inner
            .id()
            .and_then(|id| id.strip_prefix("stump-"))
            .is_some_and(|name| !parts.iter().any(|part| part.name == name))
        {
            return false;
        }
        drop_external_stumps(inner, parts);
        true
    });
}

pub(crate) fn local_transform(element: &Element) -> Affine {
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
            .and_then(|id| marker_name(id, "anchor"))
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

/// Pushes onto `svg`, a drawing cut out of another as `part` with the parts `nested` in it, a
/// `polyline` marking each spine they draw.
fn push_spines(svg: &mut Element, part: &Part, nested: &[&Part]) {
    let marked =
        part.spine
            .as_ref()
            .map(|points| ("spine".to_owned(), points))
            .into_iter()
            .chain(nested.iter().filter_map(|inner| {
                Some((format!("spine-{}", inner.name), inner.spine.as_ref()?))
            }));
    for (id, points) in marked {
        let corners: Vec<String> = points
            .iter()
            .map(|point| format!("{} {}", fmt_num(point.x), fmt_num(point.y)))
            .collect();
        svg.push(
            Element::new("polyline")
                .with("id", id)
                .with("points", corners.join(" ")),
        );
    }
}

/// Gives each part of `parts` its spine of `spines`, its pivot the spine's start unless an anchor
/// places it, and returns the spine of the drawing outside parts.
fn attach_spines(
    mut spines: BTreeMap<String, Vec<Point>>,
    parts: &mut [Part],
    anchors: &BTreeMap<String, Point>,
) -> Result<Option<Vec<Point>>, AssetError> {
    let spine = spines.remove("");
    for (name, points) in spines {
        let part = parts
            .iter_mut()
            .find(|part| part.name == name)
            .ok_or_else(|| AssetError::SpineWithoutPart(name.clone()))?;
        match anchors.get(&format!("pivot-{name}")) {
            Some(pivot) if pivot.distance(points[0]) > SPINE_REACH => {
                return Err(AssetError::SpineOffPivot(name));
            }
            Some(_) => {}
            None => part.pivot = points[0],
        }
        part.spine = Some(points);
    }
    Ok(spine)
}

/// Distance in asset units within which a spine starts at its part's pivot.
const SPINE_REACH: f64 = 0.5;

/// The name of a marker removed when loading the asset.
pub(crate) fn marker_name<'name>(id: &'name str, kind: &str) -> Option<&'name str> {
    if kind == "spine" && id == kind {
        Some("")
    } else {
        id.strip_prefix(kind)?.strip_prefix('-')
    }
}

/// Removes `spine` and `spine-NAME` markers, recording each as its points in asset units by
/// `NAME`, the empty name for `spine`.
fn extract_spines(
    element: &mut Element,
    transform: Affine,
    spines: &mut BTreeMap<String, Vec<Point>>,
) -> Result<(), AssetError> {
    let transform = transform.then(&local_transform(element));
    let mut index = 0;
    while index < element.children.len() {
        let Node::Element(child) = &mut element.children[index] else {
            index += 1;
            continue;
        };
        let name = child
            .id()
            .and_then(|id| marker_name(id, "spine"))
            .map(str::to_owned);
        let Some(name) = name else {
            extract_spines(child, transform, spines)?;
            index += 1;
            continue;
        };
        let mapping = transform.then(&local_transform(child));
        let points: Vec<Point> = shape_runs(child, FLATTENING)
            .into_iter()
            .next()
            .map(|(points, _)| {
                points
                    .into_iter()
                    .map(|point| mapping.apply(point))
                    .collect()
            })
            .unwrap_or_default();
        let label = || {
            if name.is_empty() {
                "spine".to_owned()
            } else {
                name.clone()
            }
        };
        if points.len() < 2 || points.windows(2).all(|pair| pair[0] == pair[1]) {
            return Err(AssetError::BadSpine(label()));
        }
        if spines.insert(name.clone(), points).is_some() {
            return Err(AssetError::Duplicate {
                kind: "spine",
                name: label(),
            });
        }
        element.children.remove(index);
    }
    Ok(())
}

/// Flattening tolerance of a spine or of a drawn shape, in asset units.
pub(crate) const FLATTENING: f64 = 0.05;

const SAMPLE_BUDGET: u32 = 65_536;

/// Whether the asset's transformed outlines fit the sampling budget.
pub(crate) fn geometry_within_budget(root: &Element) -> bool {
    fn visit(element: &Element, transform: Affine, remaining: &mut u32) -> bool {
        let transform = transform.then(&local_transform(element));
        let cost = sampling_cost(
            element,
            0.025 / libm::fmaximum_num(transform.stretch(), 1.0),
        );
        let Some(left) = remaining.checked_sub(cost) else {
            return false;
        };
        *remaining = left;
        element
            .elements()
            .all(|child| visit(child, transform, remaining))
    }
    let mut remaining = SAMPLE_BUDGET;
    visit(root, Affine::default(), &mut remaining)
}

/// Samples needed to bound a cubic's chord error.
fn cubic_samples(start: Point, first: Point, second: Point, end: Point, tolerance: f64) -> u32 {
    let curvature = libm::fmaximum_num(
        libm::hypot(
            start.x - 2.0 * first.x + second.x,
            start.y - 2.0 * first.y + second.y,
        ),
        libm::hypot(
            first.x - 2.0 * second.x + end.x,
            first.y - 2.0 * second.y + end.y,
        ),
    );
    let mut count = 1;
    while 0.75 * curvature / (f64::from(count) * f64::from(count)) > tolerance
        && count <= SAMPLE_BUDGET
    {
        count *= 2;
    }
    count
}

/// Samples needed for an ellipse's chord error.
fn ellipse_samples(radius: f64, tolerance: f64) -> u32 {
    let mut count = 16;
    while radius * (1.0 - libm::cos(core::f64::consts::PI / f64::from(count))) > tolerance
        && count <= SAMPLE_BUDGET
    {
        count *= 2;
    }
    count
}

/// Estimates outline sampling without allocating sampled points.
fn sampling_cost(element: &Element, tolerance: f64) -> u32 {
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    match element.name.as_str() {
        "circle" => ellipse_samples(number("r"), tolerance),
        "ellipse" | "rect" => {
            ellipse_samples(libm::fmaximum_num(number("rx"), number("ry")), tolerance)
        }
        "path" => {
            let mut current = Point::default();
            let mut start = current;
            let mut cost: u32 = 0;
            for segment in path::segments(element.get("d").unwrap_or("")) {
                let (end, count) = match segment {
                    Segment::Move(to) => {
                        start = to;
                        (start, 1)
                    }
                    Segment::Line(to) => (to, 1),
                    Segment::Close => (start, 1),
                    Segment::Cubic(first, second, end) => {
                        (end, cubic_samples(current, first, second, end, tolerance))
                    }
                };
                current = end;
                cost = cost.saturating_add(count);
                if cost > SAMPLE_BUDGET {
                    break;
                }
            }
            cost
        }
        "polygon" | "polyline" => u32::try_from(
            svgtypes::PointsParser::from(element.get("points").unwrap_or(""))
                .take(65_537)
                .count(),
        )
        .unwrap_or(u32::MAX),
        "line" | "text" | "use" => 4,
        _ => 0,
    }
}

const SHAPES: [&str; 7] = [
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

/// A painted shape of a drawing, its outline flattened in its own units.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DrawnShape {
    /// Place among the shapes of the drawing in document order, as [`each_shape_mut`] counts.
    pub(crate) order: usize,
    /// Innermost part drawing it, absent outside parts.
    pub(crate) part: Option<String>,
    /// State group it is drawn in, absent when it shows in every state.
    pub(crate) state: Option<String>,
    /// Map from its own units, inside its own `transform`, to asset units.
    pub(crate) transform: Affine,
    /// Whether its inside is painted.
    pub(crate) filled: bool,
    /// Stroke width in its own units, zero when its outline is not painted.
    pub(crate) stroke: f64,
    /// Runs of corners of its outline in its own units, each with whether it closes.
    pub(crate) runs: Vec<(Vec<Point>, bool)>,
}

impl DrawnShape {
    /// Whether it shows while its drawing shows `state`.
    pub(crate) fn shows_in(&self, state: &str) -> bool {
        self.state.as_deref().is_none_or(|own| own == state)
    }
}

/// Painted shapes of `root`, a drawing as [`Asset::render`] gives it, in document order,
/// skipping definitions, what is not displayed and what shows in no state.
pub(crate) fn drawn_shapes(root: &Element) -> Vec<DrawnShape> {
    struct Around<'a> {
        transform: Affine,
        paint: Paint,
        part: Option<&'a str>,
        shows: Shows<'a>,
    }
    fn walk<'e>(
        element: &'e Element,
        around: &Around<'e>,
        count: &mut usize,
        shapes: &mut Vec<DrawnShape>,
    ) {
        if skips_geometry(element) || property(element, "display") == Some("none") {
            return;
        }
        let inner = Around {
            transform: around.transform.then(&local_transform(element)),
            paint: around.paint.inherited(element),
            part: element
                .id()
                .and_then(|id| id.strip_prefix("part-"))
                .or(around.part),
            shows: around.shows.within(element),
        };
        if SHAPES.contains(&element.name.as_str()) {
            let filled = inner.paint.fill && element.name != "line";
            if inner.shows != Shows::Never && inner.paint.visible && (filled || inner.paint.stroke)
            {
                let tolerance = FLATTENING / libm::fmaximum_num(inner.transform.stretch(), 1e-9);
                shapes.push(DrawnShape {
                    order: *count,
                    part: inner.part.map(str::to_owned),
                    state: inner.shows.state().map(str::to_owned),
                    transform: inner.transform,
                    filled,
                    stroke: if inner.paint.stroke {
                        libm::fmaximum_num(inner.paint.width, 0.0)
                    } else {
                        0.0
                    },
                    runs: shape_runs(element, tolerance),
                });
            }
            *count += 1;
        }
        for child in element.elements() {
            walk(child, &inner, count, shapes);
        }
    }
    let mut shapes = Vec::new();
    let around = Around {
        transform: Affine::default(),
        paint: Paint::INITIAL,
        part: None,
        shows: Shows::Always,
    };
    walk(root, &around, &mut 0, &mut shapes);
    shapes
}

/// Calls `visit` on each shape of `root` with its place as [`drawn_shapes`] counts it.
pub(crate) fn each_shape_mut(root: &mut Element, visit: &mut impl FnMut(usize, &mut Element)) {
    fn walk(element: &mut Element, count: &mut usize, visit: &mut impl FnMut(usize, &mut Element)) {
        if skips_geometry(element) || property(element, "display") == Some("none") {
            return;
        }
        if SHAPES.contains(&element.name.as_str()) {
            visit(*count, element);
            *count += 1;
        }
        for child in element.elements_mut() {
            walk(child, count, visit);
        }
    }
    walk(root, &mut 0, visit);
}

/// Runs of corners of the outline of shape `element` in the units its `transform` maps from,
/// curves flattened within `tolerance`, each with whether it closes.
pub(crate) fn shape_runs(element: &Element, tolerance: f64) -> Vec<(Vec<Point>, bool)> {
    let tolerance = libm::fmaximum_num(tolerance, 1e-6);
    if sampling_cost(element, tolerance) > SAMPLE_BUDGET {
        let mut points = outline(element, None, tolerance, false).points;
        convex_hull(&mut points);
        return vec![(points, true)];
    }
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let corners = |closed: bool| {
        let mut segments: Vec<Segment> = element
            .get("points")
            .map(|points| {
                svgtypes::PointsParser::from(points)
                    .enumerate()
                    .map(|(index, (x, y))| {
                        let point = Point::new(x, y);
                        if index == 0 {
                            Segment::Move(point)
                        } else {
                            Segment::Line(point)
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if closed && !segments.is_empty() {
            segments.push(Segment::Close);
        }
        segments
    };
    let segments = match element.name.as_str() {
        "path" => element
            .get("d")
            .map(|data| path::segments(data).collect())
            .unwrap_or_default(),
        "rect" => rectangle_segments(element),
        "circle" | "ellipse" => {
            let (radius_x, radius_y) = ellipse_radii(element);
            let count = ellipse_samples(libm::fmaximum_num(radius_x, radius_y), tolerance);
            let mut points = ellipse_points(
                Point::new(number("cx"), number("cy")),
                (radius_x, radius_y),
                count,
            );
            points.dedup();
            return if points.len() > 1 {
                vec![(points, true)]
            } else {
                Vec::new()
            };
        }
        "line" => vec![
            Segment::Move(Point::new(number("x1"), number("y1"))),
            Segment::Line(Point::new(number("x2"), number("y2"))),
        ],
        "polyline" => corners(false),
        "polygon" => corners(true),
        _ => Vec::new(),
    };
    let mut runs: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut current = Point::default();
    let mut sampled = Vec::new();
    for segment in segments {
        match segment {
            Segment::Move(point) => runs.push((vec![point], false)),
            Segment::Line(point) => sampled.push(point),
            Segment::Cubic(first, second, end) => {
                let count = cubic_samples(current, first, second, end, tolerance);
                sample_cubic(current, first, second, end, count, &mut sampled);
            }
            Segment::Close => {
                let (points, closed) = runs
                    .last_mut()
                    .expect("every outline opens with a move before it closes");
                if points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
                *closed = true;
            }
        }
        if let Some((points, _)) = runs.last_mut() {
            for point in sampled.drain(..) {
                if points.last() != Some(&point) {
                    points.push(point);
                }
            }
            current = *points.last().expect("a run holds the point it opens on");
        }
        if segment == Segment::Close
            && let Some((points, _)) = runs.last()
        {
            current = points[0];
        }
    }
    runs.retain(|(points, _)| points.len() > 1);
    runs
}

/// Horizontal and vertical radii of a `circle` or an `ellipse`.
fn ellipse_radii(element: &Element) -> (f64, f64) {
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    if element.name == "circle" {
        (number("r"), number("r"))
    } else {
        (number("rx"), number("ry"))
    }
}

/// `count` points evenly spread in angle around the ellipse about `centre` on `radii`.
fn ellipse_points(centre: Point, radii: (f64, f64), count: u32) -> Vec<Point> {
    (0..count)
        .map(|index| {
            let angle = core::f64::consts::TAU * f64::from(index) / f64::from(count);
            let (sin, cos) = libm::sincos(angle);
            Point::new(centre.x + radii.0 * cos, centre.y + radii.1 * sin)
        })
        .collect()
}

/// Resolves omitted rectangle radii from the other axis.
fn rectangle_radii(element: &Element) -> (f64, f64) {
    let radius = |name| {
        element
            .get(name)
            .map(|value| value.parse::<f64>().unwrap_or(0.0))
    };
    let horizontal = radius("rx");
    let vertical = radius("ry");
    (
        horizontal.or(vertical).unwrap_or(0.0),
        vertical.or(horizontal).unwrap_or(0.0),
    )
}

/// Builds the rectangle outline with independently clamped elliptical corner radii.
fn rectangle_segments(element: &Element) -> Vec<Segment> {
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let (horizontal, vertical) = rectangle_radii(element);
    let (width, height) = (number("width"), number("height"));
    let (x, y) = (number("x"), number("y"));
    let horizontal = libm::fminimum_num(libm::fmaximum_num(horizontal, 0.0), width / 2.0);
    let vertical = libm::fminimum_num(libm::fmaximum_num(vertical, 0.0), height / 2.0);
    path::rectangle(Point::new(x, y), (width, height), (horizontal, vertical))
}

/// The named groups of a drawing as [`collect_groups`] finds them, and the kinds and names seen.
struct Groups<'g> {
    parts: &'g mut Vec<Part>,
    states: &'g mut Vec<String>,
    reads: &'g mut Vec<String>,
    seen: &'g mut BTreeSet<(&'static str, String)>,
}

fn collect_groups(
    element: &Element,
    transform: Affine,
    within: Option<&str>,
    anchors: &BTreeMap<String, Point>,
    found: &mut Groups<'_>,
) -> Result<(), AssetError> {
    for child in element.elements() {
        let mut child_within = within;
        let child_transform = transform.then(&local_transform(child));
        if let Some(id) = child.id() {
            if let Some(name) = id.strip_prefix("part-") {
                if !found.seen.insert(("part", name.to_owned())) {
                    return Err(AssetError::Duplicate {
                        kind: "part",
                        name: name.to_owned(),
                    });
                }
                if transform.inverse().is_none() {
                    return Err(AssetError::FlattenedPart(name.to_owned()));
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
                    Some(end) => libm::atan2(end.y - pivot.y, end.x - pivot.x).to_degrees(),
                    None => 0.0,
                };
                found.parts.push(Part {
                    name: name.to_owned(),
                    bounds,
                    pivot,
                    axis,
                    anchors: Vec::new(),
                    within: within.map(str::to_owned),
                    spine: None,
                    closure: None,
                    frame: transform,
                });
                child_within = Some(name);
            } else if let Some(name) = id.strip_prefix("state-") {
                if !found.seen.insert(("state", name.to_owned())) {
                    return Err(AssetError::Duplicate {
                        kind: "state",
                        name: name.to_owned(),
                    });
                }
                found.states.push(name.to_owned());
            } else if let Some(name) = id.strip_prefix("read-") {
                if !found.seen.insert(("read", name.to_owned())) {
                    return Err(AssetError::Duplicate {
                        kind: "read",
                        name: name.to_owned(),
                    });
                }
                found.reads.push(name.to_owned());
            }
        }
        collect_groups(child, child_transform, child_within, anchors, found)?;
    }
    Ok(())
}

/// Approximate bounds of an element subtree in the coordinates `transform` maps to.
#[must_use]
pub fn bounds(element: &Element, transform: Affine) -> Option<Rect> {
    let mut reach: Option<Rect> = None;
    visit_outline(element, transform, &mut |point| {
        let at = Rect::new(point.x, point.y, 0.0, 0.0);
        reach = Some(reach.map_or(at, |reach| reach.union(&at)));
    });
    reach
}

/// Approximate outline points of an element subtree in the coordinates `transform` maps to.
pub(crate) fn outline_points(element: &Element, transform: Affine) -> Vec<Point> {
    let mut points = Vec::new();
    visit_outline(element, transform, &mut |point| points.push(point));
    points
}

/// Calls `visit` with every point of the approximate outline of an element subtree, in the
/// coordinates `transform` maps to.
fn visit_outline(element: &Element, transform: Affine, visit: &mut impl FnMut(Point)) {
    if skips_geometry(element) {
        return;
    }
    let transform = transform.then(&local_transform(element));
    for point in outline(element, None, 0.025 / transform.stretch(), false).points {
        visit(transform.apply(point));
    }
    for child in element.elements() {
        visit_outline(child, transform, visit);
    }
}

pub(crate) fn skips_geometry(element: &Element) -> bool {
    matches!(
        element.name.as_str(),
        "defs"
            | "clipPath"
            | "mask"
            | "pattern"
            | "linearGradient"
            | "radialGradient"
            | "symbol"
            | "marker"
    )
}

pub(crate) fn stroke_width(value: &str) -> Option<f64> {
    value
        .trim()
        .strip_suffix("px")
        .unwrap_or(value.trim())
        .trim()
        .parse()
        .ok()
}

fn styled<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    element.get("style").and_then(|style| {
        style
            .split(';')
            .filter_map(|declaration| declaration.split_once(':'))
            .filter(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim())
            .next_back()
    })
}

pub(crate) fn property<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    styled(element, name)
        .or_else(|| element.get(name))
        .filter(|value| *value != "inherit")
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "SVG paint properties inherit independently"
)]
#[derive(Clone, Copy)]
pub(crate) struct Paint {
    pub(crate) fill: bool,
    pub(crate) stroke: bool,
    pub(crate) width: f64,
    pub(crate) visible: bool,
    miter: bool,
    square: bool,
    miter_limit: f64,
    /// Opacity of the paint of the inside, from 0 to 1.
    pub(crate) fill_opacity: f64,
    /// Opacity of the paint of the outline, from 0 to 1.
    pub(crate) stroke_opacity: f64,
}

impl Paint {
    pub(crate) const INITIAL: Self = Self {
        fill: true,
        stroke: false,
        width: 1.0,
        visible: true,
        miter: true,
        square: false,
        miter_limit: 4.0,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
    };

    pub(crate) fn inherited(self, element: &Element) -> Self {
        let property = |name| property(element, name);
        let width = element.get("stroke-width").and_then(stroke_width);
        let opacity = |name, around: f64| {
            property(name)
                .and_then(|value| value.parse::<f64>().ok())
                .map_or(around, |value| value.clamp(0.0, 1.0))
        };
        Self {
            fill: property("fill").map_or(self.fill, |value| value != "none"),
            stroke: property("stroke").map_or(self.stroke, |value| value != "none"),
            width: width.unwrap_or(self.width),
            visible: property("visibility").map_or(self.visible, |value| value == "visible"),
            fill_opacity: opacity("fill-opacity", self.fill_opacity),
            stroke_opacity: opacity("stroke-opacity", self.stroke_opacity),
            miter: property("stroke-linejoin").map_or(self.miter, |value| value == "miter"),
            square: property("stroke-linecap").map_or(self.square, |value| value == "square"),
            miter_limit: property("stroke-miterlimit")
                .and_then(|value| value.parse().ok())
                .unwrap_or(self.miter_limit),
        }
    }
}

fn painted_hulls(root: &Element, view_box: Rect) -> Vec<PaintedHull> {
    let mut references = BTreeMap::new();
    clip_sources(root, Paint::INITIAL, &mut references);
    let painter = Painter {
        view_box,
        references,
    };
    let mut groups = Vec::new();
    painter.collect(
        root,
        Around {
            transform: Affine::default(),
            part: None,
            shows: Shows::Always,
            paint: Paint::INITIAL,
            clips: &[],
        },
        &mut groups,
    );
    hull_each(&mut groups);
    groups
}

/// Every `clipPath` and `mask` below `element` by id, with the paint its content inherits.
fn clip_sources<'e>(
    element: &'e Element,
    paint: Paint,
    found: &mut BTreeMap<&'e str, (&'e Element, Paint)>,
) {
    let paint = paint.inherited(element);
    if matches!(element.name.as_str(), "clipPath" | "mask")
        && let Some(id) = element.id()
    {
        found.insert(id, (element, paint));
    }
    for child in element.elements() {
        clip_sources(child, paint, found);
    }
}

fn hull_each(groups: &mut [PaintedHull]) {
    for group in groups {
        convex_hull(&mut group.points);
    }
}

/// What an element takes from the groups around it while painted outlines are collected.
#[derive(Clone, Copy)]
struct Around<'a> {
    /// Map from the element's parent units to asset units.
    transform: Affine,
    part: Option<&'a str>,
    shows: Shows<'a>,
    paint: Paint,
    clips: &'a [Arc<[PaintedHull]>],
}

/// Collects painted outlines of an asset whose `clip-path` and `mask` references it resolves.
struct Painter<'e> {
    view_box: Rect,
    references: BTreeMap<&'e str, (&'e Element, Paint)>,
}

impl Painter<'_> {
    fn collect(&self, element: &Element, around: Around<'_>, groups: &mut Vec<PaintedHull>) {
        if skips_geometry(element) || property(element, "display") == Some("none") {
            return;
        }
        let shows = around.shows.within(element);
        if shows == Shows::Never {
            return;
        }
        let transform = around.transform.then(&local_transform(element));
        let part = element
            .id()
            .and_then(|name| name.strip_prefix("part-"))
            .or(around.part);
        let drawn_in = (part, shows.state());
        let paint = around.paint.inherited(element);
        let own: Vec<Arc<[PaintedHull]>> = ["clip-path", "mask"]
            .into_iter()
            .filter_map(|name| self.clip(element, name, transform, part))
            .collect();
        let clips: Cow<'_, [Arc<[PaintedHull]>]> = if own.is_empty() {
            Cow::Borrowed(around.clips)
        } else {
            Cow::Owned(around.clips.iter().cloned().chain(own).collect())
        };
        if paint.visible
            && (paint.stroke
                || (paint.fill && element.name != "line")
                || matches!(element.name.as_str(), "use" | "text"))
        {
            let fallback = element.name == "use";
            let scale = transform.stretch();
            let outline = outline(
                element,
                Some(self.view_box),
                0.025 / scale,
                paint.stroke && !fallback && (paint.miter || paint.square),
            );
            let stroke = if paint.stroke && !fallback {
                Ellipse::circle(libm::fmaximum_num(paint.width, 0.0) / 2.0).mapped(transform)
            } else {
                Ellipse::POINT
            };
            let mapping = if fallback {
                Affine::default()
            } else {
                transform
            };
            add_hull(
                groups,
                drawn_in,
                stroke,
                None,
                &clips,
                outline.points.into_iter().map(|point| mapping.apply(point)),
            );
            if paint.stroke && !fallback {
                for path in outline.strokes {
                    for (origin, points) in path.extents(paint) {
                        add_hull(
                            groups,
                            drawn_in,
                            Ellipse::POINT,
                            Some(transform.apply(origin)),
                            &clips,
                            points.into_iter().map(|point| transform.apply(point)),
                        );
                    }
                }
            }
        }
        let around = Around {
            transform,
            part,
            shows,
            paint,
            clips: &clips,
        };
        for child in element.elements() {
            self.collect(child, around, groups);
        }
    }

    /// Hulls bounding what the `clip-path` or `mask` named by property `name` of `element` lets
    /// show, absent when it names no element of that kind. `transform` maps the element's units
    /// to asset units.
    fn clip(
        &self,
        element: &Element,
        name: &str,
        transform: Affine,
        part: Option<&str>,
    ) -> Option<Arc<[PaintedHull]>> {
        let id = crate::xml::leading_local_url(property(element, name)?)?;
        let &(source, paint) = self.references.get(id)?;
        let (kind, units) = if name == "mask" {
            ("mask", "maskContentUnits")
        } else {
            ("clipPath", "clipPathUnits")
        };
        if source.name != kind {
            return None;
        }
        let mut transform = transform;
        if source.get(units) == Some("objectBoundingBox") {
            let bounds = local_transform(element)
                .inverse()
                .and_then(|inverse| bounds(element, inverse))?;
            transform = transform.then(&Affine::from_matrix([
                bounds.width,
                0.0,
                0.0,
                bounds.height,
                bounds.x,
                bounds.y,
            ]));
        }
        let mut groups = Vec::new();
        if kind == "mask" {
            let around = Around {
                transform,
                part,
                shows: Shows::Always,
                paint,
                clips: &[],
            };
            for child in source.elements() {
                self.collect(child, around, &mut groups);
            }
        } else {
            let transform = transform.then(&local_transform(source));
            let mut points = Vec::new();
            for child in source.elements() {
                shape_points(child, transform, self.view_box, &mut points);
            }
            add_hull(&mut groups, (part, None), Ellipse::POINT, None, &[], points);
        }
        hull_each(&mut groups);
        Some(groups.into())
    }
}

/// Outline points of shape `element`, paint ignored, mapped into asset units by `transform`, a
/// `use` standing for the whole asset `view_box`.
fn shape_points(element: &Element, transform: Affine, view_box: Rect, points: &mut Vec<Point>) {
    if property(element, "display") == Some("none") {
        return;
    }
    let transform = transform.then(&local_transform(element));
    let mapping = if element.name == "use" {
        Affine::default()
    } else {
        transform
    };
    let outline = outline(element, Some(view_box), 0.025 / transform.stretch(), false);
    points.extend(outline.points.into_iter().map(|point| mapping.apply(point)));
}

/// Outline in asset units of an asset's `inside` shape, paint ignored.
pub(crate) fn shape_outline(shape: &Element, view_box: Rect) -> Vec<Point> {
    let mut points = Vec::new();
    shape_points(shape, Affine::default(), view_box, &mut points);
    points
}

/// Convex hull in asset units of an asset's `inside` shape, paint ignored.
pub(crate) fn shape_hull(shape: &Element, view_box: Rect) -> Vec<Point> {
    let mut points = shape_outline(shape, view_box);
    convex_hull(&mut points);
    points
}

/// Adds `points` to the hull of `groups` drawn in the same part and state with the same stroke and
/// clips, or to a new one.
fn add_hull(
    groups: &mut Vec<PaintedHull>,
    (part, state): (Option<&str>, Option<&str>),
    stroke: Ellipse,
    stroke_origin: Option<Point>,
    clips: &[Arc<[PaintedHull]>],
    points: impl IntoIterator<Item = Point>,
) {
    let mut points = points.into_iter().peekable();
    if points.peek().is_none() {
        return;
    }
    let index = groups
        .iter()
        .position(|group| {
            group.part.as_deref() == part
                && group.state.as_deref() == state
                && group.stroke == stroke
                && group.stroke_origin == stroke_origin
                && group.clips.len() == clips.len()
                && group
                    .clips
                    .iter()
                    .zip(clips)
                    .all(|(held, wanted)| Arc::ptr_eq(held, wanted))
        })
        .unwrap_or_else(|| {
            groups.push(PaintedHull {
                part: part.map(str::to_owned),
                state: state.map(str::to_owned),
                points: Vec::new(),
                stroke,
                stroke_origin,
                clips: clips.to_vec(),
            });
            groups.len() - 1
        });
    groups[index].points.extend(points);
}

#[derive(Default)]
struct Outline {
    points: Vec<Point>,
    strokes: Vec<StrokePath>,
}

#[derive(Default)]
struct StrokePath {
    segments: Vec<StrokeSegment>,
    closed: bool,
}

struct StrokeSegment {
    start: Point,
    end: Point,
    first: Point,
    last: Point,
}

fn direction(start: Point, end: Point) -> Point {
    let horizontal = end.x - start.x;
    let vertical = end.y - start.y;
    let length = libm::hypot(horizontal, vertical);
    if length == 0.0 {
        Point::default()
    } else {
        Point::new(horizontal / length, vertical / length)
    }
}

impl StrokeSegment {
    fn line(start: Point, end: Point) -> Self {
        let tangent = direction(start, end);
        Self {
            start,
            end,
            first: tangent,
            last: tangent,
        }
    }
}

impl StrokePath {
    fn extents(&self, paint: Paint) -> Vec<(Point, Vec<Point>)> {
        let mut extents = Vec::new();
        let radius = libm::fmaximum_num(paint.width, 0.0) / 2.0;
        if paint.miter {
            let count = self.segments.len();
            for index in 0..count {
                if index + 1 == count && !self.closed {
                    break;
                }
                let incoming = &self.segments[index];
                let outgoing = &self.segments[(index + 1) % count];
                let first = incoming.last;
                let second = outgoing.first;
                let cross = first.x * second.y - first.y * second.x;
                let denominator = 1.0 + first.x * second.x + first.y * second.y;
                let ratio = (2.0 / libm::fmaximum_num(denominator, 0.0)).sqrt();
                if ratio > paint.miter_limit {
                    continue;
                }
                let side = -cross.signum();
                let origin = incoming.end;
                let tip = Point::new(
                    origin.x - side * radius * (first.y + second.y) / denominator,
                    origin.y + side * radius * (first.x + second.x) / denominator,
                );
                extents.push((origin, vec![tip]));
            }
        }
        if paint.square
            && !self.closed
            && let (Some(first), Some(last)) = (self.segments.first(), self.segments.last())
        {
            extents.push(square_cap(first.start, first.first, -radius));
            extents.push(square_cap(last.end, last.last, radius));
        }
        extents
    }
}

fn square_cap(origin: Point, tangent: Point, radius: f64) -> (Point, Vec<Point>) {
    (
        origin,
        [-1.0, 1.0]
            .into_iter()
            .map(|side| {
                Point::new(
                    origin.x + radius * (tangent.x - side * tangent.y),
                    origin.y + radius * (tangent.y + side * tangent.x),
                )
            })
            .collect(),
    )
}

fn outline(element: &Element, view_box: Option<Rect>, tolerance: f64, stroke: bool) -> Outline {
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let points: Vec<Point> = match element.name.as_str() {
        "rect" if matches!(rectangle_radii(element), (horizontal, vertical) if horizontal > 0.0 && vertical > 0.0) =>
        {
            return sampled(rectangle_segments(element), tolerance, stroke);
        }
        "rect" | "image" => Rect::new(number("x"), number("y"), number("width"), number("height"))
            .corners()
            .to_vec(),
        "use" if view_box.is_some() || element.get("width").is_some() => view_box
            .unwrap_or_else(|| Rect::new(0.0, 0.0, number("width"), number("height")))
            .corners()
            .to_vec(),
        "circle" | "ellipse" => {
            let (radius_x, radius_y) = ellipse_radii(element);
            let count = ellipse_samples(libm::fmaximum_num(radius_x, radius_y), tolerance);
            if count > SAMPLE_BUDGET {
                return Outline {
                    points: Rect::new(
                        number("cx") - radius_x,
                        number("cy") - radius_y,
                        2.0 * radius_x,
                        2.0 * radius_y,
                    )
                    .corners()
                    .to_vec(),
                    strokes: Vec::new(),
                };
            }
            ellipse_points(
                Point::new(number("cx"), number("cy")),
                (radius_x, radius_y),
                count,
            )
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
        "path" => {
            return element
                .get("d")
                .map(|data| sampled(path::segments(data), tolerance, stroke))
                .unwrap_or_default();
        }
        "text" => text_box(element).corners().to_vec(),
        _ => Vec::new(),
    };
    let closed = matches!(element.name.as_str(), "rect" | "polygon");
    let strokes = if stroke
        && matches!(
            element.name.as_str(),
            "rect" | "polygon" | "polyline" | "line"
        ) {
        let mut segments: Vec<_> = points
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .map(|pair| StrokeSegment::line(pair[0], pair[1]))
            .collect();
        if closed
            && let (Some(first), Some(last)) = (points.first(), points.last())
            && first != last
        {
            segments.push(StrokeSegment::line(*last, *first));
        }
        vec![StrokePath { segments, closed }]
    } else {
        Vec::new()
    };
    Outline { points, strokes }
}

fn text_box(element: &Element) -> Rect {
    let number = |name| {
        element
            .get(name)
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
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
}

/// Samples path segments within the geometry budget.
fn sampled(segments: impl IntoIterator<Item = Segment>, tolerance: f64, stroke: bool) -> Outline {
    let mut outline = Outline::default();
    let mut path = StrokePath::default();
    let mut current = Point::default();
    let mut start = current;
    let mut remaining = SAMPLE_BUDGET;
    for segment in segments {
        match segment {
            Segment::Move(to) => {
                if !path.segments.is_empty() {
                    outline.strokes.push(std::mem::take(&mut path));
                }
                current = to;
                start = current;
                outline.points.push(current);
            }
            Segment::Line(to) => {
                if stroke && current != to {
                    path.segments.push(StrokeSegment::line(current, to));
                }
                current = to;
                outline.points.push(current);
            }
            Segment::Cubic(first, second, end) => {
                if stroke {
                    path.segments
                        .push(curve_segment(current, first, second, end));
                }
                bounded_cubic(
                    current,
                    first,
                    second,
                    end,
                    tolerance,
                    &mut remaining,
                    &mut outline.points,
                );
                current = end;
            }
            Segment::Close => {
                if stroke {
                    if current != start {
                        path.segments.push(StrokeSegment::line(current, start));
                    }
                    path.closed = true;
                    outline.strokes.push(std::mem::take(&mut path));
                }
                current = start;
            }
        }
    }
    if !path.segments.is_empty() {
        outline.strokes.push(path);
    }
    outline
}

fn curve_segment(start: Point, first: Point, second: Point, end: Point) -> StrokeSegment {
    let initial = [first, second, end]
        .into_iter()
        .find(|point| *point != start)
        .unwrap_or(start);
    let final_control = [second, first, start]
        .into_iter()
        .find(|point| *point != end)
        .unwrap_or(end);
    StrokeSegment {
        start,
        end,
        first: direction(start, initial),
        last: direction(final_control, end),
    }
}

/// Samples a cubic or retains its control polygon when the budget is exhausted.
fn bounded_cubic(
    start: Point,
    first: Point,
    second: Point,
    end: Point,
    tolerance: f64,
    remaining: &mut u32,
    points: &mut Vec<Point>,
) {
    let count = cubic_samples(start, first, second, end, tolerance);
    if let Some(left) = remaining.checked_sub(count) {
        *remaining = left;
        sample_cubic(start, first, second, end, count, points);
    } else {
        points.extend([first, second, end]);
    }
}

/// Pushes `count` evenly spaced points of a cubic, its start excluded.
fn sample_cubic(
    start: Point,
    first: Point,
    second: Point,
    end: Point,
    count: u32,
    points: &mut Vec<Point>,
) {
    for index in 1..=count {
        let fraction = f64::from(index) / f64::from(count);
        let remaining = 1.0 - fraction;
        let (before, after) = (remaining * remaining, fraction * fraction);
        points.push(Point::new(
            before * remaining * start.x
                + 3.0 * before * fraction * first.x
                + 3.0 * remaining * after * second.x
                + after * fraction * end.x,
            before * remaining * start.y
                + 3.0 * before * fraction * first.y
                + 3.0 * remaining * after * second.y
                + after * fraction * end.y,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_covers_a_part_is_told_with_the_state_it_shows_in() {
        let root = Element::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" fill="role:ink"><g id="part-liquid"><rect width="1" height="1"/></g>
<rect width="2" height="2"/><g id="state-full"><rect width="3" height="3"/>
<g id="state-empty"><rect width="4" height="4"/></g></g></svg>"#,
        )
        .unwrap();
        let covers = covering_outlines(&root, "liquid", Rect::new(0.0, 0.0, 9.0, 9.0));
        let states: Vec<_> = covers.iter().map(|(state, _)| state.as_deref()).collect();
        assert_eq!(states, [None, Some("full")]);
    }

    #[test]
    fn rounded_rectangles_have_rounded_collision_outlines() {
        for attributes in [
            vec![("rx", "10")],
            vec![("ry", "10")],
            vec![("rx", "20"), ("ry", "10")],
        ] {
            let mut shape = Element::new("rect")
                .with("width", "80")
                .with("height", "40");
            for (name, value) in attributes {
                shape.set(name, value);
            }
            let outline = outline(&shape, None, 0.025, true);
            assert!(!outline.points.contains(&Point::new(0.0, 0.0)));
            assert!(outline.points.iter().all(|point| point.x + point.y > 2.0));
            assert!(outline.strokes[0].closed);
            assert_eq!(
                Rect::from_points(outline.points.iter().copied()),
                Some(Rect::new(0.0, 0.0, 80.0, 40.0))
            );
        }
    }

    #[test]
    fn rounded_rectangle_radii_are_clamped_independently() {
        for (horizontal, vertical, expected) in [
            ("20", "10", Point::new(20.0, 0.0)),
            ("60", "60", Point::new(40.0, 0.0)),
            ("0", "10", Point::new(0.0, 0.0)),
        ] {
            let shape = Element::new("rect")
                .with("width", "80")
                .with("height", "40")
                .with("rx", horizontal)
                .with("ry", vertical);
            for points in [
                outline(&shape, None, 0.025, false).points,
                shape_runs(&shape, 0.025).remove(0).0,
            ] {
                assert!(
                    points
                        .iter()
                        .any(
                            |point| libm::hypot(point.x - expected.x, point.y - expected.y) < 1e-10
                        ),
                    "{horizontal} {vertical} {points:?}"
                );
            }
        }
    }

    #[test]
    fn a_circle_or_an_ellipse_without_radius_draws_no_run() {
        for shape in [
            Element::new("circle").with("cx", "4").with("r", "0"),
            Element::new("ellipse").with("rx", "0").with("ry", "0"),
        ] {
            assert_eq!(shape_runs(&shape, 0.025), Vec::new());
        }
    }

    #[test]
    fn drawn_shape_sampling_keeps_a_conservative_bounded_outline() {
        for (shape, bounds) in [
            (
                Element::new("circle").with("r", "1e20"),
                Rect::new(-1e20, -1e20, 2e20, 2e20),
            ),
            (
                Element::new("path").with("d", "M0 0C0 1e9 1e9 1e9 1e9 0"),
                Rect::new(0.0, 0.0, 1e9, 1e9),
            ),
        ] {
            let started = std::time::Instant::now();
            let runs = shape_runs(&shape, 0.05);
            assert!(started.elapsed() < std::time::Duration::from_secs(2));
            assert_eq!(runs[0].0.len(), 4);
            assert_eq!(Rect::from_points(runs[0].0.iter().copied()), Some(bounds));
        }
    }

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

    #[test]
    fn parts_their_groups_flatten_are_rejected() {
        let text = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><g transform="scale(1 0)"><g id="part-a"><rect width="1" height="1"/></g></g></svg>"#;
        assert_eq!(
            SvgAsset::parse(text),
            Err(AssetError::FlattenedPart("a".into()))
        );
    }
}
