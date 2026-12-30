//! Scene framing sampled into the track around its content.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::geom::{Point, Rect, ViewBox};
use crate::scene::Scene;
use crate::sequence::CameraMove;
use crate::state::CameraState;
use crate::time::Easing;
use crate::timeline::{Basis, Channel, Key, Outline, Pose, Prop, Timeline, Track};
use crate::xml::{Element, Node};

/// Id of the group the camera moves, which no instance, part or overlay can take.
pub const CAMERA_ID: &str = "camera--frame";

/// Id of the group a scene draws in the frame's own units over what the camera moves, which no
/// instance, part or overlay can take.
pub const FIXED_ID: &str = "camera--fixed";

/// Id of the clip path cutting the content at the frame.
pub(crate) const CLIP_ID: &str = "camera--clip";

/// Id of the group that carries a scene fading in through a dissolve, which no instance, part or
/// overlay can take.
pub const FOLLOW_ID: &str = "camera--follow";

pub(crate) const DEPTH_ID: &str = "camera--depth-";

/// Camera samples per second of a move.
const RATE: f64 = 30.0;

/// Samples per curve segment when measuring its length.
const SEGMENT_SAMPLES: u32 = 64;

/// A scene's entry framing, `target`'s `anchor-focus`, or else its box centre, at `zoom`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSpec {
    /// Instance framed.
    pub target: String,
    /// Magnification, 1 showing the whole view box.
    pub zoom: f64,
}

/// The framing that shows the whole of `view`.
#[must_use]
pub(crate) fn whole(view: ViewBox) -> CameraState {
    let centre = view.center();
    CameraState {
        x: centre.x,
        y: centre.y,
        zoom: 1.0,
    }
}

/// How far from its own place, in scene units, what lies at `depth` shows under `camera` in `view`,
/// so that it moves on the screen by `1 / depth` of what lies at depth 1 does.
#[must_use]
pub(crate) fn drift(camera: CameraState, view: ViewBox, depth: f64) -> Point {
    let centre = view.center();
    let share = 1.0 - depth.recip();
    Point::new((camera.x - centre.x) * share, (camera.y - centre.y) * share)
}

/// `camera`, or `None` when it shows the whole of `view`.
pub(crate) fn framed(camera: CameraState, view: ViewBox) -> Option<CameraState> {
    let whole = whole(view);
    let same = (camera.x - whole.x).abs() < 1e-9
        && (camera.y - whole.y).abs() < 1e-9
        && (camera.zoom - 1.0).abs() < 1e-9;
    (!same).then_some(camera)
}

/// Framings at sample times, linear between samples and held outside them.
#[derive(Debug, Clone)]
pub(crate) struct Shots {
    samples: Vec<(f64, CameraState)>,
}

impl Shots {
    /// A camera holding `start`.
    pub(crate) fn new(start: CameraState) -> Self {
        Self {
            samples: vec![(0.0, start)],
        }
    }

    /// Time the last sample is at.
    pub(crate) fn last(&self) -> f64 {
        self.samples.last().map_or(0.0, |(time, _)| *time)
    }

    /// Framing at `time`, which is no earlier than the first sample.
    pub(crate) fn at(&self, time: f64) -> CameraState {
        let next = self.samples.partition_point(|(sample, _)| *sample <= time);
        let Some(&(end, to)) = self.samples.get(next) else {
            return self.closing();
        };
        let (start, from) = self.samples[next - 1];
        between(from, to, (time - start) / (end - start))
    }

    /// Box of the scene places where what lies still at `depth` shows inside `view` under some
    /// framing, or under one of the whole of `view`.
    pub(crate) fn reach(&self, view: ViewBox, depth: f64) -> Rect {
        self.samples.iter().fold(view, |reach, &(_, camera)| {
            let (half_width, half_height) = (
                view.width / camera.zoom / 2.0,
                view.height / camera.zoom / 2.0,
            );
            let left = libm::fmaximum_num(view.x, camera.x - half_width);
            let right = libm::fminimum_num(view.right(), camera.x + half_width);
            let top = libm::fmaximum_num(view.y, camera.y - half_height);
            let bottom = libm::fminimum_num(view.bottom(), camera.y + half_height);
            if left >= right || top >= bottom {
                return reach;
            }
            let drift = drift(camera, view, depth);
            reach.union(&Rect::new(
                left - drift.x,
                top - drift.y,
                right - left,
                bottom - top,
            ))
        })
    }

