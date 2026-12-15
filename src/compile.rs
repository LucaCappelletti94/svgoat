//! Turns a [`Timeline`] into an animated SVG with CSS `@keyframes`, or into a static frame.

mod connect;
mod minimize;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::font::{self, Font};
use crate::geom::{Affine, Point};
use crate::time::{Easing, fmt_num};
use crate::timeline::{Channel, Pose, Prop, Strokes, Timeline, Track, path_data, written_path};
use crate::xml::{Element, Node, Svg};
use connect::Placing;
use minimize::{Precision, kept, number};

/// Class of caption groups, which [`RenderCtx::captions`] can drop.
pub const CAPTION_CLASS: &str = "svgoat-caption";

/// How many times an animated SVG plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// Once, then hold the last frame.
    Once,
    /// Forever.
    Infinite,
}

/// Rendering options.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderCtx {
    /// Iteration count.
    pub repeat: Repeat,
    /// Time in seconds of the static frame shown with `prefers-reduced-motion` or no CSS animation; `None` is the end.
    pub poster: Option<f64>,
    /// Whether captions are drawn.
    pub captions: bool,
    /// Keyframes per second where curves must be sampled.
    pub sample_rate: f64,
    /// `width` and `height` attributes of the root; `None` lets the page size it.
    pub size: Option<(f64, f64)>,
    /// Start of every id, keyframe and class name, so renders inlined in one page never share a name.
    /// [`crate::Scene::render`] appends the scene id to it.
    pub prefix: String,
    /// Farthest, in the units of an element's parent, the animation may draw a point lying within
    /// one view-box diagonal of the element's pivot from where the keyframes sampled at
    /// [`Self::sample_rate`] draw it, an opacity, drawn fraction or stroke factor straying at most
    /// 1/256. Keyframes a browser draws within it by interpolating their neighbours are left out,
    /// and numbers carry no more decimals than it needs. Zero keeps every sampled keyframe and
    /// writes four decimals.
    pub tolerance: f64,
    /// Faces embedded for the text naming their family, each cut to the characters of the text
    /// elements drawing with it.
    pub fonts: Vec<Font>,
}

impl Default for RenderCtx {
    fn default() -> Self {
        Self {
            repeat: Repeat::Infinite,
            poster: None,
            captions: true,
            sample_rate: 30.0,
            size: None,
            prefix: String::from("svgoat-"),
            tolerance: 0.05,
            fonts: Vec::new(),
        }
    }
}

/// `matrix()` of `track.to_parent` with its numbers joined by `separator`, absent when the pose
/// units are the parent units.
fn to_parent(track: &Track, separator: &str) -> Option<String> {
    (track.to_parent != Affine::default()).then(|| {
        format!(
            "matrix({})",
            track.to_parent.matrix().map(fmt_num).join(separator)
        )
    })
}

fn transform_svg(pose: &Pose, track: &Track) -> Option<String> {
    let to_parent = to_parent(track, " ");
    if pose.is_identity_transform() {
        return to_parent;
    }
    let mut out = to_parent.map_or_else(String::new, |matrix| matrix + " ");
    let pivot = track.pivot;
    let _ = write!(
        out,
        "translate({} {})",
        fmt_num(pose.translate_x + pivot.x),
        fmt_num(pose.translate_y + pivot.y)
    );
    if pose.rotate.abs() > 1e-6 {
        let _ = write!(out, " rotate({})", fmt_num(pose.rotate));
    }
    if pose.skew_x.abs() > 1e-6 {
        let _ = write!(out, " skewX({})", fmt_num(pose.skew_x));
    }
    if (pose.scale_x - 1.0).abs() > 1e-6 || (pose.scale_y - 1.0).abs() > 1e-6 {
        let scale = format!("scale({} {})", fmt_num(pose.scale_x), fmt_num(pose.scale_y));
        if track.axis.abs() > 1e-6 {
            let axis = fmt_num(track.axis);
            let reverse_axis = fmt_num(-track.axis);
            let _ = write!(out, " rotate({axis}) {scale} rotate({reverse_axis})");
        } else {
            let _ = write!(out, " {scale}");
        }
    }
    let _ = write!(
        out,
        " translate({} {})",
        fmt_num(-pivot.x),
        fmt_num(-pivot.y)
    );
    Some(out)
}

/// CSS `transform` of `track`, reading each part in `animated` from the custom property named with
/// it and writing every other part at its value in `still`.
fn transform_css(
    track: &Track,
    still: &Pose,
    animated: &[(Prop, String)],
    precision: &Precision,
) -> String {
    let name = |prop: Prop| {
        animated
            .iter()
            .find(|(part, _)| *part == prop)
            .map(|(_, name)| name)
    };
    let value = |prop: Prop| css_value(prop, written(prop, still, track), precision);
    let part = |prop: Prop| name(prop).map_or_else(|| value(prop), |name| format!("var(--{name})"));
    let shown = |prop: Prop, neutral: &str| name(prop).is_some() || value(prop) != neutral;
    let mut out = to_parent(track, ",").map_or_else(String::new, |matrix| matrix + " ");
    let _ = write!(
        out,
        "translate({},{})",
        part(Prop::TranslateX),
        part(Prop::TranslateY)
    );
    if shown(Prop::Rotate, "0deg") {
        let _ = write!(out, " rotate({})", part(Prop::Rotate));
    }
    if shown(Prop::SkewX, "0deg") {
        let _ = write!(out, " skewX({})", part(Prop::SkewX));
    }
    if shown(Prop::ScaleX, "1") || shown(Prop::ScaleY, "1") {
        let scale = format!("scale({},{})", part(Prop::ScaleX), part(Prop::ScaleY));
        if track.axis.abs() > 1e-6 {
            let angle = |value: f64| number(value, precision.angle);
            let _ = write!(
                out,
                " rotate({}deg) {scale} rotate({}deg)",
                angle(track.axis),
                angle(-track.axis)
            );
        } else {
            let _ = write!(out, " {scale}");
        }
    }
    let unpivot = (
        number(-track.pivot.x, precision.length),
        number(-track.pivot.y, precision.length),
    );
    if unpivot.0 != "0" || unpivot.1 != "0" {
        let _ = write!(out, " translate({}px,{}px)", unpivot.0, unpivot.1);
    }
    out
}

