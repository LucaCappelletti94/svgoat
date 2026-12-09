//! Turns a [`Timeline`] into an animated SVG with CSS `@keyframes`, or into a static frame.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::geom::Affine;
use crate::time::fmt_num;
use crate::timeline::{Channel, Pose, Prop, Timeline, Track, path_data};
use crate::xml::{Element, Node, Svg};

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

/// Every function always present so browsers interpolate each one separately.
fn transform_css(pose: &Pose, track: &Track) -> String {
    let pivot = track.pivot;
    let scale = format!("scale({},{})", fmt_num(pose.scale_x), fmt_num(pose.scale_y));
    let scale = if track.axis.abs() > 1e-6 {
        let axis = fmt_num(track.axis);
        let reverse_axis = fmt_num(-track.axis);
        format!("rotate({axis}deg) {scale} rotate({reverse_axis}deg)")
    } else {
        scale
    };
    format!(
        "{}translate({}px,{}px) rotate({}deg) skewX({}deg) {scale} translate({}px,{}px)",
        to_parent(track, ",").map_or_else(String::new, |matrix| matrix + " "),
        fmt_num(pose.translate_x + pivot.x),
        fmt_num(pose.translate_y + pivot.y),
        fmt_num(pose.rotate),
        fmt_num(pose.skew_x),
        fmt_num(-pivot.x),
        fmt_num(-pivot.y),
    )
}

/// Whether a track reveals its strokes, so its element carries a dash pattern.
fn draws(track: &Track) -> bool {
    track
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

/// Multiplies every `stroke-width` from `element` down by the `factors` of the elements around it,
/// keyed by id. `poster` is the product of the factors met above and `fixed` that of the still
/// ones, while `properties` holds the custom property of each moving one, which drives the width
/// from an inline style.
fn scale_strokes<'factors>(
    element: &mut Element,
    factors: &'factors BTreeMap<&str, StrokeFactor>,
    (mut poster, mut fixed): (f64, f64),
    properties: &mut Vec<&'factors str>,
) {
    let depth = properties.len();
    if let Some(factor) = element.id().and_then(|id| factors.get(id)) {
        poster *= factor.value;
        match &factor.property {
            Some(property) => {
                add_style(element, &format!("{property}:{}", fmt_num(factor.value)));
                properties.push(property);
            }
            None => fixed *= factor.value,
        }
    }
    if let Some(width) = element
        .get("stroke-width")
        .and_then(|width| width.parse::<f64>().ok())
    {
        element.set("stroke-width", fmt_num(width * poster));
        if !properties.is_empty() {
            let mut declaration = String::from("stroke-width:calc(");
            for property in properties.iter() {
                let _ = write!(declaration, "var({property}) * ");
            }
            let _ = write!(declaration, "{}px)", fmt_num(width * fixed));
            add_style(element, &declaration);
        }
    }
    for child in element.elements_mut() {
        scale_strokes(child, factors, (poster, fixed), properties);
    }
    properties.truncate(depth);
}

/// Sets the `d` of an element whose track reshapes it to its outline at `time`.
fn outline_attribute(element: &mut Element, track: &Track, time: f64) {
    if let Some(corners) = track.outline_at(time) {
        element.set("d", path_data(&track.contours, &corners));
    }
}

/// Keyframes `name` of the outlines of `track`, one frame at each, straight between them.
fn outline_keyframes(name: &str, track: &Track, duration: f64, css: &mut String) {
    let _ = write!(css, "@keyframes {name}{{");
    let mut frame = |time: f64, corners: &[crate::geom::Point]| {
        let _ = write!(
            css,
            "{}%{{d:path(\"{}\")}}",
            fmt_num(time / duration * 100.0),
            path_data(&track.contours, corners)
        );
    };
    frame(0.0, &track.outline_at(0.0).unwrap_or_default());
    for outline in &track.outlines {
        if outline.time > 0.0 && outline.time < duration {
            frame(outline.time, &outline.corners);
        }
    }
    frame(duration, &track.outline_at(duration).unwrap_or_default());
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

/// One CSS animation shared by a track's properties in the same group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Transform,
    Opacity,
    Draw,
    Stroke,
}

impl Group {
    const ALL: [Self; 4] = [Self::Transform, Self::Opacity, Self::Draw, Self::Stroke];

    fn of(prop: Prop) -> Self {
        match prop {
            Prop::Opacity => Self::Opacity,
            Prop::Draw => Self::Draw,
            Prop::Stroke => Self::Stroke,
            _ => Self::Transform,
        }
    }