    /// Framing the camera opens on.
    pub(crate) fn opening(&self) -> CameraState {
        self.samples[0].1
    }

    /// Framing the camera holds after its last move.
    pub(crate) fn closing(&self) -> CameraState {
        self.samples[self.samples.len() - 1].1
    }

    /// Samples from `start` to `end`, the framing `shot` gives each eased progress, after holding
    /// the framing reached so far until `start`.
    pub(crate) fn record(
        &mut self,
        start: f64,
        end: f64,
        easing: &Easing,
        shot: &mut dyn FnMut(f64, f64) -> CameraState,
    ) {
        if start > self.last() + 1e-9 {
            let held = self.closing();
            self.samples.push((start, held));
        }
        let steps = ((end - start) * RATE).ceil().clamp(1.0, 10_000.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=10000"
        )]
        let count = steps as u32;
        for index in 1..=count {
            let fraction = f64::from(index) / f64::from(count);
            let time = start + (end - start) * fraction;
            self.samples
                .push((time, shot(time, easing.apply(fraction))));
        }
    }

    /// Track of the camera group in `view`, or of the group in it that holds what lies at `depth`.
    pub(crate) fn track(&self, view: ViewBox, depth: Option<f64>) -> Track {
        let mut track = Track::new(view.center());
        track.depth = depth;
        let props = if depth.is_some() {
            &PROPS[..2]
        } else {
            &PROPS[..]
        };
        for &prop in props {
            let keys = self.keys(prop, view, depth).collect();
            let mut channel = Channel::new(prop, Basis::Relative, keys);
            if channel.is_constant() {
                channel.keys.truncate(1);
            }
            track.channels.push(channel);
        }
        track
    }

    /// Keys of `prop` of the track [`Self::track`] gives.
    fn keys(
        &self,
        prop: Prop,
        view: ViewBox,
        depth: Option<f64>,
    ) -> impl Iterator<Item = Key> + '_ {
        self.samples
            .iter()
            .map(move |&(time, camera)| Key::new(time, value(prop, camera, view, depth)))
    }
}

/// Props of the camera track, a group at a depth taking only the first two.
const PROPS: [Prop; 5] = [
    Prop::TranslateX,
    Prop::TranslateY,
    Prop::ScaleX,
    Prop::ScaleY,
    Prop::Stroke,
];

/// Value of `prop` that puts the centre of `camera` at the centre of `view` at its zoom, or, inside
/// the group that does, the one that shows what lies at `depth` in its place.
fn value(prop: Prop, camera: CameraState, view: ViewBox, depth: Option<f64>) -> f64 {
    if let Some(depth) = depth {
        let drift = drift(camera, view, depth);
        return if prop == Prop::TranslateX {
            drift.x
        } else {
            drift.y
        };
    }
    let centre = view.center();
    match prop {
        Prop::TranslateX => camera.zoom * (centre.x - camera.x),
        Prop::TranslateY => camera.zoom * (centre.y - camera.y),
        Prop::Stroke => 1.0 / camera.zoom,
        _ => camera.zoom,
    }
}

/// Framings from `from` at `start` to `to` when `camera` ends.
pub(crate) fn moving(
    (from, to): (CameraState, CameraState),
    (start, camera): (f64, &CameraMove),
) -> Shots {
    let mut shots = Shots::new(from);
    shots.samples[0].0 = start;
    shots.record(
        start,
        start + camera.duration.as_secs_f64(),
        &camera.easing,
        &mut |_, progress| between(from, to, progress),
    );
    shots
}

/// Whether `track`, of id `id`, is camera track `camera` or that of a group at a depth in the group
/// it moves.
fn moves_with(id: &str, track: &Track, camera: &str) -> bool {
    id == camera
        || (track.depth.is_some()
            && camera
                .strip_suffix(CAMERA_ID)
                .and_then(|prefix| id.strip_prefix(prefix))
                .is_some_and(|rest| rest.starts_with(DEPTH_ID)))
}

/// Appends `shots` in `view` to what camera track `camera` of `tracks` moves, whose keys end when
/// they start.
pub(crate) fn append(
    tracks: &mut BTreeMap<String, Track>,
    camera: &str,
    view: ViewBox,
    shots: &Shots,
) {
    for (id, track) in tracks {
        if moves_with(id, track, camera) {
            for channel in &mut track.channels {
                channel
                    .keys
                    .extend(shots.keys(channel.prop, view, track.depth));
            }
        }
    }
}