/// Whether a track reveals its strokes, so its element carries a dash pattern. A connector needs
/// none because its path data holds only the drawn length.
fn draws(track: &Track) -> bool {
    track.connector.is_none()
        && track
            .channels
            .iter()
            .any(|channel| channel.prop == Prop::Draw)
}

/// Whether a track scales the strokes drawn inside it.
fn scales_strokes(track: &Track) -> bool {
    track
        .channels
        .iter()
        .any(|channel| channel.prop == Prop::Stroke)
}

/// Adds `class` to an element's classes.
fn add_class(element: &mut Element, class: &str) {
    let classes = match element.get("class") {
        Some(existing) => format!("{existing} {class}"),
        None => class.to_owned(),
    };
    element.set("class", classes);
}

/// Sets the `d` of an element whose track draws a connector to its shape at `time`, returning the
/// connector placed in the tree.
fn connector_attribute<'t>(
    element: &mut Element,
    (id, track): (&str, &'t Track),
    placing: Option<&Placing<'t>>,
    time: f64,
) -> Option<connect::Joined<'t>> {
    let placing = placing?;
    let joined = placing.join(id, track)?;
    if let Some(curves) = joined.curves(placing, time) {
        element.set("d", curves.data());
    }
    Some(joined)
}

/// Puts after every element of `moving` in `content`, whose ids carry `prefix`, a copy holding its
/// static attributes and no id or animation, and adds to `css` the rules showing the copies in
/// place of the elements under reduced motion.
fn add_stills(content: &mut Element, moving: &BTreeSet<&str>, prefix: &str, css: &mut String) {
    let still = format!("{prefix}r");
    insert_stills(content, moving, prefix, &still);
    let _ = write!(
        css,
        ".{still}{{display:none}}@media (prefers-reduced-motion:reduce){{.{prefix}m{{display:none}}.{still}{{display:inline}}}}"
    );
}

fn insert_stills(element: &mut Element, moving: &BTreeSet<&str>, prefix: &str, still: &str) {
    let mut index = 0;
    while index < element.children.len() {
        if let Node::Element(child) = &mut element.children[index] {
            if child
                .id()
                .and_then(|id| id.strip_prefix(prefix))
                .is_some_and(|id| moving.contains(id))
            {
                let mut copy = Element::new(child.name.as_str());
                copy.attrs = child
                    .attrs
                    .iter()
                    .filter(|(key, _)| key != "id" && key != "class")
                    .cloned()
                    .collect();
                copy.set("class", still);
                element.children.insert(index + 1, Node::Element(copy));
                index += 2;
                continue;
            }
            insert_stills(child, moving, prefix, still);
        }
        index += 1;
    }
}

/// Adds `declaration` to an element's inline style.
fn add_style(element: &mut Element, declaration: &str) {
    let style = match element.get("style") {
        Some(existing) => format!("{existing};{declaration}"),
        None => declaration.to_owned(),
    };
    element.set("style", style);
}

/// Factor by which a track scales the strokes drawn inside its element.
struct StrokeFactor {
    /// Factor at the frame the static attributes hold.
    value: f64,
    /// Custom property the keyframes of the track animate the factor on, when it moves.
    property: Option<String>,
}

/// What an element's track does to the strokes drawn inside it.
struct Stroking {
    /// Which factors around it they take.
    strokes: Strokes,
    /// Its own factor, when it has one.
    factor: Option<StrokeFactor>,
    /// Whether it reveals its strokes, so the dash patterns inside it measure each shape as one
    /// unit long.
    reveals: bool,
}

impl Stroking {
    /// The stroking of `track`, its factor `factor` when it scales strokes, or `None` when it
    /// leaves them alone.
    fn of(track: &Track, factor: impl FnOnce() -> StrokeFactor) -> Option<Self> {
        let factor = scales_strokes(track).then(factor);
        let reveals = draws(track);
        (factor.is_some() || reveals || track.strokes != Strokes::Inherited).then_some(Self {
            strokes: track.strokes,
            factor,
            reveals,
        })
    }
}

/// Product of stroke factors, `poster` of all of them and `fixed` of the still ones.
#[derive(Clone, Copy)]
struct Product {
    poster: f64,
    fixed: f64,
}

impl Product {
    const ONE: Self = Self {
        poster: 1.0,
        fixed: 1.0,
    };

    fn times(self, factor: &StrokeFactor) -> Self {
        Self {
            poster: self.poster * factor.value,
            fixed: if factor.property.is_some() {
                self.fixed
            } else {
                self.fixed * factor.value
            },
        }
    }
}