    fn suffix(self) -> char {
        match self {
            Self::Transform => 't',
            Self::Opacity => 'o',
            Self::Draw => 'd',
            Self::Stroke => 's',
        }
    }

    /// Declaration of `pose` in the keyframes `name`, which animates a stroke factor on the custom
    /// property named after itself.
    fn declaration(self, pose: &Pose, track: &Track, name: &str) -> String {
        match self {
            Self::Transform => format!("transform:{}", transform_css(pose, track)),
            Self::Opacity => format!("opacity:{}", fmt_num(pose.opacity.clamp(0.0, 1.0))),
            Self::Draw => format!(
                "stroke-dashoffset:{}",
                fmt_num(1.0 - pose.draw.clamp(0.0, 1.0))
            ),
            Self::Stroke => format!("--{name}:{}", fmt_num(pose.stroke)),
        }
    }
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

fn group_frames(
    track: &Track,
    group: Group,
    duration: f64,
    sample_rate: f64,
) -> Option<Vec<Frame>> {
    let in_group = |channel: &&Channel| Group::of(channel.prop) == group;
    let varying: Vec<&Channel> = track.moving().filter(in_group).collect();
    let held = group == Group::Opacity && !track.poster.is_empty();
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
    times.dedup_by(|first, second| (*first - *second).abs() < 1e-6);
    let pose = |time: f64| track.pose_at(time);
    let mut frames = Vec::new();
    for pair in times.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let moving: Vec<_> = varying
            .iter()
            .filter_map(|channel| Some((channel.prop, channel.segment(start, end)?)))
            .filter(|(_, (from, to))| (from.value - to.value).abs() >= 1e-9)
            .collect();
        let exact = match moving.first() {
            None => Some("linear".to_owned()),
            Some((_, (first, _))) => {
                // CSS eases every interpolated value by one curve, so the frame is exact when each
                // property moves along a single segment and those segments share their curve.
                let distinct = moving.iter().enumerate().all(|(index, (prop, _))| {
                    moving[..index].iter().all(|(other, _)| other != prop)
                });
                let linear = moving.iter().all(|(_, (from, _))| from.easing.is_linear());
                let shared = moving.iter().all(|(_, (from, to))| {
                    (from.time - start).abs() < 1e-6
                        && (to.time - end).abs() < 1e-6
                        && from.easing == first.easing
                });
                if distinct && (linear || shared) {
                    first.easing.css()
                } else {
                    None
                }
            }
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

fn keyframes_css(
    name: &str,
    frames: &[Frame],
    duration: f64,
    group: Group,
    track: &Track,
    css: &mut String,
) {
    let _ = write!(css, "@keyframes {name}{{");
    for frame in frames {
        let percent = if duration > 0.0 {
            frame.time / duration * 100.0
        } else {
            0.0
        };
        let value = group.declaration(&frame.pose, track, name);
        let _ = write!(
            css,
            "{}%{{{value};animation-timing-function:{}}}",
            fmt_num(percent),
            frame.timing
        );
    }
    css.push('}');
}

fn root_element(timeline: &Timeline, options: &RenderCtx) -> Element {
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
    root
}

fn content(timeline: &Timeline, options: &RenderCtx) -> Element {
    let mut content = timeline.root.clone();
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
            .and_then(|id| timeline.tracks.get(id))
            .is_some_and(draws)
        {
            prepare_draw(element);
        }
    });
    content
}

/// Animated SVG: static attributes hold the poster frame, CSS keyframes drive the motion.
#[must_use]
pub fn animated(timeline: &Timeline, options: &RenderCtx) -> Svg {
    let timeline = &*prefixed(timeline, &options.prefix);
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
    let mut factors = BTreeMap::new();
    let mut content = content(timeline, options);
    content.walk_mut(&mut |element| {
        let Some((id, track)) = element
            .id()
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
        let mut stroke = None;
        let mut names = Vec::new();
        let groups = if duration > 0.0 {
            Group::ALL.as_slice()
        } else {
            &[]
        };
        for &group in groups {
            if let Some(frames) = group_frames(track, group, duration, options.sample_rate) {
                let name = format!("{prefix}k{counter}{}", group.suffix());
                if group == Group::Stroke {
                    let _ = write!(
                        css,
                        "@property --{name}{{syntax:'<number>';inherits:true;initial-value:1}}"
                    );
                    stroke = Some(format!("--{name}"));
                }
                keyframes_css(&name, &frames, duration, group, track, &mut css);
                names.push(name);
            }
        }
        if duration > 0.0 && track.reshapes() {
            let name = format!("{prefix}k{counter}p");
            outline_keyframes(&name, track, duration, &mut css);
            names.push(name);
        }
        if scales_strokes(track) {
            factors.insert(
                id.as_str(),
                StrokeFactor {
                    value: still.stroke,
                    property: stroke,
                },
            );
        }
        if !names.is_empty() {
            let class = format!("{prefix}a{counter}");
            let _ = write!(css, ".{class}{{animation-name:{}}}", names.join(","));
            let classes = match element.get("class") {
                Some(existing) => format!("{existing} {prefix}a {class}"),
                None => format!("{prefix}a {class}"),
            };
            element.set("class", classes);
            counter += 1;
        }
    });
    scale_strokes(&mut content, &factors, (1.0, 1.0), &mut Vec::new());
    let mut root = root_element(timeline, options);
    if counter > 0 {
        root.push(Element::new("style").child(css));
    }
    if !timeline.defs.is_empty() {
        let mut defs = Element::new("defs");
        defs.children
            .extend(timeline.defs.iter().cloned().map(Node::Element));
        root.push(defs);
    }
    root.push(content);
    prune(&mut root, &timeline.tracks);
    Svg::from_root(root)
}

/// Drops what changes nothing in a render: ids neither tracked nor pointed to from `root`,
/// identity transforms, `stroke-width` attributes repeating the width inherited from an ancestor,
/// and the groups this leaves without attributes.
fn prune(root: &mut Element, tracks: &BTreeMap<String, Track>) {
    let mut referenced: BTreeSet<String> = tracks.keys().cloned().collect();
    root.walk(&mut |element| {
        for (key, value) in &element.attrs {
            if key == "href" || key == "xlink:href" {
                referenced.extend(value.strip_prefix('#').map(str::to_owned));
            }
            let mut rest = value.as_str();
            while let Some(start) = rest.find("url(#") {
                rest = &rest[start + 5..];
                let end = rest.find(')').unwrap_or(rest.len());
                referenced.insert(rest[..end].to_owned());
                rest = &rest[end..];
            }
        }
    });
    prune_element(root, &referenced, None);
}

/// [`prune`] below `element`, whose ancestors set `stroke-width` to `inherited` by attribute
/// alone, or set it otherwise or not at all when `None`.
fn prune_element(element: &mut Element, referenced: &BTreeSet<String>, inherited: Option<&str>) {
    if element.id().is_some_and(|id| !referenced.contains(id)) {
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
    if !styled && inherited.is_some() && element.get("stroke-width") == inherited {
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
            prune_element(child, referenced, passed);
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

/// The timeline with every id, track key and internal reference starting with `prefix`.
fn prefixed<'timeline>(timeline: &'timeline Timeline, prefix: &str) -> Cow<'timeline, Timeline> {
    if prefix.is_empty() {
        return Cow::Borrowed(timeline);
    }
    let mut renamed = timeline.clone();
    renamed.prefix_ids(prefix);
    Cow::Owned(renamed)
}

/// Static `<svg>` element of the frame at `time`, for nesting in storyboards and galleries.
#[must_use]
pub fn frame_element(timeline: &Timeline, time: f64, options: &RenderCtx) -> Element {
    let timeline = &*prefixed(timeline, &options.prefix);
    let mut content = content(timeline, options);
    let mut factors = BTreeMap::new();
    content.walk_mut(&mut |element| {
        if let Some((id, track)) = element
            .id()
            .and_then(|id| timeline.tracks.get_key_value(id))
        {
            let pose = track.pose_at(time);
            pose_attributes(element, &pose, track);
            outline_attribute(element, track, time);
            if scales_strokes(track) {
                let factor = StrokeFactor {
                    value: pose.stroke,
                    property: None,
                };
                factors.insert(id.as_str(), factor);
            }
        }
    });
    scale_strokes(&mut content, &factors, (1.0, 1.0), &mut Vec::new());
    let mut root = root_element(timeline, options);
    if !timeline.defs.is_empty() {
        let mut defs = Element::new("defs");
        defs.children
            .extend(timeline.defs.iter().cloned().map(Node::Element));
        root.push(defs);
    }
    root.push(content);
    prune(&mut root, &timeline.tracks);
    root
}

/// Static SVG of the frame at `time`, with no CSS.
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