/// Prepends to what camera track `id` of `tracks` moves, whose keys start when `camera` ends, the
/// move from `from` at `start` to the framing the track opens on.
pub(crate) fn lead(
    tracks: &mut BTreeMap<String, Track>,
    id: &str,
    view: ViewBox,
    from: CameraState,
    (start, camera): (f64, &CameraMove),
) {
    let shots = tracks.get(id).map(|track| {
        let to = framing(track, view, start + camera.duration.as_secs_f64());
        moving((from, to), (start, camera))
    });
    let Some(shots) = shots else { return };
    for (other, track) in tracks {
        if moves_with(other, track, id) {
            for channel in &mut track.channels {
                channel
                    .keys
                    .splice(0..0, shots.keys(channel.prop, view, track.depth));
            }
        }
    }
}

/// Makes `timeline` of the next scene stand wherever `closing`, the move over the scene before onto
/// `to`, shows the place `to` shows when it ends. A group around its root, its id carrying
/// `prefix`, moves and scales the picture it shows when `closing` ends there, cut at its frame, and
/// keeps its strokes at their width on the screen. What `timeline` draws fixed to the frame stays
/// out of that group, over it and in its place.
pub(crate) fn follow(timeline: &mut Timeline, prefix: &str, closing: &Shots, to: CameraState) {
    let view = timeline.view_box;
    let centre = view.center();
    let carried = Shots {
        samples: closing
            .samples
            .iter()
            .map(|(time, framing)| {
                (
                    *time,
                    CameraState {
                        x: centre.x + to.zoom * (framing.x - to.x),
                        y: centre.y + to.zoom * (framing.y - to.y),
                        zoom: framing.zoom / to.zoom,
                    },
                )
            })
            .collect(),
    };
    let track = carried.track(view, None);
    let id = format!("{prefix}{FOLLOW_ID}");
    let mut root = std::mem::replace(&mut timeline.root, Element::new("g").with("id", id.clone()));
    let fixed = lift_fixed(&mut root, &mut timeline.tracks);
    timeline.root.push(root);
    if let Some(fixed) = fixed {
        let followed = std::mem::replace(&mut timeline.root, Element::new("g"));
        timeline.root.push(followed);
        timeline.root.push(fixed);
    }
    timeline.tracks.insert(id, track);
}

/// Takes every group fixed to the frame out of `element`, returning them inside copies of the
/// elements around them, or `None` when it holds none. A copy of an element with an id takes the
/// id with `--fixed` appended and a copy of its track among `tracks`.
fn lift_fixed(element: &mut Element, tracks: &mut BTreeMap<String, Track>) -> Option<Element> {
    let mut lifted = Vec::new();
    let mut index = 0;
    while index < element.children.len() {
        if let Node::Element(child) = &mut element.children[index] {
            if child.id().is_some_and(|id| id.ends_with(FIXED_ID)) {
                lifted.push(element.children.remove(index));
                continue;
            }
            if let Some(inner) = lift_fixed(child, tracks) {
                lifted.push(Node::Element(inner));
            }
        }
        index += 1;
    }
    if lifted.is_empty() {
        return None;
    }
    let mut shell = Element::new(element.name.as_str());
    shell.attrs.clone_from(&element.attrs);
    if let Some(id) = element.id() {
        let twin = format!("{id}--fixed");
        let track = tracks.get(id).cloned();
        tracks.extend(track.map(|track| (twin.clone(), track)));
        shell.set("id", twin);
    }
    shell.children = lifted;
    Some(shell)
}

/// The framing `progress` of the way from `from` to `to`.
fn between(from: CameraState, to: CameraState, progress: f64) -> CameraState {
    CameraState {
        x: from.x + (to.x - from.x) * progress,
        y: from.y + (to.y - from.y) * progress,
        zoom: from.zoom + (to.zoom - from.zoom) * progress,
    }
}

/// Holds `scene`'s first frame while its entry camera moves from `from` to its framing there.
pub(crate) fn clip(scene: &dyn Scene, from: CameraState, camera: &CameraMove) -> Timeline {
    hold(
        scene,
        (0.0, camera.duration.as_secs_f64()),
        &scene.entry_camera_track(),
        |to| moving((from, to), (0.0, camera)),
    )
}