/// Stroke factors met above an element, `around` all of them and `taken` those its strokes take,
/// whose custom properties start at `from`, and whether an element above reveals its strokes.
#[derive(Clone, Copy)]
struct Met {
    around: Product,
    taken: Product,
    from: usize,
    revealed: bool,
}

impl Met {
    const NONE: Self = Self {
        around: Product::ONE,
        taken: Product::ONE,
        from: 0,
        revealed: false,
    };
}

/// Multiplies every `stroke-width` from `element` down, and every dash pattern and dash offset
/// measured in its units, by the factors of the elements around it that its strokes take, as
/// `stroking` keys them by id. `met` holds the factors met above, while `properties` holds the
/// custom property of each moving one, which drives the lengths from an inline style.
fn scale_strokes<'factors>(
    element: &mut Element,
    stroking: &'factors BTreeMap<&str, Stroking>,
    mut met: Met,
    properties: &mut Vec<&'factors str>,
    prefix: &str,
) {
    let depth = properties.len();
    if let Some(stroking) = element
        .id()
        .and_then(|id| id.strip_prefix(prefix))
        .and_then(|id| stroking.get(id))
    {
        match stroking.strokes {
            Strokes::Inherited => {}
            Strokes::Kept => {
                met.taken = met.around;
                met.from = 0;
            }
            Strokes::Sized => {
                met.taken = Product::ONE;
                met.from = depth;
            }
        }
        if let Some(factor) = &stroking.factor {
            met.around = met.around.times(factor);
            met.taken = met.taken.times(factor);
            if let Some(property) = &factor.property {
                add_style(element, &format!("{property}:{}", fmt_num(factor.value)));
                properties.push(property);
            }
        }
        met.revealed |= stroking.reveals;
    }
    let taken = &properties[met.from..];
    scale_lengths(element, "stroke-width", met.taken, taken);
    if !met.revealed && element.get("pathLength").is_none() {
        scale_lengths(element, "stroke-dasharray", met.taken, taken);
        scale_lengths(element, "stroke-dashoffset", met.taken, taken);
    }
    for child in element.elements_mut() {
        scale_strokes(child, stroking, met, properties, prefix);
    }
    properties.truncate(depth);
}

/// Multiplies each length attribute `name` of `element` lists by `taken`, and by the custom
/// properties `properties` in an inline style when any factor it takes moves.
fn scale_lengths(element: &mut Element, name: &str, taken: Product, properties: &[&str]) {
    let Some(value) = element.get(name) else {
        return;
    };
    let lengths = || {
        value
            .split(|character: char| character == ',' || character.is_ascii_whitespace())
            .filter(|length| !length.is_empty())
            .map(crate::asset::stroke_width)
    };
    let mut scaled = String::new();
    for length in lengths() {
        let Some(length) = length else {
            return;
        };
        if !scaled.is_empty() {
            scaled.push(' ');
        }
        scaled.push_str(&fmt_num(length * taken.poster));
    }
    if scaled.is_empty() {
        return;
    }
    let declaration = (!properties.is_empty()).then(|| {
        let mut declaration = format!("{name}:");
        for (index, length) in lengths().flatten().enumerate() {
            if index > 0 {
                declaration.push(' ');
            }
            declaration.push_str("calc(");
            for property in properties {
                let _ = write!(declaration, "var({property}) * ");
            }
            let _ = write!(declaration, "{}px)", fmt_num(length * taken.fixed));
        }
        declaration
    });
    element.set(name, scaled);
    if let Some(declaration) = declaration {
        add_style(element, &declaration);
    }
}

/// Sets the `d` of an element whose track reshapes it to its outline at `time`.
fn outline_attribute(element: &mut Element, track: &Track, time: f64) {
    if let Some(corners) = track.outline_at(time) {
        element.set("d", path_data(&track.contours, &corners));
    }
}

