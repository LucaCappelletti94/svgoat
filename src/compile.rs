//! Turns a [`Timeline`] into an animated SVG with CSS `@keyframes`, or into a static frame.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::geom::Point;
use crate::time::fmt_num;
use crate::timeline::{Channel, Pose, Prop, Timeline, Track};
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

fn transform_svg(pose: &Pose, pivot: Point) -> Option<String> {
    if pose.is_identity_transform() {
        return None;
    }
    let mut out = format!(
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
        let _ = write!(
            out,
            " scale({} {})",
            fmt_num(pose.scale_x),
            fmt_num(pose.scale_y)
        );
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
fn transform_css(pose: &Pose, pivot: Point) -> String {
    format!(
        "translate({}px,{}px) rotate({}deg) skewX({}deg) scale({},{}) translate({}px,{}px)",
        fmt_num(pose.translate_x + pivot.x),
        fmt_num(pose.translate_y + pivot.y),
        fmt_num(pose.rotate),
        fmt_num(pose.skew_x),
        fmt_num(pose.scale_x),
        fmt_num(pose.scale_y),
        fmt_num(-pivot.x),
        fmt_num(-pivot.y),
    )
}

/// Applies a static pose to an element's attributes.
fn pose_attributes(element: &mut Element, pose: &Pose, pivot: Point) {
    match transform_svg(pose, pivot) {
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
    transform: bool,
    duration: f64,
    sample_rate: f64,
) -> Option<Vec<Frame>> {
    let in_group = |channel: &&Channel| channel.prop.is_transform() == transform;
    let varying: Vec<&Channel> = track
        .channels
        .iter()
        .filter(in_group)
        .filter(|channel| !channel.is_constant())
        .collect();
    if varying.is_empty() {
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
            .filter_map(|channel| channel.segment(start, end))
            .filter(|(from, to)| (from.value - to.value).abs() >= 1e-9)
            .collect();
        let exact = match moving.as_slice() {
            [] => Some("linear".to_owned()),
            [(from, to)]
                if ((from.time - start).abs() < 1e-6 && (to.time - end).abs() < 1e-6)
                    || from.easing.is_linear() =>
            {
                from.easing.css()
            }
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

fn keyframes_css(
    name: &str,
    frames: &[Frame],
    duration: f64,
    transform: bool,
    pivot: Point,
    css: &mut String,
) {
    let _ = write!(css, "@keyframes {name}{{");
    for frame in frames {
        let percent = if duration > 0.0 {
            frame.time / duration * 100.0
        } else {
            0.0
        };
        let value = if transform {
            format!("transform:{}", transform_css(&frame.pose, pivot))
        } else {
            format!("opacity:{}", fmt_num(frame.pose.opacity.clamp(0.0, 1.0)))
        };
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
    let mut content = content(timeline, options);
    content.walk_mut(&mut |element| {
        let Some(track) = element.id().and_then(|id| timeline.tracks.get(id)) else {
            return;
        };
        pose_attributes(element, &track.pose_at(poster), track.pivot);
        if duration <= 0.0 {
            return;
        }
        let mut names = Vec::new();
        for transform in [true, false] {
            if let Some(frames) = group_frames(track, transform, duration, options.sample_rate) {
                let name = format!("{prefix}k{counter}{}", if transform { "t" } else { "o" });
                keyframes_css(&name, &frames, duration, transform, track.pivot, &mut css);
                names.push(name);
            }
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
    Svg::from_root(root)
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
    content.walk_mut(&mut |element| {
        if let Some(track) = element.id().and_then(|id| timeline.tracks.get(id)) {
            pose_attributes(element, &track.pose_at(time), track.pivot);
        }
    });
    let mut root = root_element(timeline, options);
    if !timeline.defs.is_empty() {
        let mut defs = Element::new("defs");
        defs.children
            .extend(timeline.defs.iter().cloned().map(Node::Element));
        root.push(defs);
    }
    root.push(content);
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
    let mut props: Vec<Prop> = track
        .channels
        .iter()
        .filter(|channel| !channel.is_constant())
        .map(|channel| channel.prop)
        .collect();
    props.sort();
    props.dedup();
    props
}