/// Holds `scene`'s frame at `time` for `duration` seconds, its camera track `camera` taking the
/// shots `shots` makes from the framing that track shows at `time`.
pub(crate) fn hold(
    scene: &dyn Scene,
    (time, duration): (f64, f64),
    camera: &str,
    shots: impl FnOnce(CameraState) -> Shots,
) -> Timeline {
    let mut clip = scene.timeline().clone();
    let view = clip.view_box;
    clip.duration = duration;
    let shots = clip
        .tracks
        .get(camera)
        .map(|track| shots(framing(track, view, time)));
    for (id, track) in &mut clip.tracks {
        match &shots {
            Some(shots) if moves_with(id, track, camera) => {
                *track = shots.track(view, track.depth);
            }
            _ => freeze(track, time),
        }
    }
    clip
}

/// Holds `track` still at its pose and outline at `time`.
pub(crate) fn freeze(track: &mut Track, time: f64) {
    let pose = track.pose_at(time);
    track.poster.clear();
    track.channels = still(&pose).collect();
    track.outlines = track
        .outline_at(time)
        .map(|corners| vec![Outline { time: 0.0, corners }])
        .unwrap_or_default();
}

/// Constant channels holding `pose`.
fn still(pose: &Pose) -> impl Iterator<Item = Channel> {
    [
        (Prop::TranslateX, pose.translate_x),
        (Prop::TranslateY, pose.translate_y),
        (Prop::Rotate, pose.rotate),
        (Prop::ScaleX, pose.scale_x),
        (Prop::ScaleY, pose.scale_y),
        (Prop::SkewX, pose.skew_x),
        (Prop::Opacity, pose.opacity),
        (Prop::Draw, pose.draw),
        (Prop::Stroke, pose.stroke),
    ]
    .into_iter()
    .filter(|(prop, value)| (value - prop.neutral()).abs() > 1e-12)
    .map(|(prop, value)| Channel::constant(prop, Basis::Relative, value))
}

/// Framing camera `track` shows in `view` at `time`.
fn framing(track: &Track, view: ViewBox, time: f64) -> CameraState {
    let pose = track.pose_at(time);
    let centre = view.center();
    CameraState {
        x: centre.x - pose.translate_x / pose.scale_x,
        y: centre.y - pose.translate_y / pose.scale_x,
        zoom: pose.scale_x,
    }
}

/// Samples the Catmull-Rom curve through at least two `points` by length.
pub(crate) fn along(points: &[Point]) -> impl Fn(f64) -> Point + '_ {
    let segments = points.len() - 1;
    let point = move |segment: usize, local: f64| {
        catmull_rom(
            [
                points[segment.saturating_sub(1)],
                points[segment],
                points[segment + 1],
                points[(segment + 2).min(segments)],
            ],
            local,
        )
    };
    let mut lengths = Vec::with_capacity(segments * SEGMENT_SAMPLES as usize);
    let mut total = 0.0;
    let mut previous = points[0];
    for segment in 0..segments {
        for sample in 1..=SEGMENT_SAMPLES {
            let current = point(segment, f64::from(sample) / f64::from(SEGMENT_SAMPLES));
            total += previous.distance(current);
            lengths.push((
                segment,
                f64::from(sample) / f64::from(SEGMENT_SAMPLES),
                total,
            ));
            previous = current;
        }
    }
    move |progress: f64| {
        let wanted = progress.clamp(0.0, 1.0) * total;
        let index = lengths.partition_point(|&(_, _, length)| length < wanted);
        let (segment, local, length) = lengths[index];
        let (from_segment, from_local, from_length) = index
            .checked_sub(1)
            .map_or((0, 0.0, 0.0), |previous| lengths[previous]);
        let from_local = if from_segment == segment {
            from_local
        } else {
            0.0
        };
        let share = if length > from_length {
            (wanted - from_length) / (length - from_length)
        } else {
            1.0
        };
        point(segment, from_local + (local - from_local) * share)
    }
}

/// Uniform Catmull-Rom point between `points[1]` and `points[2]`.
fn catmull_rom(points: [Point; 4], local: f64) -> Point {
    let (squared, cubed) = (local * local, local * local * local);
    let blend = |values: [f64; 4]| {
        0.5 * (2.0 * values[1]
            + (values[2] - values[0]) * local
            + (2.0 * values[0] - 5.0 * values[1] + 4.0 * values[2] - values[3]) * squared
            + (3.0 * values[1] - values[0] - 3.0 * values[2] + values[3]) * cubed)
    };
    Point::new(
        blend(points.map(|point| point.x)),
        blend(points.map(|point| point.y)),
    )
}