/// Keyframes `name` of the outlines of `track`, one frame at each, straight between them, leaving
/// out those the outlines around them reproduce within `precision`.
fn outline_keyframes(
    name: &str,
    track: &Track,
    duration: f64,
    precision: &Precision,
    css: &mut String,
) {
    let mut outlines: Vec<(f64, Cow<'_, [Point]>)> = Vec::with_capacity(track.outlines.len() + 2);
    outlines.push((0.0, Cow::Owned(track.outline_at(0.0).unwrap_or_default())));
    outlines.extend(
        track
            .outlines
            .iter()
            .filter(|outline| outline.time > 0.0 && outline.time < duration)
            .map(|outline| (outline.time, Cow::Borrowed(outline.corners.as_slice()))),
    );
    outlines.push((
        duration,
        Cow::Owned(track.outline_at(duration).unwrap_or_default()),
    ));
    let kept = kept(
        outlines.len(),
        |_| true,
        |first, index, last| {
            let ((start, from), (time, expected), (end, to)) =
                (&outlines[first], &outlines[index], &outlines[last]);
            let progress = (time - start) / (end - start);
            let drawn = from.iter().zip(to.iter()).map(|(from, to)| {
                Point::new(
                    from.x + (to.x - from.x) * progress,
                    from.y + (to.y - from.y) * progress,
                )
            });
            precision.traces(drawn, expected)
        },
    );
    let written: Vec<(f64, String, &str)> = kept
        .into_iter()
        .map(|index| {
            let (time, corners) = &outlines[index];
            let data = written_path(&track.contours, corners, |value| {
                number(value, precision.length)
            });
            (*time, format!("d:path(\"{data}\")"), "linear")
        })
        .collect();
    write_keyframes(name, &written, duration, css);
}

/// Writes keyframes `name`, each a time, a declaration and the timing function towards the next,
/// leaving out the linear timing every animation already has.
fn write_keyframes(name: &str, frames: &[(f64, String, &str)], duration: f64, css: &mut String) {
    let percents: Vec<f64> = frames
        .iter()
        .map(|(time, ..)| time / duration * 100.0)
        .collect();
    // A browser keeps only the last of two keyframes at one percentage. The decimals grow
    // until every percentage of the block names one keyframe, so a jump an instant wide
    // stays two keyframes.
    let mut decimals = minimize::EXACT;
    while decimals < minimize::PERCENT_DECIMALS
        && percents
            .windows(2)
            .any(|pair| number(pair[0], decimals) == number(pair[1], decimals))
    {
        decimals += 1;
    }
    let _ = write!(css, "@keyframes {name}{{");
    for ((_, declaration, timing), percent) in frames.iter().zip(&percents) {
        let _ = write!(css, "{}%{{{declaration}", number(*percent, decimals));
        if *timing != "linear" {
            let _ = write!(css, ";animation-timing-function:{timing}");
        }
        css.push('}');
    }
    css.push('}');
}

/// Applies a static pose to an element's attributes, leaving its strokes to [`scale_strokes`].
fn pose_attributes(element: &mut Element, pose: &Pose, track: &Track) {
    match transform_svg(pose, track) {
        Some(transform) => element.set("transform", transform),
        None => {
            element.remove("transform");
        }
    }
    if (pose.opacity - 1.0).abs() > 1e-6 {
        element.set("opacity", fmt_num(pose.opacity.clamp(0.0, 1.0)));
    } else {
        element.remove("opacity");
    }
    if draws(track) {
        if pose.draw < 1.0 - 1e-6 {
            element.set(
                "stroke-dashoffset",
                fmt_num(1.0 - pose.draw.clamp(0.0, 1.0)),
            );
        } else {
            element.remove("stroke-dashoffset");
        }
    }
}

/// Gives every shape under a revealing element a unit length and a dash as long as the shape, so
/// the dash offset hides the undrawn fraction.
fn prepare_draw(element: &mut Element) {
    element.set("stroke-dasharray", "1");
    element.walk_mut(&mut |shape| {
        if matches!(
            shape.name.as_str(),
            "path" | "line" | "polyline" | "polygon" | "circle" | "ellipse" | "rect"
        ) {
            shape.set("pathLength", "1");
        }
    });
}

/// Properties each animated on their own, in the order their keyframes are written.
const ANIMATED: [Prop; 9] = [
    Prop::TranslateX,
    Prop::TranslateY,
    Prop::Rotate,
    Prop::SkewX,
    Prop::ScaleX,
    Prop::ScaleY,
    Prop::Opacity,
    Prop::Draw,
    Prop::Stroke,
];

/// Letter ending the name of the keyframes animating `prop`.
fn suffix(prop: Prop) -> char {
    match prop {
        Prop::TranslateX => 'x',
        Prop::TranslateY => 'y',
        Prop::Rotate => 'r',
        Prop::SkewX => 'k',
        Prop::ScaleX => 'w',
        Prop::ScaleY => 'h',
        Prop::Opacity => 'o',
        Prop::Draw => 'd',
        Prop::Stroke => 's',
    }
}

/// Whether `prop` is a part of the transform, animated on a custom property the transform reads.
fn transforms(prop: Prop) -> bool {
    !matches!(prop, Prop::Opacity | Prop::Draw | Prop::Stroke)
}

/// Syntax of the custom property animating `prop`.
fn syntax(prop: Prop) -> &'static str {
    match prop {
        Prop::TranslateX | Prop::TranslateY => "<length>",
        Prop::Rotate | Prop::SkewX => "<angle>",
        _ => "<number>",
    }
}

/// The number the CSS writes for `prop` of `pose`, translations moved to the pivot of `track`
/// and fractions clamped.
fn written(prop: Prop, pose: &Pose, track: &Track) -> f64 {
    match prop {
        Prop::TranslateX => pose.translate_x + track.pivot.x,
        Prop::TranslateY => pose.translate_y + track.pivot.y,
        Prop::Rotate => pose.rotate,
        Prop::SkewX => pose.skew_x,
        Prop::ScaleX => pose.scale_x,
        Prop::ScaleY => pose.scale_y,
        Prop::Opacity => pose.opacity.clamp(0.0, 1.0),
        Prop::Draw => 1.0 - pose.draw.clamp(0.0, 1.0),
        Prop::Stroke => pose.stroke,
    }
}

/// `value` of `prop` as CSS writes it at `precision`.
fn css_value(prop: Prop, value: f64, precision: &Precision) -> String {
    match prop {
        Prop::TranslateX | Prop::TranslateY => format!("{}px", number(value, precision.length)),
        Prop::Rotate | Prop::SkewX => format!("{}deg", number(value, precision.angle)),
        Prop::ScaleX | Prop::ScaleY => number(value, precision.scale),
        Prop::Opacity | Prop::Draw | Prop::Stroke => number(value, precision.fraction),
    }
}

/// Declaration of `prop` of `pose` in the keyframes `name`, which animate transform parts and
/// stroke factors on the custom property named after them.
fn declaration(
    prop: Prop,
    pose: &Pose,
    track: &Track,
    name: &str,
    precision: &Precision,
) -> String {
    let value = css_value(prop, written(prop, pose, track), precision);
    match prop {
        Prop::Opacity => format!("opacity:{value}"),
        Prop::Draw => format!("stroke-dashoffset:{value}"),
        _ => format!("--{name}:{value}"),
    }
}

/// Whether `prop` `progress` of the way from `first` to `last`, as a browser interpolates it,
/// draws `expected` within `precision`.
fn reproduces(
    prop: Prop,
    (first, last, progress): (&Pose, &Pose, f64),
    expected: &Pose,
    track: &Track,
    precision: &Precision,
) -> bool {
    let (from, to) = (written(prop, first, track), written(prop, last, track));
    let value = from + (to - from) * progress;
    if !transforms(prop) {
        return precision.matches(value, written(prop, expected, track));
    }
    let mut drawn = *expected;
    *drawn.field(prop) += value - written(prop, expected, track);
    precision.places(track, &drawn, expected)
}

fn strip_captions(element: &mut Element) {
    element.children.retain(|child| match child {
        Node::Element(inner) => inner.get("class") != Some(CAPTION_CLASS),
        Node::Text(_) => true,
    });
    for child in element.elements_mut() {
        strip_captions(child);
    }
}

/// A keyframe: time, pose, timing function towards the next one.
struct Frame {
    time: f64,
    pose: Pose,
    timing: String,
}

/// Keyframes of `prop` of `track`, `None` when it holds still.
fn frames_of(track: &Track, prop: Prop, duration: f64, sample_rate: f64) -> Option<Vec<Frame>> {
    let varying: Vec<&Channel> = track
        .moving()
        .filter(|channel| channel.prop == prop)
        .collect();
    let held = prop == Prop::Opacity && !track.poster.is_empty();
    if varying.is_empty() && !held {
        return None;
    }
    let mut times: Vec<f64> = vec![0.0, duration];
    times.extend(
        varying
            .iter()
            .flat_map(|channel| channel.keys.iter().map(|key| key.time.clamp(0.0, duration))),
    );
    times.sort_by(f64::total_cmp);
    let pose = |time: f64| track.pose_at(time);
    // Two keys at one instant merge only while the property holds one value across them,
    // so keys apart in value stay a jump at that instant.
    let mut merged: Vec<f64> = Vec::with_capacity(times.len());
    for time in times {
        let joins = merged.last().is_some_and(|last| {
            (time - *last).abs() < 1e-6
                && (written(prop, &pose(*last), track) - written(prop, &pose(time), track)).abs()
                    < 1e-9
        });
        if !joins {
            merged.push(time);
        }
    }
    let mut frames = Vec::new();
    for pair in merged.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let moving: Vec<(Prop, &Easing, f64, f64)> = varying
            .iter()
            .filter_map(|channel| {
                let (from, to) = channel.segment(start, end)?;
                let span = to.time - from.time;
                let (early, late) = ((start - from.time) / span, (end - from.time) / span);
                ((from.value - to.value).abs() >= 1e-9 && !from.easing.holds(early, late))
                    .then_some((channel.prop, &from.easing, early, late))
            })
            .collect();
        // CSS eases every interpolated value by one curve, so the frame is exact when each
        // property moves along a single segment and the parts of those segments it spans follow
        // one curve.
        let distinct = moving
            .iter()
            .enumerate()
            .all(|(index, (prop, ..))| moving[..index].iter().all(|(other, ..)| other != prop));
        let sections: Option<Vec<Easing>> = distinct
            .then(|| {
                moving
                    .iter()
                    .map(|(_, easing, early, late)| easing.section(*early, *late))
                    .collect()
            })
            .flatten();
        let exact = match sections.as_deref() {
            Some([]) => Some("linear".to_owned()),
            Some([first, rest @ ..]) if rest.iter().all(|section| section == first) => first.css(),
            _ => None,
        };
        if let Some(timing) = exact {
            frames.push(Frame {
                time: start,
                pose: pose(start),
                timing,
            });
        } else {
            let steps = ((end - start) * sample_rate).ceil().clamp(1.0, 10_000.0);
            // Bounded above by the clamp, so the cast cannot truncate.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 1..=10000"
            )]
            let count = steps as u32;
            for index in 0..count {
                let time = start + (end - start) * f64::from(index) / f64::from(count);
                frames.push(Frame {
                    time,
                    pose: pose(time),
                    timing: "linear".to_owned(),
                });
            }
        }
    }
    frames.push(Frame {
        time: duration,
        pose: pose(duration),
        timing: "linear".to_owned(),
    });
    Some(frames)
}

/// Keyframes `name` of `prop` through `frames`, leaving out those the frames around them
/// reproduce within `precision`.
fn keyframes_css(
    name: &str,
    frames: &[Frame],
    (duration, prop, track): (f64, Prop, &Track),
    precision: &Precision,
    css: &mut String,
) {
    let written: Vec<(f64, String, &str)> = kept(
        frames.len(),
        |index| frames[index].timing == "linear",
        |first, index, last| {
            let (first, frame, last) = (&frames[first], &frames[index], &frames[last]);
            let progress = (frame.time - first.time) / (last.time - first.time);
            reproduces(
                prop,
                (&first.pose, &last.pose, progress),
                &frame.pose,
                track,
                precision,
            )
        },
    )
    .into_iter()
    .map(|index| {
        let frame = &frames[index];
        let declaration = declaration(prop, &frame.pose, track, name, precision);
        (frame.time, declaration, frame.timing.as_str())
    })
    .collect();
    write_keyframes(name, &written, duration, css);
}

/// The `svg` root, styled with the faces `drawn` uses and with `css`.
fn root_element(
    timeline: &Timeline,
    options: &RenderCtx,
    drawn: [&Element; 2],
    css: Option<&str>,
) -> Element {
    let view_box = timeline.view_box;
    let mut root = Element::new("svg").with(
        "viewBox",
        format!(
            "0 0 {} {}",
            fmt_num(view_box.width),
            fmt_num(view_box.height)
        ),
    );
    if let Some((width, height)) = options.size {
        root.set("width", fmt_num(width));
        root.set("height", fmt_num(height));
    }
    let mut style = font::faces(&options.fonts, drawn);
    style.push_str(css.unwrap_or_default());
    if !style.is_empty() {
        root.push(Element::new("style").child(style));
    }
    root
}

fn content(mut content: Element, timeline: &Timeline, options: &RenderCtx) -> Element {
    if !options.captions {
        strip_captions(&mut content);
    }
    let view_box = timeline.view_box;
    if view_box.x != 0.0 || view_box.y != 0.0 {
        content.set(
            "transform",
            format!(
                "translate({} {})",
                fmt_num(-view_box.x),
                fmt_num(-view_box.y)
            ),
        );
    }
    content.walk_mut(&mut |element| {
        if element
            .id()
            .and_then(|id| id.strip_prefix(&options.prefix))
            .and_then(|id| timeline.tracks.get(id))
            .is_some_and(draws)
        {
            prepare_draw(element);
        }
    });
    content
}

/// Keyframes written for one track.
struct Keyframed {
    /// Animation names, in the order the class rule lists them.
    names: Vec<String>,
    /// Each animated transform part with the custom property carrying it.
    parts: Vec<(Prop, String)>,
    /// Custom property carrying the stroke factor, when it is animated.
    stroke: Option<String>,
}

/// Writes to `css` the keyframes animating `track` over `duration` seconds, sampled `sample_rate`
/// times a second where a curve needs it, naming each from `stem`, with `still` the pose the
/// element holds when nothing plays.
fn keyframed(
    track: &Track,
    still: &Pose,
    stem: &str,
    (duration, sample_rate): (f64, f64),
    precision: &Precision,
    css: &mut String,
) -> Keyframed {
    let animations: Vec<(Prop, Vec<Frame>)> = ANIMATED
        .into_iter()
        .filter(|prop| duration > 0.0 && (*prop != Prop::Draw || track.connector.is_none()))
        .filter_map(|prop| Some((prop, frames_of(track, prop, duration, sample_rate)?)))
        .collect();
    let shared = precision.shared(
        animations
            .iter()
            .filter(|(prop, _)| transforms(*prop))
            .count(),
    );
    let mut written_keyframes = Keyframed {
        names: Vec::new(),
        parts: Vec::new(),
        stroke: None,
    };
    for (prop, frames) in &animations {
        let name = format!("{stem}{}", suffix(*prop));
        if transforms(*prop) {
            let _ = write!(
                css,
                "@property --{name}{{syntax:'{}';inherits:false;initial-value:{}}}",
                syntax(*prop),
                css_value(*prop, written(*prop, still, track), precision)
            );
            written_keyframes.parts.push((*prop, name.clone()));
        } else if *prop == Prop::Stroke {
            let _ = write!(
                css,
                "@property --{name}{{syntax:'<number>';inherits:true;initial-value:1}}"
            );
            written_keyframes.stroke = Some(format!("--{name}"));
        }
        let precision = if transforms(*prop) {
            &shared
        } else {
            precision
        };
        keyframes_css(&name, frames, (duration, *prop, track), precision, css);
        written_keyframes.names.push(name);
    }
    if duration > 0.0 && track.reshapes() {
        let name = format!("{stem}p");
        outline_keyframes(&name, track, duration, precision, css);
        written_keyframes.names.push(name);
    }
    written_keyframes
}

/// Animated SVG: static attributes hold the poster frame, CSS keyframes drive the motion and SMIL
/// the path data of connectors, each with a static copy shown under reduced motion.
#[must_use]
pub fn animated(timeline: &Timeline, options: &RenderCtx) -> Svg {
    let prefix = &options.prefix;
    let duration = timeline.duration;
    let poster = options.poster.unwrap_or(duration);
    let mut css = String::new();
    let iterations = match options.repeat {
        Repeat::Once => "1",
        Repeat::Infinite => "infinite",
    };
    let _ = write!(
        css,
        ".{prefix}a{{animation-duration:{}s;animation-iteration-count:{iterations};animation-fill-mode:both;animation-timing-function:linear;transform-origin:0 0;transform-box:view-box}}\
         @media (prefers-reduced-motion:reduce){{.{prefix}a{{animation:none!important}}}}",
        fmt_num(duration)
    );
    let mut counter = 0_usize;
    let mut stroking = BTreeMap::new();
    let mut moving = String::new();
    let mut reshaping = BTreeSet::new();
    let placing = Placing::of(timeline);
    let (content_root, defs) = prefixed(timeline, prefix);
    let mut content = content(content_root, timeline, options);
    let reach = libm::hypot(timeline.view_box.width, timeline.view_box.height);
    content.walk_mut(&mut |element| {
        let Some((id, track)) = element
            .id()
            .and_then(|id| id.strip_prefix(prefix))
            .and_then(|id| timeline.tracks.get_key_value(id))
        else {
            return;
        };
        let mut still = track.pose_at(poster);
        if let Some(opacity) = track.poster_opacity(poster) {
            still.opacity = opacity;
        }
        pose_attributes(element, &still, track);
        outline_attribute(element, track, poster);
        let precision = Precision::new(options.tolerance, reach, track.to_parent.stretch());
        let shaped = connector_attribute(element, (id, track), placing.as_ref(), poster)
            .zip(placing.as_ref())
            .and_then(|(joined, placing)| {
                joined.animation(
                    placing,
                    (duration, options.sample_rate),
                    &precision,
                    options.repeat,
                )
            });
        let stem = format!("{prefix}k{counter}");
        let Keyframed {
            names,
            parts,
            stroke,
        } = keyframed(
            track,
            &still,
            &stem,
            (duration, options.sample_rate),
            &precision,
            &mut css,
        );
        if let Some(scaling) = Stroking::of(track, || StrokeFactor {
            value: still.stroke,
            property: stroke,
        }) {
            stroking.insert(id.as_str(), scaling);
        }
        if !names.is_empty() {
            let class = format!("{prefix}a{counter}");
            let _ = write!(css, ".{class}{{animation-name:{}}}", names.join(","));
            if !parts.is_empty() {
                let transform = transform_css(track, &still, &parts, &precision);
                let _ = write!(moving, ".{class}{{transform:{transform}}}");
            }
            add_class(element, &format!("{prefix}a {class}"));
            counter += 1;
        }
        if let Some(animate) = shaped {
            element.push(animate);
            add_class(element, &format!("{prefix}m"));
            reshaping.insert(id.as_str());
        }
    });
    if !moving.is_empty() {
        let _ = write!(
            css,
            "@media (prefers-reduced-motion:no-preference){{{moving}}}"
        );
    }
    if !reshaping.is_empty() {
        add_stills(&mut content, &reshaping, prefix, &mut css);
    }
    scale_strokes(&mut content, &stroking, Met::NONE, &mut Vec::new(), prefix);
    let css = (counter > 0 || !reshaping.is_empty()).then_some(css.as_str());
    let root = root_element(timeline, options, [&content, &defs], css);
    Svg::from_root(assemble(root, defs, content, timeline, prefix))
}

/// Appends referenced definitions and content, then removes redundant markup.
fn assemble(
    mut root: Element,
    defs: Element,
    content: Element,
    timeline: &Timeline,
    prefix: &str,
) -> Element {
    if !defs.children.is_empty() {
        root.push(defs);
    }
    root.push(content);
    prune(&mut root, &timeline.tracks, prefix);
    root
}

/// Calls `visit` with each id the attributes of `element` refer to, by `href` or `url(#id)`.
fn references<'a>(element: &'a Element, visit: &mut impl FnMut(&'a str)) {
    for (key, value) in &element.attrs {
        if (key == "href" || key == "xlink:href")
            && let Some(target) = value.strip_prefix('#')
        {
            visit(target);
        }
        let mut rest = value.as_str();
        while let Some((_, target, after)) = crate::xml::local_url(rest) {
            visit(target);
            rest = after;
        }
    }
}

/// Number of references to each id from the subtree of `root`.
fn reference_counts(root: &Element) -> BTreeMap<&str, usize> {
    /// Adds the references from the subtree of `element` to `counts`.
    fn count<'a>(element: &'a Element, counts: &mut BTreeMap<&'a str, usize>) {
        references(element, &mut |target| {
            *counts.entry(target).or_default() += 1;
        });
        for child in element.elements() {
            count(child, counts);
        }
    }
    let mut counts = BTreeMap::new();
    count(root, &mut counts);
    counts
}

/// Drops each descendant of `element` drawing a track of `hidden`, with its subtree, unless
/// `counts`, the references to each id from the whole document, show an id in that subtree
/// referred to from outside it.
fn drop_hidden(
    element: &mut Element,
    (hidden, prefix): (&BTreeSet<&str>, &str),
    counts: &mut BTreeMap<String, usize>,
) {
    element.children.retain_mut(|child| {
        let Node::Element(child) = child else {
            return true;
        };
        if !child
            .id()
            .and_then(|id| id.strip_prefix(prefix))
            .is_some_and(|id| hidden.contains(id))
        {
            drop_hidden(child, (hidden, prefix), counts);
            return true;
        }
        let inside = reference_counts(child);
        let mut referenced_outside = false;
        child.walk(&mut |element| {
            referenced_outside |= element.id().is_some_and(|id| {
                counts.get(id).copied().unwrap_or_default()
                    > inside.get(id).copied().unwrap_or_default()
            });
        });
        if referenced_outside {
            drop_hidden(child, (hidden, prefix), counts);
            return true;
        }
        for (id, total) in counts.iter_mut() {
            *total -= inside.get(id.as_str()).copied().unwrap_or_default();
        }
        false
    });
}

/// Drops unused ids, identity transforms, redundant widths and bare groups.
fn prune(root: &mut Element, tracks: &BTreeMap<String, Track>, prefix: &str) {
    let referenced = reference_counts(root)
        .into_keys()
        .map(str::to_owned)
        .collect();
    prune_element(root, &referenced, tracks, None, false, prefix);
}

/// Prunes a subtree while preserving presentation inside referenced elements.
fn prune_element(
    element: &mut Element,
    referenced: &BTreeSet<String>,
    tracks: &BTreeMap<String, Track>,
    inherited: Option<&str>,
    mut reusable: bool,
    prefix: &str,
) {
    reusable |= element.id().is_some_and(|id| referenced.contains(id));
    if element.id().is_some_and(|id| {
        !referenced.contains(id)
            && !id
                .strip_prefix(prefix)
                .is_some_and(|id| tracks.contains_key(id))
    }) {
        element.remove("id");
    }
    if element.get("transform").and_then(Affine::parse) == Some(Affine::default()) {
        element.remove("transform");
    }
    let styled = element.get("style").is_some_and(|style| {
        style
            .split(';')
            .any(|declaration| declaration.trim_start().starts_with("stroke-width"))
    });
    if !reusable && !styled && inherited.is_some() && element.get("stroke-width") == inherited {
        element.remove("stroke-width");
    }
    let passed = if styled {
        None
    } else {
        element
            .attrs
            .iter()
            .find(|(key, _)| key == "stroke-width")
            .map(|(_, width)| width.as_str())
            .or(inherited)
    };
    for child in &mut element.children {
        if let Node::Element(child) = child {
            prune_element(child, referenced, tracks, passed, reusable, prefix);
        }
    }
    let bare = |node: &Node| matches!(node, Node::Element(group) if is_bare_group(group));
    if element.children.iter().any(bare) {
        for child in std::mem::take(&mut element.children) {
            match child {
                Node::Element(group) if is_bare_group(&group) => {
                    element.children.extend(group.children);
                }
                other => element.children.push(other),
            }
        }
    }
}

/// Whether `group` is a `<g>` with no attributes and no title or description it would name.
fn is_bare_group(group: &Element) -> bool {
    group.name == "g"
        && group.attrs.is_empty()
        && !group
            .elements()
            .any(|child| matches!(child.name.as_str(), "title" | "desc"))
}

/// Clones and prefixes the drawable content and shared definitions together.
fn prefixed(timeline: &Timeline, prefix: &str) -> (Element, Element) {
    let mut content = Timeline {
        view_box: timeline.view_box,
        duration: timeline.duration,
        defs: timeline.defs.clone(),
        root: timeline.root.clone(),
        tracks: BTreeMap::new(),
    };
    if !prefix.is_empty() {
        content.prefix_ids(prefix);
    }
    let mut defs = Element::new("defs");
    defs.children
        .extend(content.defs.into_iter().map(Node::Element));
    (content.root, defs)
}

/// Static `<svg>` element of the frame at `time`, for nesting in storyboards and galleries.
#[must_use]
pub fn frame_element(timeline: &Timeline, time: f64, options: &RenderCtx) -> Element {
    let (content_root, defs) = prefixed(timeline, &options.prefix);
    let mut content = content(content_root, timeline, options);
    let mut stroking = BTreeMap::new();
    let mut hidden = BTreeSet::new();
    let placing = Placing::of(timeline);
    content.walk_mut(&mut |element| {
        if let Some((id, track)) = element
            .id()
            .and_then(|id| id.strip_prefix(&options.prefix))
            .and_then(|id| timeline.tracks.get_key_value(id))
        {
            let pose = track.pose_at(time);
            if pose.opacity <= 0.0 {
                hidden.insert(id.as_str());
            }
            pose_attributes(element, &pose, track);
            outline_attribute(element, track, time);
            connector_attribute(element, (id, track), placing.as_ref(), time);
            if let Some(scaling) = Stroking::of(track, || StrokeFactor {
                value: pose.stroke,
                property: None,
            }) {
                stroking.insert(id.as_str(), scaling);
            }
        }
    });
    if !hidden.is_empty() {
        let mut counts = BTreeMap::<String, usize>::new();
        for root in [&defs, &content] {
            for (id, count) in reference_counts(root) {
                *counts.entry(id.to_owned()).or_default() += count;
            }
        }
        drop_hidden(&mut content, (&hidden, &options.prefix), &mut counts);
    }
    scale_strokes(
        &mut content,
        &stroking,
        Met::NONE,
        &mut Vec::new(),
        &options.prefix,
    );
    let root = root_element(timeline, options, [&content, &defs], None);
    assemble(root, defs, content, timeline, &options.prefix)
}

/// Static SVG of the frame at `time`, with no CSS beyond the font faces its text draws with,
/// leaving out what a pose at zero opacity hides.
#[must_use]
pub fn frame(timeline: &Timeline, time: f64, options: &RenderCtx) -> Svg {
    Svg::from_root(frame_element(timeline, time, options))
}

/// Whether a channel set contains anything a browser would animate.
#[must_use]
pub fn is_animated(timeline: &Timeline) -> bool {
    timeline.tracks.values().any(Track::is_animated)
}

/// Properties a track animates, for diagnostics and tests.
#[must_use]
pub fn animated_props(track: &Track) -> Vec<Prop> {
    let mut props: Vec<Prop> = track.moving().map(|channel| channel.prop).collect();
    props.sort();
    props.dedup();
    props
}
