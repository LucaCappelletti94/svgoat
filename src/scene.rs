//! The [`Scene`] trait and the standard compositor behind [`SceneBuilder`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::animation::{
    Animation, AnimationContext, Overlay, OverlaySource, Placement, Showing, StateChange,
    StepOutput, Target, TargetPath, TargetPoint, parse_easing,
};
use crate::asset::{
    Asset, AssetInfo, GEOMETRY, PaintedHull, Part, covering_outlines, divide_strokes,
    local_transform, paint_attributes, shape_hull, stretch_strokes, width_within,
};
use crate::camera::{self, CAMERA_ID, CLIP_ID, CameraSpec, DEPTH_ID, FIXED_ID, Shots};
use crate::cast::{Cast, Drawn, DrawnInstance, Fit, Placeholder, Redraw};
use crate::compile::{self, RenderCtx, Repeat};
use crate::composite::{self, Act};
use crate::connector::{Connector, ControlPoint, Dashes, Fill, Width};
use crate::diagnostic::{
    BuildError, Built, CameraError, DepthError, Diagnostic, DiagnosticCode, Location,
    MechanicsError, PlaceError, ReleaseError, Severity,
};
use crate::geom::{
    Affine, Ellipse, Point, Rect, ViewBox, clip_convex, convex_hull, misses, within,
};
use crate::grains::{Grains, Heap};
use crate::light::Light;
use crate::liquid::{
    Carried, Deposit, Extract, LIQUID_PART, Liquid, LiquidError, Mixed, Moment, Opening, Repaint,
    Sediment, Sloshed, Sloshing, Surface, Swing, Tool, Uptake, Vessel, area, asked, covered,
    covering, veil, vessel_of,
};
use crate::mechanics::{Bodies, Mechanics};
use crate::params::{ParamValue, Params, Value, Values, substitute};
use crate::registry::Registry;
use crate::state::{CameraState, InstanceState, OverlayState, PartState, SceneState};
use crate::stdlib::timed::ON_SEAT;
use crate::theme::{INK, Paint, PaintError, Theme};
use crate::time::{Easing, fmt_num};
use crate::timeline::{
    Basis, Channel, Contour, Key, Outline, Pose, Prop, Strokes, Timeline, Track,
};
use crate::xml::{Element, Node, Svg};

mod bodies;
mod covered;
mod grains;
mod hectic;
mod lights;
mod needs;
mod pacing;
mod places;
mod stated;
mod timing;

use bodies::{FRAGMENT, Kept, Model, PULL, WIND, bend};
use grains::ADD_GRAINS;
use pacing::HOLD;
pub use places::{Aligned, Position};

/// A playable, chainable unit.
pub trait Scene: Send + Sync {
    /// Identifier, unique within a procedure.
    fn id(&self) -> &str;
    /// Visible area.
    fn view_box(&self) -> ViewBox;
    /// Length.
    fn duration(&self) -> Duration;
    /// What is on screen at the first frame.
    fn entry_state(&self) -> &SceneState;
    /// What is on screen at the last frame.
    fn exit_state(&self) -> &SceneState;
    /// The composed content, for sequencing and frame rendering.
    fn timeline(&self) -> &Timeline;
    /// Camera track identifier in [`Scene::timeline`] at entry.
    fn entry_camera_track(&self) -> Cow<'_, str> {
        Cow::Borrowed(CAMERA_ID)
    }
    /// Camera track identifier in [`Scene::timeline`] at exit.
    fn exit_camera_track(&self) -> Cow<'_, str> {
        self.entry_camera_track()
    }
    /// Track identifier in [`Scene::timeline`] of `instance`, visible at exit.
    fn exit_instance_track<'name>(&self, instance: &'name str) -> Cow<'name, str> {
        Cow::Borrowed(instance)
    }
    /// Step id and description, values already filled in.
    fn caption(&self) -> Option<&Caption> {
        None
    }
    /// Registry names of every asset drawn, for the caller's version records.
    fn assets_used(&self) -> Vec<&str>;
    /// Its instances with their drawings, when it has a data description, those a step or a
    /// break makes included.
    fn instances(&self) -> &[DrawnInstance] {
        &[]
    }
    /// Number of SVG elements.
    fn element_count(&self) -> usize {
        self.timeline().root.count()
    }
    /// The steps that built it, when it has a data description.
    fn steps(&self) -> &[StepSpec] {
        &[]
    }
    /// Pause and fade between iterations of an infinite repeat, `None` when the loop is seamless.
    fn seam(&self) -> Option<Seam> {
        None
    }
    /// Animated SVG whose names start with the options' prefix and this scene's id.
    fn render(&self, options: &RenderCtx) -> Svg {
        let identifier = self.id();
        let valid = valid_id(identifier);
        let identifier_length = if valid {
            identifier.len()
        } else {
            1 + identifier.len() * 2
        };
        let mut prefix = String::with_capacity(options.prefix.len() + identifier_length + 2);
        prefix.push_str(&options.prefix);
        if valid {
            prefix.push_str(identifier);
        } else {
            prefix.push('_');
            for byte in identifier.bytes() {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                prefix.push(char::from(HEX[usize::from(byte >> 4)]));
                prefix.push(char::from(HEX[usize::from(byte & 15)]));
            }
        }
        prefix.push_str("--");
        let mut options = RenderCtx {
            prefix,
            ..options.clone()
        };
        match self.seam() {
            Some(seam) if options.repeat == Repeat::Infinite => {
                let poster = options.poster.unwrap_or(self.timeline().duration);
                options.poster = Some(seam.fade.as_secs_f64() + poster);
                compile::animated(&seamed(self.timeline(), seam), &options)
            }
            _ => compile::animated(self.timeline(), &options),
        }
    }
}

/// Fade group id whose `--` separates it from instance ids.
const SEAM_ID: &str = "scene--seam";

/// Wraps an iteration with a fade in, a final-frame hold and a fade out.
fn seamed(timeline: &Timeline, seam: Seam) -> Timeline {
    let fade = seam.fade.as_secs_f64();
    let end = fade + timeline.duration + seam.hold.as_secs_f64();
    let mut looped = timeline.clone();
    looped.shift(fade);
    looped.duration = end + fade;
    let mut group = Element::new("g").with("id", SEAM_ID);
    group.children = std::mem::take(&mut looped.root.children);
    looped.root.push(group);
    if fade > 0.0 {
        let mut track = Track::new(Point::default());
        track.channels.push(Channel::new(
            Prop::Opacity,
            Basis::Relative,
            vec![
                Key::new(0.0, 0.0),
                Key::new(fade, 1.0),
                Key::new(end, 1.0),
                Key::new(end + fade, 0.0),
            ],
        ));
        looped.tracks.insert(SEAM_ID.to_owned(), track);
    }
    looped
}

/// An instance attached over the mouth of a container, which it shuts while on its seat in some of
/// its states.
struct Closing {
    index: usize,
    /// Whether the state it shows from each time on shuts the mouth, latest first.
    shut: Vec<(f64, bool)>,
}

/// Whether one of `closures` sits on its seat in a state that shuts at a time, as `pose` poses it.
fn seated<'s>(
    closures: &'s [Closing],
    pose: &'s dyn Fn(&Slot, f64) -> Pose,
) -> impl Fn(f64) -> bool + 's {
    move |time: f64| {
        closures.iter().any(|closure| {
            let shut = closure.shut.iter().find(|(from, _)| *from <= time);
            shut.is_some_and(|&(_, shut)| shut) && {
                let seat = pose(&Slot::Root(closure.index), time);
                libm::hypot(seat.translate_x, seat.translate_y) < ON_SEAT
            }
        })
    }
}

/// What an infinitely repeated scene inserts between its last frame and its first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seam {
    /// Time the last frame stays on screen.
    #[serde(with = "crate::time::seconds")]
    pub hold: Duration,
    /// Length of the fade out after the hold and of the fade in that starts the next iteration.
    #[serde(with = "crate::time::seconds")]
    pub fade: Duration,
}

/// How long a scene may show nothing new, how long it holds what a step tells and how briefly,
/// how fast and how crowded it may tell before its build warns, beyond the spans of its `hold`
/// steps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Allowances {
    /// Longest stretch in which nothing the camera shows changes.
    #[serde(with = "crate::time::seconds")]
    pub rest: Duration,
    /// Longest stretch of motion showing only pictures the scene showed before.
    #[serde(with = "crate::time::seconds")]
    pub recurrence: Duration,
    /// Least time after a step that tells something before a step plays elsewhere on the frame
    /// or the camera moves.
    #[serde(with = "crate::time::seconds")]
    pub grace: Duration,
    /// Least time after a step that tells something before a step plays on what it moves, what
    /// carries that or what that carries.
    #[serde(with = "crate::time::seconds")]
    pub followed_grace: Duration,
    /// Characters a second a viewer reads of the text a step shows.
    pub reading_speed: f64,
    /// Least time the text a step shows stays before the next step plays.
    #[serde(with = "crate::time::seconds")]
    pub least_reading: Duration,
    /// Least time a step that tells something lasts, a step taking no time counting only when it
    /// makes something jump.
    #[serde(with = "crate::time::seconds")]
    pub least_step: Duration,
    /// Fastest a drawing that tells something crosses the screen over a tenth of a second, in
    /// widths of the view a second.
    pub top_speed: f64,
    /// Longest two steps that tell something on instances holding no focus in common play at
    /// once.
    #[serde(with = "crate::time::seconds")]
    pub handoff: Duration,
    /// Largest share of a readable mark another drawing may cover.
    pub cover_share: f64,
    /// Longest a drawing may cover more of a readable mark than `cover_share`.
    #[serde(with = "crate::time::seconds")]
    pub cover_time: Duration,
}

impl Default for Allowances {
    fn default() -> Self {
        Self {
            rest: Duration::from_millis(500),
            recurrence: Duration::from_millis(500),
            grace: Duration::from_millis(500),
            followed_grace: Duration::from_millis(300),
            reading_speed: 20.0,
            least_reading: Duration::from_secs(5) / 6,
            least_step: Duration::from_millis(300),
            top_speed: 1.0,
            handoff: Duration::from_millis(300),
            cover_share: 0.05,
            cover_time: Duration::from_millis(100),
        }
    }
}

fn is_default_allowances(allowances: &Allowances) -> bool {
    *allowances == Allowances::default()
}

/// Step id and one-line description, drawn bottom-left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Caption {
    /// Step id, such as `A1`.
    pub step: String,
    /// One-line description; may contain `{key}` tokens standing for values.
    pub text: String,
}

/// One asset placed in a scene.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag states an independent property of the instance"
)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceSpec {
    /// Instance id, `[a-z][a-z0-9-]*`; scenes chain by matching ids.
    pub id: String,
    /// What it is drawn by.
    #[serde(flatten)]
    pub drawn: Drawn,
    /// Where the asset origin, or the anchors it is `aligned` by, start.
    pub at: Position,
    /// Anchors of its own drawing that `at` places instead of the origin, posed as it starts.
    #[serde(default, skip_serializing_if = "Aligned::is_origin")]
    pub aligned: Aligned,
    /// Uniform scale of the drawing and of what it holds or carries, on top of the size `fit`
    /// gives the drawing alone.
    #[serde(default = "one")]
    pub scale: f64,
    /// Room the drawing filling its placeholder is resized to, its own size when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<Fit>,
    /// Initial state; the asset default when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Colour slot → role token, such as `liquid` → `solvent`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<String, String>,
    /// Part → initial pose, composed with every animation of that part.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartState>,
    /// Initial pose of the whole instance about its pivot, composed with every animation of it.
    #[serde(default, skip_serializing_if = "is_drawn")]
    pub pose: PartState,
    /// Parent instance and anchor it rides on, drawn over the parent and following every motion of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<Attach>,
    /// Container it is drawn inside, between the container's back and its `front`, clipped by its
    /// `inside` shape and following every motion of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<String>,
    /// Role its `ink` paints and tints take, the binding where it rides when attached and unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Part → role its `ink` takes, the innermost binding winning in nested parts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub part_roles: BTreeMap<String, String>,
    /// Parts released in an earlier scene, hidden with their `stump-NAME` groups shown.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub released: BTreeSet<String>,
    /// Comes into the frame, so before it is first wholly inside it may lie past the view box while
    /// wholly outside it or moving closer to fitting at every sample.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enters: bool,
    /// Leaves the frame, so after it is last wholly inside it may lie past the view box while
    /// wholly outside it or moving further out at every sample.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exits: bool,
    /// Draws its strokes in proportion to the size it is shown at, under its `scale`, the scales
    /// of what carries it and every camera zoom, where they otherwise keep on the screen the width
    /// they are drawn with, or the one its `fit` gives them. What rides on it or lies inside it
    /// keeps its own choice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strokes_follow_size: bool,
    /// Drawn in the frame's own units over everything the camera moves, so it keeps its place and
    /// its stroke widths on the screen whatever the camera does. What rides on it or lies inside it
    /// is fixed with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    /// How far away it lies, 1 when absent. The camera moves it on the screen by the inverse of
    /// this, so a far one passes slowly and a near one fast, and zooms on it as on any other. Its
    /// place is where it shows while the camera frames the whole view box. What rides on it or
    /// lies inside it takes its depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// How the liquid of its `liquid` part answers the motion of the instance, when that part
    /// sits in a clip that keeps it inside the container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liquid: Option<Liquid>,
    /// How its liquid moves at the start, as the scene it continues leaves it, at rest when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<Swing>,
    /// Where the solid its liquid carries lies at the start, as the scene it continues leaves
    /// it, afloat in all of the liquid when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sediment: Option<Sediment>,
    /// How its parts answer gravity, wind, contacts and the motion the scene keys, its parts
    /// moving only as steps key them when absent. A mass of grains takes the default mechanics
    /// when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Mechanics>,
    /// How its bodies move at the start, as the scene it continues leaves them, at rest in the
    /// drawing when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<Bodies>,
    /// Makes it a mass of grains, each drawn as its asset, moved by its mechanics or by the
    /// default ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grains: Option<Grains>,
    /// Where its grains lie and how they move at the start, as the scene it continues leaves
    /// them, packed into its container from the floor up or around its origin when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<Heap>,
    /// Convex outline in asset units of the piece of its drawing it shows, as a broken body left
    /// it, the whole drawing when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<Vec<[f64; 2]>>,
    /// Instances whose readable marks it may draw over, as a hand that takes a vial by its label.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub covers: BTreeSet<String>,
    /// Instance the stream leaving it is drawn directly beneath, itself allowed, over every
    /// instance the camera moves when absent. Beneath one that rides on or lies inside another is
    /// beneath the free instance that carries it. The stream keeps the depth of what it leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_under: Option<String>,
}

/// Where an instance is attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    /// Parent instance id.
    pub to: String,
    /// Anchor of the parent's asset the origin sits on. An anchor inside a part rides that part.
    pub anchor: String,
}

fn is_drawn(pose: &PartState) -> bool {
    *pose == PartState::default()
}

fn one() -> f64 {
    1.0
}

impl InstanceSpec {
    /// Places what fills `placeholder` at `at` with scale 1 and its default state.
    #[must_use]
    pub fn placeholder(
        id: impl Into<String>,
        placeholder: impl Into<Placeholder>,
        at: impl Into<Position>,
    ) -> Self {
        Self::drawn(id, Drawn::Placeholder(placeholder.into()), at)
    }

    /// Places the drawing of `redraw` at `at` with scale 1 and its default state.
    #[must_use]
    pub fn redraw(id: impl Into<String>, redraw: Redraw, at: impl Into<Position>) -> Self {
        Self::drawn(id, Drawn::Redraw(redraw), at)
    }

    /// Places `drawing`, which stands for nothing recorded, at `at` with scale 1 and its default
    /// state.
    #[must_use]
    pub fn scene(
        id: impl Into<String>,
        drawing: impl Into<String>,
        at: impl Into<Position>,
    ) -> Self {
        Self::drawn(id, Drawn::Scene(drawing.into()), at)
    }

    fn drawn(id: impl Into<String>, drawn: Drawn, at: impl Into<Position>) -> Self {
        Self {
            id: id.into(),
            drawn,
            at: at.into(),
            aligned: Aligned::default(),
            scale: 1.0,
            fit: None,
            state: None,
            slots: BTreeMap::new(),
            parts: BTreeMap::new(),
            pose: PartState::default(),
            attach: None,
            inside: None,
            role: None,
            part_roles: BTreeMap::new(),
            released: BTreeSet::new(),
            enters: false,
            exits: false,
            strokes_follow_size: false,
            fixed: false,
            depth: None,
            liquid: None,
            swing: None,
            sediment: None,
            mechanics: None,
            bodies: None,
            grains: None,
            heap: None,
            piece: None,
            covers: BTreeSet::new(),
            stream_under: None,
        }
    }

    /// Resizes what fills its placeholder to the room of `fit`.
    #[must_use]
    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = Some(fit);
        self
    }

    /// Places its own `anchor` horizontally in place of its origin.
    #[must_use]
    pub fn aligned_x(mut self, anchor: impl Into<String>) -> Self {
        self.aligned.x = Some(anchor.into());
        self
    }

    /// Places its own `anchor` vertically in place of its origin.
    #[must_use]
    pub fn aligned_y(mut self, anchor: impl Into<String>) -> Self {
        self.aligned.y = Some(anchor.into());
        self
    }

    /// Lets it draw over the readable marks of instance `covered`.
    #[must_use]
    pub fn covers(mut self, covered: impl Into<String>) -> Self {
        self.covers.insert(covered.into());
        self
    }

    /// Draws the stream leaving it directly beneath `instance`, or beneath what carries that.
    #[must_use]
    pub fn stream_under(mut self, instance: impl Into<String>) -> Self {
        self.stream_under = Some(instance.into());
        self
    }

    /// Lets it lie past the view box while it moves in, until it is first wholly inside.
    #[must_use]
    pub fn enters(mut self) -> Self {
        self.enters = true;
        self
    }

    /// Lets it lie past the view box while it moves out, after it is last wholly inside.
    #[must_use]
    pub fn exits(mut self) -> Self {
        self.exits = true;
        self
    }

    /// Draws its strokes in proportion to the size it is shown at.
    #[must_use]
    pub fn strokes_follow_size(mut self) -> Self {
        self.strokes_follow_size = true;
        self
    }

    /// Draws it in the frame's own units over everything the camera moves.
    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    /// Moves it by `1 / depth` of what the camera moves the rest.
    #[must_use]
    pub fn depth(mut self, depth: f64) -> Self {
        self.depth = Some(depth);
        self
    }

    /// Its depth, stated or not.
    fn shown_depth(&self) -> f64 {
        self.depth.unwrap_or(1.0)
    }

    /// Sets the scale.
    #[must_use]
    pub fn scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    /// Sets the initial state.
    #[must_use]
    pub fn state(mut self, state: impl Into<String>) -> Self {
        self.state = Some(state.into());
        self
    }

    /// Binds a colour slot to a role token.
    #[must_use]
    pub fn slot(mut self, slot: impl Into<String>, role: impl Into<String>) -> Self {
        self.slots.insert(slot.into(), role.into());
        self
    }

    /// Starts `part` at `pose`, such as a liquid already partly drained by an earlier scene.
    #[must_use]
    pub fn part(mut self, part: impl Into<String>, pose: PartState) -> Self {
        self.parts.insert(part.into(), pose);
        self
    }

    /// Starts the whole instance at `pose`, such as turned or half faded.
    #[must_use]
    pub fn pose(mut self, pose: PartState) -> Self {
        self.pose = pose;
        self
    }

    /// Sets how the liquid of its `liquid` part answers its motion.
    #[must_use]
    pub fn liquid(mut self, liquid: Liquid) -> Self {
        self.liquid = Some(liquid);
        self
    }

    /// Moves its parts as bodies on sprung joints under gravity, wind and contacts.
    #[must_use]
    pub fn mechanics(mut self, mechanics: Mechanics) -> Self {
        self.mechanics = Some(mechanics);
        self
    }

    /// Starts its bodies moving as `bodies` says.
    #[must_use]
    pub fn bodies(mut self, bodies: Bodies) -> Self {
        self.bodies = Some(bodies);
        self
    }

    /// Makes it a mass of grains, each drawn as its asset.
    #[must_use]
    pub fn grains(mut self, grains: Grains) -> Self {
        self.grains = Some(grains);
        self
    }

    /// Starts its grains where and as `heap` says.
    #[must_use]
    pub fn heap(mut self, heap: Heap) -> Self {
        self.heap = Some(heap);
        self
    }

    /// Attaches it at `anchor` of instance `to`, its `at` becoming the offset from that anchor.
    #[must_use]
    pub fn attach(mut self, to: impl Into<String>, anchor: impl Into<String>) -> Self {
        self.attach = Some(Attach {
            to: to.into(),
            anchor: anchor.into(),
        });
        self
    }

    /// Draws it inside instance `container`, its `at` becoming the offset from the container's
    /// `inside` anchor.
    #[must_use]
    pub fn inside(mut self, container: impl Into<String>) -> Self {
        self.inside = Some(container.into());
        self
    }

    /// Turns its `ink` into `role`, tints following.
    #[must_use]
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// Turns the `ink` of `part` into `role`, tints following.
    #[must_use]
    pub fn part_role(mut self, part: impl Into<String>, role: impl Into<String>) -> Self {
        self.part_roles.insert(part.into(), role.into());
        self
    }
}

/// One animation applied to targets over a time span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepSpec {
    /// Registry name of the animation.
    pub animation: String,
    /// Instance ids, in the order the animation expects.
    pub targets: Vec<String>,
    /// Parameters.
    #[serde(default, skip_serializing_if = "is_empty_params")]
    pub params: Params,
    /// Start in seconds.
    pub start: f64,
    /// End in seconds.
    pub end: f64,
    /// Whether it only keeps the picture consistent and pleasant, so it ends no rest and owes no
    /// grace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aesthetic: bool,
    /// Characters of text it shows, in place of those it brings into view on what it moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub characters: Option<usize>,
}

fn is_empty_params(params: &Params) -> bool {
    params.0.is_empty()
}

/// How a value is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub enum DisplayStyle {
    /// Instrument readout, asset `lcd`.
    Lcd,
    /// Dial with needle, asset `dial`; the needle sweeps from `min` to `max`.
    Dial {
        /// Value at the left end.
        min: f64,
        /// Value at the right end.
        max: f64,
    },
    /// Label next to the object, asset `tag`.
    Tag,
}

impl DisplayStyle {
    /// Registry name of the display asset.
    #[must_use]
    pub fn asset_name(&self) -> &'static str {
        match self {
            Self::Lcd => "lcd",
            Self::Dial { .. } => "dial",
            Self::Tag => "tag",
        }
    }
}

/// A named value drawn on or next to an instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplaySpec {
    /// Value key, such as `oven.temperature`.
    pub key: String,
    /// Unit text.
    #[serde(default)]
    pub unit: String,
    /// Drawing style.
    pub style: DisplayStyle,
    /// Instance carrying the display; scene level when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Anchor on the instance, `display` by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// Scene position when there is no instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// Size relative to the display asset.
    #[serde(default = "one")]
    pub scale: f64,
}

impl DisplaySpec {
    /// Anchor of the instance it is drawn at.
    fn anchor(&self) -> &str {
        self.anchor.as_deref().unwrap_or("display")
    }
}

/// A scene as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSpec {
    /// Identifier.
    pub id: String,
    /// Visible area.
    pub view_box: ViewBox,
    /// Length in seconds.
    #[serde(with = "crate::time::seconds")]
    pub duration: Duration,
    /// Caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<Caption>,
    /// Id of the scene whose last frame this one starts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<String>,
    /// Instances of the continued scene to leave out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    /// Instances in drawing order, after those continued, replacing a continued one of the same id.
    #[serde(default)]
    pub instances: Vec<InstanceSpec>,
    /// Steps; order among equal start times is kept.
    #[serde(default)]
    pub steps: Vec<StepSpec>,
    /// Named points a point param takes as `mark:NAME`, so a composite works in every scene
    /// defining the marks it names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, [f64; 2]>,
    /// Entry framing, else that of the continued scene's last frame, else the whole view box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraSpec>,
    /// Values drawn on or next to instances.
    #[serde(default)]
    pub displays: Vec<DisplaySpec>,
    /// Lights, `None` taking those the continued scene ends with, else none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<Vec<Light>>,
    /// Element count above which the build warns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_limit: Option<usize>,
    /// Pause and fade between iterations of an infinite repeat, skipped when the scene ends where it
    /// starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam: Option<Seam>,
    /// How long it may rest or recur and how long it leaves what a step tells before its build
    /// warns.
    #[serde(default, skip_serializing_if = "is_default_allowances")]
    pub allowances: Allowances,
}

/// Element limit when a scene sets none.
pub const DEFAULT_ELEMENT_LIMIT: usize = 600;

/// Builds a [`StandardScene`] from instances and steps, validating in [`SceneBuilder::build`].
pub struct SceneBuilder<'a> {
    spec: SceneSpec,
    registry: &'a Registry,
    theme: &'a Theme,
    values: Option<&'a Values>,
    cast: Option<&'a Cast>,
    previous: Option<&'a StandardScene>,
}

impl<'a> SceneBuilder<'a> {
    /// An empty scene.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        view_box: ViewBox,
        duration: Duration,
        registry: &'a Registry,
        theme: &'a Theme,
    ) -> Self {
        Self::from_spec(
            SceneSpec {
                id: id.into(),
                view_box,
                duration,
                caption: None,
                continues: None,
                remove: Vec::new(),
                instances: Vec::new(),
                steps: Vec::new(),
                marks: BTreeMap::new(),
                camera: None,
                lights: None,
                displays: Vec::new(),
                element_limit: None,
                seam: None,
                allowances: Allowances::default(),
            },
            registry,
            theme,
        )
    }

    /// A scene from loaded data.
    #[must_use]
    pub fn from_spec(spec: SceneSpec, registry: &'a Registry, theme: &'a Theme) -> Self {
        Self {
            spec,
            registry,
            theme,
            values: None,
            cast: None,
            previous: None,
        }
    }

    /// Values by key.
    #[must_use]
    pub fn values(mut self, values: &'a Values) -> Self {
        self.values = Some(values);
        self
    }

    /// Starts from the last frame of `previous`, keeping every instance still visible there.
    #[must_use]
    pub fn continues(mut self, previous: &'a StandardScene) -> Self {
        self.spec.continues = Some(previous.spec.id.clone());
        self.previous = Some(previous);
        self
    }

    /// Leaves out an instance of the continued scene.
    #[must_use]
    pub fn remove(mut self, id: impl Into<String>) -> Self {
        self.spec.remove.push(id.into());
        self
    }

    /// Sets the caption.
    #[must_use]
    pub fn caption(mut self, step: impl Into<String>, text: impl Into<String>) -> Self {
        self.spec.caption = Some(Caption {
            step: step.into(),
            text: text.into(),
        });
        self
    }

    /// Fills the placeholders of the scene, those of the instances it takes over from a continued
    /// one included.
    #[must_use]
    pub fn cast(mut self, cast: &'a Cast) -> Self {
        self.cast = Some(cast);
        self
    }

    /// Places what fills `placeholder` at `at` with default scale and state.
    #[must_use]
    pub fn placeholder(
        self,
        id: impl Into<String>,
        placeholder: impl Into<Placeholder>,
        at: impl Into<Position>,
    ) -> Self {
        self.instance_spec(InstanceSpec::placeholder(id, placeholder, at))
    }

    /// Places the drawing of `redraw` at `at` with default scale and state.
    #[must_use]
    pub fn redraw(self, id: impl Into<String>, redraw: Redraw, at: impl Into<Position>) -> Self {
        self.instance_spec(InstanceSpec::redraw(id, redraw, at))
    }

    /// Places `drawing`, which stands for nothing recorded, at `at` with default scale and state.
    #[must_use]
    pub fn scene(
        self,
        id: impl Into<String>,
        drawing: impl Into<String>,
        at: impl Into<Position>,
    ) -> Self {
        self.instance_spec(InstanceSpec::scene(id, drawing, at))
    }

    /// Adds an instance.
    #[must_use]
    pub fn instance_spec(mut self, instance: InstanceSpec) -> Self {
        self.spec.instances.push(instance);
        self
    }

    /// Adds a step from `start` to `end` seconds.
    #[must_use]
    pub fn step(
        self,
        animation: impl Into<String>,
        targets: &[&str],
        start: f64,
        end: f64,
        params: Params,
    ) -> Self {
        self.step_spec(StepSpec {
            animation: animation.into(),
            targets: targets.iter().map(|target| (*target).to_owned()).collect(),
            params,
            start,
            end,
            aesthetic: false,
            characters: None,
        })
    }

    /// Adds a step from `start` to `end` seconds that only keeps the picture consistent and
    /// pleasant, so it ends no rest and owes no grace.
    #[must_use]
    pub fn aesthetic_step(
        self,
        animation: impl Into<String>,
        targets: &[&str],
        start: f64,
        end: f64,
        params: Params,
    ) -> Self {
        self.step_spec(StepSpec {
            animation: animation.into(),
            targets: targets.iter().map(|target| (*target).to_owned()).collect(),
            params,
            start,
            end,
            aesthetic: true,
            characters: None,
        })
    }

    /// Adds `step`.
    #[must_use]
    pub fn step_spec(mut self, step: StepSpec) -> Self {
        self.spec.steps.push(step);
        self
    }

    /// Names point `at`, which a point param then takes as `mark:NAME`.
    #[must_use]
    pub fn mark(mut self, name: impl Into<String>, at: [f64; 2]) -> Self {
        self.spec.marks.insert(name.into(), at);
        self
    }

    /// Opens on `target`'s `anchor-focus`, or else its box centre, at `zoom`, 1 showing the whole
    /// view box.
    #[must_use]
    pub fn camera(mut self, target: impl Into<String>, zoom: f64) -> Self {
        self.spec.camera = Some(CameraSpec {
            target: target.into(),
            zoom,
        });
        self
    }

    /// Adds `light` to the lights of the scene.
    #[must_use]
    pub fn light(mut self, light: Light) -> Self {
        self.spec.lights.get_or_insert_with(Vec::new).push(light);
        self
    }

    /// Adds a value display.
    #[must_use]
    pub fn display(mut self, display: DisplaySpec) -> Self {
        self.spec.displays.push(display);
        self
    }

    /// Sets the element count above which the build warns.
    #[must_use]
    pub fn element_limit(mut self, limit: usize) -> Self {
        self.spec.element_limit = Some(limit);
        self
    }

    /// Holds the last frame for `hold` and fades through `fade` between iterations of an infinite
    /// repeat.
    #[must_use]
    pub fn seam(mut self, hold: Duration, fade: Duration) -> Self {
        self.spec.seam = Some(Seam { hold, fade });
        self
    }

    /// Sets how long the scene may rest or recur and how long it leaves what a step tells before
    /// its build warns.
    #[must_use]
    pub fn allowances(mut self, allowances: Allowances) -> Self {
        self.spec.allowances = allowances;
        self
    }

    /// Composes and checks the scene.
    ///
    /// # Errors
    /// [`BuildError`] for unknown names, missing parts, invalid spans or ids, colours outside the theme,
    /// animations that reject their input, placeholders the cast does not fill or fills with
    /// drawings lacking what the scene needs, paints and materials the theme or the registry cannot
    /// give, redraws that do not fit, a continued scene not given and a removal of an instance it
    /// does not end with.
    pub fn build(self) -> Result<Built<StandardScene>, BuildError> {
        let spec = self.resolved()?;
        let inherited = self
            .previous
            .filter(|_| spec.continues.is_some())
            .and_then(|previous| previous.exit.camera);
        let empty = Cast::new();
        let cast = self.cast.unwrap_or(&empty);
        let drawings = spec.resolve(cast, self.registry)?;
        let reader = stated::Reader {
            scene: &spec.id,
            cast,
            registry: self.registry,
            theme: self.theme,
        };
        let ratios = spec.ratios(cast, self.registry)?;
        let sized: Vec<Option<Registry>> = drawings
            .iter()
            .zip(&ratios)
            .map(|(drawing, &ratio)| {
                let whole = self.registry.named_whole(drawing);
                let (name, asset) = whole.filter(|_| ratio.total_cmp(&1.0).is_ne())?;
                Some(Registry::of_sized(name, asset, ratio))
            })
            .collect();
        let drawings: Vec<Fitted<'_>> = drawings
            .into_iter()
            .zip(ratios)
            .zip(&sized)
            .map(|((name, ratio), sized)| Fitted {
                name,
                ratio,
                registry: sized.as_ref().unwrap_or(self.registry),
            })
            .collect();
        let read = reader.read(&spec)?;
        Compositor::new(&read, &drawings, reader, self.values)?.run(spec.clone(), inherited)
    }

    /// The spec with the instances of the continued scene filled in.
    fn resolved(&self) -> Result<SceneSpec, BuildError> {
        let mut spec = self.spec.clone();
        let unknown_removal = |spec: &SceneSpec, id: String| BuildError::UnknownRemoval {
            scene: spec.id.clone(),
            id,
        };
        let previous = match (&spec.continues, self.previous) {
            (None, _) => {
                return match spec.remove.first() {
                    Some(id) => Err(unknown_removal(&spec, id.clone())),
                    None => Ok(spec),
                };
            }
            (Some(continues), None) => {
                return Err(BuildError::MissingPredecessor {
                    scene: spec.id,
                    continues: continues.clone(),
                });
            }
            (Some(_), Some(previous)) => previous,
        };
        if spec.lights.is_none() {
            spec.lights = Some(lights::stated(&previous.exit.lights));
        }
        let mut instances = previous.continued.clone();
        for id in &spec.remove {
            let Some(index) = instances.iter().position(|instance| &instance.id == id) else {
                return Err(unknown_removal(&spec, id.clone()));
            };
            instances.remove(index);
        }
        let mut replaced = vec![false; instances.len()];
        for instance in std::mem::take(&mut spec.instances) {
            match instances
                .iter()
                .zip(&replaced)
                .position(|(inherited, done)| !done && inherited.id == instance.id)
            {
                Some(index) => {
                    replaced[index] = true;
                    instances[index] = instance;
                }
                None => instances.push(instance),
            }
        }
        spec.instances = instances;
        Ok(spec)
    }
}

/// The scene [`SceneBuilder`] produces.
#[derive(Debug, Clone)]
pub struct StandardScene {
    spec: SceneSpec,
    timeline: Timeline,
    entry: SceneState,
    exit: SceneState,
    assets_used: Vec<String>,
    instances: Vec<DrawnInstance>,
    caption: Option<Caption>,
    /// Its instances visible at the last frame, placed and posed as they are there.
    continued: Vec<InstanceSpec>,
}

impl StandardScene {
    /// The description it was built from, with the instances of the scene it continues filled in.
    #[must_use]
    pub fn spec(&self) -> &SceneSpec {
        &self.spec
    }
}

impl Scene for StandardScene {
    fn id(&self) -> &str {
        &self.spec.id
    }

    fn view_box(&self) -> ViewBox {
        self.spec.view_box
    }

    fn duration(&self) -> Duration {
        self.spec.duration
    }

    fn entry_state(&self) -> &SceneState {
        &self.entry
    }

    fn exit_state(&self) -> &SceneState {
        &self.exit
    }

    fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    fn caption(&self) -> Option<&Caption> {
        self.caption.as_ref()
    }

    fn assets_used(&self) -> Vec<&str> {
        self.assets_used.iter().map(String::as_str).collect()
    }

    fn instances(&self) -> &[DrawnInstance] {
        &self.instances
    }

    fn steps(&self) -> &[StepSpec] {
        &self.spec.steps
    }

    fn seam(&self) -> Option<Seam> {
        self.spec
            .seam
            .filter(|_| !self.entry.diff(&self.exit, 1e-9).is_empty())
    }
}

/// Where a channel goes, across all steps.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Root(usize),
    Part(usize, String),
    Overlay(usize),
}

/// Scene slot of a step's target path; a path past the step's targets maps to `usize::MAX`.
fn slot_for(indices: &[usize], overlay_base: usize, path: &TargetPath) -> Slot {
    match path {
        TargetPath::Root(index) => Slot::Root(indices.get(*index).copied().unwrap_or(usize::MAX)),
        TargetPath::Part(index, name) => Slot::Part(
            indices.get(*index).copied().unwrap_or(usize::MAX),
            name.clone(),
        ),
        TargetPath::Overlay(overlay) => Slot::Overlay(overlay_base + overlay),
    }
}

/// Rotates a dial's `part-needle` to `value` on a 240° sweep from `min` to `max`.
fn point_needle(dial: &mut Element, asset: &dyn Asset, value: Option<&Value>, min: f64, max: f64) {
    let Some(needle) = asset.info().part("needle") else {
        return;
    };
    let fraction = match value {
        Some(Value::Number(number)) if (max - min).abs() > f64::EPSILON => {
            ((number - min) / (max - min)).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    let pivot = needle.pivot;
    let angle = -120.0 + 240.0 * fraction;
    dial.walk_mut(&mut |element| {
        if element.id() == Some("part-needle") {
            let existing = element.get("transform").unwrap_or_default().to_owned();
            element.set(
                "transform",
                format!(
                    "rotate({} {} {}) {existing}",
                    fmt_num(angle),
                    fmt_num(pivot.x),
                    fmt_num(pivot.y)
                ),
            );
        }
    });
}

struct PlacedOverlay {
    overlay: Overlay,
    parent: Option<usize>,
    /// Stable across scenes written alike, such as `cold:flask:1` or `display:oven.temperature:1`.
    name: String,
    /// Asset name, or the animation that drew it.
    source: String,
    /// Shown value text.
    text: Option<String>,
    /// Position in the parent's units, or scene units at scene level.
    at: Point,
    scale: f64,
    layer: usize,
    /// Instance each point of a connector lies on, by index.
    joins: Vec<usize>,
    /// Depth it is drawn at when it lies on no instance and beneath none.
    depth: f64,
    /// Instance it is drawn beneath, by index.
    under: Option<usize>,
}

/// Which drawing an instance shows, and how large.
#[derive(Clone)]
struct Fitted<'a> {
    /// Registry name.
    name: String,
    /// How many times as large as registered.
    ratio: f64,
    /// Where `name` and the parts cut out of its drawing are found at that size.
    registry: &'a Registry,
}

impl<'a> Fitted<'a> {
    /// What it names, at its size, for scene `scene`.
    fn asset(&self, scene: &str) -> Result<&'a dyn Asset, BuildError> {
        self.registry
            .asset(&self.name)
            .ok_or_else(|| BuildError::UnknownAsset {
                scene: scene.to_owned(),
                name: self.name.clone(),
            })
    }
}

/// An instance as the compositor places it.
struct Placed<'a> {
    /// Base of its element ids, its id or, for the copy a release leaves in place, `ID--heldN`.
    key: String,
    spec: InstanceSpec,
    drawing: Fitted<'a>,
    /// What `drawing` names, at its size.
    asset: &'a dyn Asset,
    /// Asset units to the parent's units, the scene's or, when attached, the parent's asset units.
    placement: Placement,
    mount: Option<Mount>,
    /// Instance it copies and the instant it is shown from, its liquid going on from there.
    from: Option<(usize, f64)>,
}

#[derive(Default)]
struct SwapTimes {
    appears: Option<f64>,
    disappears: Option<f64>,
}

/// The instance an attached or contained instance rides.
#[derive(Clone)]
struct Mount {
    parent: usize,
    /// Part of the parent drawing the anchor, which carries the instance along.
    part: Option<String>,
    /// The anchor in the parent's asset units.
    anchor: Point,
    /// Whether it is drawn inside the parent rather than attached over it.
    contained: bool,
}

impl Mount {
    /// Mount at `anchor` of instance `parent`, drawn by `info`, absent when it lacks that anchor.
    fn on(info: &AssetInfo, parent: usize, anchor: &str, contained: bool) -> Option<Self> {
        Some(Self {
            parent,
            part: info
                .parts
                .iter()
                .find(|part| part.anchors.iter().any(|name| name == anchor))
                .map(|part| part.name.clone()),
            anchor: info.anchors.get(anchor).copied()?,
            contained,
        })
    }
}

/// A containment transfer, checked once every step is applied.
struct Transfer {
    step: usize,
    animation: &'static str,
    item: String,
    source: usize,
    container: usize,
    /// Part of the container carrying its `inside` anchor.
    part: Option<String>,
    holder: Frame,
    item_opacity: f64,
    start: f64,
    end: f64,
}

/// Scene frame of an instance's parent units, with the scale, rotation and opacity it carries.
#[derive(Clone, Copy)]
struct Frame {
    affine: Affine,
    scale_x: f64,
    scale_y: f64,
    rotate: f64,
    opacity: f64,
}

impl Frame {
    const SCENE: Self = Self {
        affine: Affine::from_matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        scale_x: 1.0,
        scale_y: 1.0,
        rotate: 0.0,
        opacity: 1.0,
    };

    /// This frame moved by `pose` about `pivot` and then by `placement`.
    fn within(self, pose: &Pose, pivot: Point, axis: f64, placement: Option<&Placement>) -> Self {
        let mut affine = self.affine.then(&pose.affine_along(pivot, axis));
        let scale = placement.map_or(1.0, |placement| {
            affine = affine.then(&placement.affine());
            placement.scale
        });
        Self {
            affine,
            scale_x: self.scale_x * scale * pose.scale_x,
            scale_y: self.scale_y * scale * pose.scale_y,
            rotate: self.rotate + pose.rotate,
            opacity: self.opacity * pose.opacity,
        }
    }
}

/// Instance shown through an opening, with the outlines of the opening in the units of its parent.
type Window = (usize, Vec<Vec<Point>>);

/// An instance at one bounds check instant.
struct BoundsSample {
    /// Furthest any painted point lies past an edge of the view box, zero inside.
    overhang: f64,
    /// Opaque enough to be seen.
    shown: bool,
    /// No painted point lies inside the view box.
    outside: bool,
}

impl BoundsSample {
    /// Within the slack the bounds check allows past an edge.
    fn inside(&self) -> bool {
        self.overhang <= 0.5
    }

    /// Lies less far past the edge than `other`, beyond float noise.
    fn closer_than(&self, other: &Self) -> bool {
        self.overhang < other.overhang - 1e-6
    }

    /// Indices of `samples` the bounds check covers. An instance that `enters` is excused before
    /// it first fits while each sample is wholly outside or followed by one closer to fitting, and
    /// one that `exits` mirrors that after it last fits. One that never fits is checked throughout.
    fn checked(samples: &[Self], enters: bool, exits: bool) -> RangeInclusive<usize> {
        let every = 0..=samples.len() - 1;
        let (Some(first), Some(last)) = (
            samples.iter().position(Self::inside),
            samples.iter().rposition(Self::inside),
        ) else {
            return every;
        };
        let start = if enters {
            (0..first)
                .find(|&sample| {
                    !samples[sample].outside && !samples[sample + 1].closer_than(&samples[sample])
                })
                .unwrap_or(first)
        } else {
            0
        };
        let end = if exits {
            (last + 1..samples.len())
                .rev()
                .find(|&sample| {
                    !samples[sample].outside && !samples[sample - 1].closer_than(&samples[sample])
                })
                .unwrap_or(last)
        } else {
            *every.end()
        };
        start..=end
    }
}

struct Compositor<'a> {
    scene: String,
    view_box: ViewBox,
    duration: f64,
    registry: &'a Registry,
    theme: &'a Theme,
    /// Reads the paints its steps name.
    reader: stated::Reader<'a>,
    values: Option<&'a Values>,
    instances: Vec<Placed<'a>>,
    channels: Vec<(Slot, Channel)>,
    states: Vec<StateChange>,
    overlays: Vec<PlacedOverlay>,
    diagnostics: Vec<Diagnostic>,
    assets_used: BTreeSet<String>,
    missing_values: BTreeSet<String>,
    /// Drawing rank of each instance, bottom first, set when composing.
    layers: Vec<usize>,
    /// Parts released by a step, with their instance and the time their stumps show from.
    released: Vec<(usize, String, f64)>,
    swaps: BTreeMap<usize, SwapTimes>,
    /// `place-into` transfers, the container of each standing still throughout.
    transfers: Vec<Transfer>,
    /// Framings over the scene.
    shots: Shots,
    /// `camera` steps, played once every other step has moved its targets.
    camera_steps: Vec<(usize, usize, StepSpec)>,
    /// End of the last `camera` step played.
    camera_end: f64,
    /// Lights the scene states, as `light` steps change them.
    lights: Vec<lights::SceneLight>,
    /// What it keeps of each liquid it simulates.
    liquids: Liquids,
    /// Turns in degrees about the upright axis through the pivot of a part or instance, out of
    /// the drawing.
    whirls: Vec<(Slot, Channel)>,
    /// What the steps ask of the model of bodies and what it gives back.
    model: Model,
    /// Spans of the `hold` steps, in which the scene may rest or recur.
    holds: Vec<(f64, f64)>,
    /// The last run of the model of bodies the steps read, for the next one to go on from.
    kept: RefCell<Option<Kept<'a>>>,
}

/// What the compositor keeps of the liquid of each instance it simulates, keyed by instance.
#[derive(Default)]
struct Liquids {
    /// How it moves at the start and at the end.
    swings: BTreeMap<usize, (Option<Swing>, Option<Swing>)>,
    /// Where the solids it carries lie at the start and at the end.
    sediments: BTreeMap<usize, (Option<Sediment>, Option<Sediment>)>,
    /// The solids it carries at the start and at the end.
    solids: BTreeMap<usize, (Vec<Carried>, Vec<Carried>)>,
    /// The extracts it holds at the start and at the end.
    extracts: BTreeMap<usize, (Vec<Extract>, Vec<Extract>)>,
    /// The liquids of other paints it holds at the end.
    mixes: BTreeMap<usize, Vec<Mixed>>,
    /// Area it holds through the scene while it flows.
    levels: BTreeMap<usize, Level>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !id.contains("--")
        && !id.ends_with('-')
}

/// Whether `id` can name an instance, which excludes the `ovN` names of overlays.
fn usable_id(id: &str) -> bool {
    valid_id(id) && !is_overlay_id(id)
}

/// Whether `id` is the `ovN` name of an overlay.
fn is_overlay_id(id: &str) -> bool {
    id.strip_prefix("ov")
        .is_some_and(|index| index.chars().all(|character| character.is_ascii_digit()))
}

/// Step that swaps an attached instance, or a part, for a free instance at the same pose.
const RELEASE: &str = "release";

/// Step that moves a free instance into a container.
const PLACE_INTO: &str = "place-into";

const CONTAIN: &str = "contain";

/// Step that moves the camera.
const CAMERA: &str = "camera";

/// Default height, in scene units, the lowest point of a placed item clears the mouth by.
const CLEARANCE: f64 = 8.0;

/// Element id of the clip path that keeps contained instance `key` inside its container.
fn clip_id(key: &str) -> String {
    format!("{key}--clip")
}

/// How far the region past a container's mouth reaches, in sizes of the container's view box.
const PAST_MOUTH: f64 = 100.0;

/// Corners in asset units of the region on the far side of the mouth of the container `info`
/// describes from its `inside` anchor, where nothing of the container hides what it holds, absent
/// without both anchors or with them at one point.
fn past_mouth(info: &AssetInfo) -> Option<[Point; 4]> {
    let mouth = *info.anchors.get(MOUTH)?;
    let inside = *info.anchors.get("inside")?;
    let (out_x, out_y) = (mouth.x - inside.x, mouth.y - inside.y);
    let length = libm::hypot(out_x, out_y);
    if length <= 1e-9 {
        return None;
    }
    let reach = PAST_MOUTH * libm::fmaximum_num(info.view_box.width, info.view_box.height) / length;
    let outward = Point::new(out_x * reach, out_y * reach);
    let across = Point::new(-outward.y, outward.x);
    Some([
        Point::new(mouth.x - across.x, mouth.y - across.y),
        Point::new(mouth.x + across.x, mouth.y + across.y),
        Point::new(
            mouth.x + across.x + outward.x,
            mouth.y + across.y + outward.y,
        ),
        Point::new(
            mouth.x - across.x + outward.x,
            mouth.y - across.y + outward.y,
        ),
    ])
}

/// Offsets of the corners of the octagon circumscribing `ellipse`, its sides tangent to it with
/// normals at every eighth of a turn so it reaches no further than the ellipse along either axis.
fn octagon(ellipse: Ellipse) -> [Point; 8] {
    let normal = |side: u8| {
        let (sin, cos) = libm::sincos(std::f64::consts::FRAC_PI_4 * f64::from(side));
        let direction = Point::new(cos, sin);
        (direction, ellipse.reach(direction))
    };
    [0_u8, 1, 2, 3, 4, 5, 6, 7].map(|side| {
        let ((first, first_reach), (second, second_reach)) = (normal(side), normal(side + 1));
        Point::new(
            (first_reach * second.y - second_reach * first.y) / std::f64::consts::FRAC_1_SQRT_2,
            (second_reach * first.x - first_reach * second.x) / std::f64::consts::FRAC_1_SQRT_2,
        )
    })
}

/// `view` grown by [`octagon`] about `stroke`, holding every vertex whose stroke may paint inside it.
fn widened(view: &Rect, stroke: Ellipse) -> [Point; 8] {
    let (octagon, corners) = (octagon(stroke), view.corners());
    std::array::from_fn(|side| {
        let corner = corners[(side / 2 + 2) % 4];
        Point::new(corner.x + octagon[side].x, corner.y + octagon[side].y)
    })
}

/// Whether an element draws ink before `front` in document order.
fn ink_before_front(element: &Element, front: &str) -> bool {
    if element.id() == Some(front)
        || matches!(
            element.name.as_str(),
            "defs" | "title" | "desc" | "metadata"
        )
    {
        return false;
    }
    if !matches!(element.name.as_str(), "g" | "svg") {
        return true;
    }
    for child in element.elements() {
        if ink_before_front(child, front) {
            return true;
        }
        if child.find(front).is_some() {
            break;
        }
    }
    false
}

/// Inserts content below `front`, keeping it in the units `inherited` maps the inside of
/// `drawing` to.
fn insert_content(
    drawing: &mut Element,
    front: &str,
    content: Element,
    tracks: &BTreeMap<String, Track>,
    inherited: Affine,
) -> Result<(), &'static str> {
    let position = drawing
        .children
        .iter()
        .position(|child| matches!(child, Node::Element(child) if child.find(front).is_some()));
    if let Some(position) = position {
        let Node::Element(child) = &mut drawing.children[position] else {
            unreachable!("the front belongs to an element");
        };
        let track = child.id().and_then(|id| tracks.get(id));
        let animated =
            track.is_some_and(|track| !track.channels.is_empty() || !track.poster.is_empty());
        if child.id() != Some(front) {
            if !animated {
                let own = track.map_or_else(
                    || {
                        child
                            .get("transform")
                            .and_then(Affine::parse)
                            .unwrap_or_default()
                    },
                    |track| track.to_parent,
                );
                return insert_content(child, front, content, tracks, inherited.then(&own));
            }
            if ink_before_front(child, front) {
                return Err("an animated ancestor of `front` also draws the container back");
            }
        }
    }
    let inverse = inherited
        .inverse()
        .ok_or("the content parent has a singular transform")?;
    let content = Element::new("g")
        .with(
            "transform",
            format!("matrix({})", inverse.matrix().map(fmt_num).join(" ")),
        )
        .child(content);
    drawing.children.insert(
        position.unwrap_or(drawing.children.len()),
        Node::Element(content),
    );
    Ok(())
}

/// `clearance` and `at` of a `place-into` step, [`CLEARANCE`] and the `inside` anchor by default.
fn place_params(params: &Params) -> Result<(f64, Point), PlaceError> {
    let clearance = match params.get("clearance") {
        None => CLEARANCE,
        Some(ParamValue::Number(clearance)) => *clearance,
        Some(_) => return Err(PlaceError::Param("clearance")),
    };
    let at = match params.get("at") {
        None => Point::default(),
        Some(ParamValue::Pair([x, y])) => Point::new(*x, *y),
        Some(_) => return Err(PlaceError::Param("at")),
    };
    Ok((clearance, at))
}

/// Bounds in asset units of what `instance` shows of a drawing described by `info`.
fn shown_bounds(instance: &InstanceSpec, info: &AssetInfo) -> Rect {
    instance
        .piece
        .as_ref()
        .and_then(|piece| Rect::from_points(piece.iter().map(|&[x, y]| Point::new(x, y))))
        .unwrap_or(info.view_box)
}

/// Opacity switching from 1 to 0 at `time`, or from 0 to 1 when `appears`.
fn swap_channel(time: f64, appears: bool) -> Channel {
    toggle_channel(!appears, &[time])
}

/// Whether `piece` is a convex outline of at least three finite corners enclosing an area.
fn valid_piece(piece: &[[f64; 2]]) -> bool {
    let count = piece.len();
    if count < 3 || piece.iter().flatten().any(|value| !value.is_finite()) {
        return false;
    }
    let turn = |index: usize| {
        let [ax, ay] = piece[index];
        let [bx, by] = piece[(index + 1) % count];
        let [cx, cy] = piece[(index + 2) % count];
        (bx - ax) * (cy - by) - (by - ay) * (cx - bx)
    };
    let turns: Vec<f64> = (0..count).map(turn).collect();
    let doubled: f64 = (0..count)
        .map(|index| {
            let [ax, ay] = piece[index];
            let [bx, by] = piece[(index + 1) % count];
            ax * by - bx * ay
        })
        .sum();
    let tolerance = 1e-9 * libm::fmaximum_num(doubled.abs(), 1e-300);
    doubled.abs() > 1e-12
        && (turns.iter().all(|turn| *turn >= -tolerance)
            || turns.iter().all(|turn| *turn <= tolerance))
}

/// Suffix of the ids of the mirrored copy a turnover draws of a part.
const FLIPPED: &str = "--flip";

/// Suffix of the id of the group a turnover wraps around the part it turns.
const UNFLIPPED: &str = "--unflipped";

/// Opacity 1 while shown and 0 while hidden, shown from the start when `shown`, switching in one
/// frame at each of `switches`.
fn toggle_channel(mut shown: bool, switches: &[f64]) -> Channel {
    let value = |shown: bool| if shown { 1.0 } else { 0.0 };
    let mut keys = vec![Key::new(0.0, value(shown)).eased(Easing::Steps(1))];
    for &time in switches {
        let held = libm::fmaximum_num(time - 1e-3, 0.0);
        if keys.last().is_some_and(|key| held > key.time) {
            keys.push(Key::new(held, value(shown)).eased(Easing::Steps(1)));
        }
        shown = !shown;
        if time == 0.0 {
            keys[0].value = value(shown);
        } else {
            keys.push(Key::new(time, value(shown)).eased(Easing::Steps(1)));
        }
    }
    let last = keys.len() - 1;
    keys[last].easing = Easing::Linear;
    Channel::new(Prop::Opacity, Basis::Relative, keys)
}

/// Whether `track` starts turned over, its two scales of opposite signs, and the times it turns
/// over or back, found between `samples` and the track's key times and refined by bisection.
fn turnovers(track: &Track, samples: &[f64]) -> (bool, Vec<f64>) {
    let turned = |time: f64| {
        let pose = track.pose_at(time);
        pose.scale_x * pose.scale_y < 0.0
    };
    let mut times: Vec<f64> = samples
        .iter()
        .copied()
        .chain(
            track
                .channels
                .iter()
                .flat_map(|channel| channel.keys.iter().map(|key| key.time)),
        )
        .collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    let mut switches = Vec::new();
    for pair in times.windows(2) {
        let (mut before, mut after) = (pair[0], pair[1]);
        let side = turned(before);
        if side == turned(after) {
            continue;
        }
        for _ in 0..48 {
            let middle = f64::midpoint(before, after);
            if turned(middle) == side {
                before = middle;
            } else {
                after = middle;
            }
        }
        switches.push(after);
    }
    (turned(0.0), switches)
}

/// The element below `element`, or `element` itself, with a child whose id is `id`.
fn parent_of<'e>(element: &'e mut Element, id: &str) -> Option<&'e mut Element> {
    if element.elements().any(|child| child.id() == Some(id)) {
        return Some(element);
    }
    element
        .elements_mut()
        .find_map(|child| parent_of(child, id))
}

/// Placement and pose that draw an asset whose units `world` maps to the scene, free of any parent.
fn free_pose(world: &Frame, info: &AssetInfo) -> (Placement, PartState) {
    let [a, b, c, d, _, _] = world.affine.matrix();
    let length = libm::hypot(a, b);
    let (rotate, scale, scale_x) = if length > 1e-9 {
        (libm::atan2(b, a).to_degrees(), length, 1.0)
    } else {
        (0.0, 1.0, 0.0)
    };
    let (sin, cos) = libm::sincos(rotate.to_radians());
    let scale_y = (d * cos - c * sin) / scale;
    let shear = (c * cos + d * sin) / scale;
    let skew_x = if scale_y.abs() > 1e-9 {
        libm::atan(shear / scale_y).to_degrees()
    } else {
        0.0
    };
    let placement = Placement {
        at: world.affine.apply(info.origin),
        scale,
        origin: info.origin,
    };
    let pivot = world.affine.apply(info.pivot);
    let placed_pivot = placement.to_scene(info.pivot);
    let pose = PartState {
        translate_x: pivot.x - placed_pivot.x,
        translate_y: pivot.y - placed_pivot.y,
        rotate,
        scale_x,
        scale_y,
        skew_x,
        opacity: world.opacity,
        ..PartState::default()
    };
    (placement, pose)
}

/// Shows the `stump-NAME` groups whose `NAME` passes `shown`.
fn reveal_stumps(drawing: &mut Element, shown: &dyn Fn(&str) -> bool) {
    drawing.walk_mut(&mut |element| {
        let stump = element
            .id()
            .and_then(|id| id.strip_prefix("stump-"))
            .is_some_and(shown);
        if stump {
            element.remove("display");
        }
    });
}

/// Adds to `track` the opacity channels that hide an overlay from the renderings `showing` leaves
/// out.
fn overlay_showing(track: &mut Track, showing: Showing) {
    match showing {
        Showing::Both => {}
        Showing::Animation => {
            track
                .poster
                .push(Channel::constant(Prop::Opacity, Basis::Relative, 0.0));
        }
        Showing::Poster => {
            track
                .poster
                .push(Channel::constant(Prop::Opacity, Basis::Relative, 1.0));
            track
                .channels
                .push(Channel::constant(Prop::Opacity, Basis::Relative, 0.0));
        }
    }
}

/// FNV-1a hash, as 16 hex digits, of what an overlay draws apart from its placement.
fn overlay_fingerprint(overlay: &Overlay) -> String {
    let mut described = match &overlay.source {
        OverlaySource::Asset { name, state } => format!("asset {name} {state:?}"),
        OverlaySource::Drawing(element) => element.to_string(),
        OverlaySource::Connector {
            points,
            bundling,
            width,
            dashes,
            role,
        } => format!("connector {points:?} {bundling} {width:?} {dashes:?} {role}"),
    };
    for (slot, binding) in &overlay.slots {
        for piece in [" ", slot, "=", binding] {
            described.push_str(piece);
        }
    }
    if overlay.behind {
        described.push_str(" behind");
    }
    if let Some(under) = &overlay.under {
        described.push_str(" under ");
        described.push_str(under);
    }
    let hash = described
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

fn root_id(instance: &str) -> String {
    instance.to_owned()
}

fn part_id(instance: &str, part: &str) -> String {
    format!("{instance}--part-{part}")
}

fn state_id(instance: &str, state: &str) -> String {
    format!("{instance}--state-{state}")
}

fn stump_id(instance: &str, part: &str) -> String {
    format!("{instance}--stump-{part}")
}

fn surface_id(instance: &str) -> String {
    format!("{instance}--surface-{LIQUID_PART}")
}

fn turbid_id(instance: &str, solid: usize) -> String {
    format!("{instance}--turbid-{solid}-{LIQUID_PART}")
}

fn pellet_id(instance: &str, solid: usize) -> String {
    format!("{instance}--pellet-{solid}-{LIQUID_PART}")
}

/// Outlines through the scene of what the liquid of a container draws.
struct Poured {
    surface: Vec<Outline>,
    /// Opacity of the liquid under its layers through the scene, absent while that is the one
    /// its container draws it with.
    under: Option<Vec<Key>>,
    /// A layer over the liquid in each paint mixed into it, none while it is all in its
    /// container's paint. Each layer's opacity is the share of its paint in the liquid under it.
    mixed: Vec<Tint>,
    /// What each solid the liquid carries draws, in the order it carries them.
    settled: Vec<Settled>,
    /// A layer over the liquid in the paint of each extract it holds, over the layers of the
    /// paints mixed into it.
    tints: Vec<Tint>,
}

impl Poured {
    /// Each layer over all of the liquid of instance `key`, its paints mixed in first, with its id
    /// and the id of its layer over the stream leaving the instance.
    fn layers<'p>(&'p self, key: &'p str) -> impl Iterator<Item = (String, String, &'p Tint)> {
        let mixed = self
            .mixed
            .iter()
            .enumerate()
            .map(|(layer, tint)| (mix_id(key, layer), stream_mix_id(key, layer), tint));
        let tints = self
            .tints
            .iter()
            .enumerate()
            .map(|(layer, tint)| (extract_id(key, layer), stream_extract_id(key, layer), tint));
        mixed.chain(tints)
    }
}

/// Outlines through the scene of what the solid a liquid carries draws.
struct Settled {
    paint: String,
    /// Opacity of the veil the solid lays over the turbid liquid through the scene.
    veil: Vec<Key>,
    turbid: Vec<Outline>,
    pellet: Vec<Outline>,
}

/// A layer of one paint over all of a liquid.
struct Tint {
    paint: String,
    /// Its opacity through the scene.
    shade: Vec<Key>,
}

/// Keys of the opacities `opacities` gives a layer at instants, without those the straight change
/// between the keys kept around them reproduces within a thousandth.
fn shade(opacities: impl IntoIterator<Item = (f64, f64)>) -> Vec<Key> {
    let keys = opacities
        .into_iter()
        .map(|(time, value)| Key::new(time, value));
    thinned_keys(keys, 1e-3)
}

/// The one value every key of `shade` holds, absent when they differ or there are none.
fn steady(shade: &[Key]) -> Option<f64> {
    let first = shade.first()?.value;
    shade
        .iter()
        .all(|key| (key.value - first).abs() <= 1e-12)
        .then_some(first)
}

/// The elements from a child of `drawing` down to the first shape it holds outside the groups of
/// ids `hidden`, none when it holds none.
fn shape_path<'e>(drawing: &'e Element, hidden: &[String]) -> Vec<&'e Element> {
    fn first_shape<'e>(
        element: &'e Element,
        hidden: &[String],
        path: &mut Vec<&'e Element>,
    ) -> bool {
        if element
            .id()
            .is_some_and(|id| hidden.iter().any(|hidden| hidden == id))
        {
            return false;
        }
        path.push(element);
        let found = matches!(
            element.name.as_str(),
            "path" | "rect" | "circle" | "ellipse" | "polygon"
        ) || element
            .elements()
            .any(|child| first_shape(child, hidden, path));
        if !found {
            path.pop();
        }
        found
    }
    let mut path = Vec::new();
    drawing
        .elements()
        .any(|child| first_shape(child, hidden, &mut path));
    path
}

/// `paint` with a slot it names turned into the role `slots` binds to that slot, `ink/35` for a
/// slot bound to none.
fn slotted(paint: &str, slots: &BTreeMap<String, String>) -> String {
    let paint = paint.trim();
    paint.strip_prefix("slot:").map_or_else(
        || paint.to_owned(),
        |slot| format!("role:{}", slots.get(slot).map_or("ink/35", String::as_str)),
    )
}

/// `liquid` with the paints of the solids it carries, of the extracts their grains deepen, of its
/// extracts and of the liquids mixed into it resolved in `slots`, so they keep them in whatever
/// container they land in.
fn painted(liquid: Liquid, slots: &BTreeMap<String, String>) -> Liquid {
    Liquid {
        carries: liquid
            .carries
            .into_iter()
            .map(|carried| Carried {
                paint: slotted(&carried.paint, slots),
                takes_up: carried.takes_up.map(|uptake| Uptake {
                    tint: uptake.tint.map(|tint| slotted(&tint, slots)),
                    ..uptake
                }),
                ..carried
            })
            .collect(),
        extracts: liquid
            .extracts
            .into_iter()
            .map(|extract| Extract {
                paint: slotted(&extract.paint, slots),
                ..extract
            })
            .collect(),
        mixed: liquid
            .mixed
            .into_iter()
            .map(|mixed| Mixed {
                paint: slotted(&mixed.paint, slots),
                ..mixed
            })
            .collect(),
        ..liquid
    }
}

/// `<path>` `id` painted as the first shape `drawing` holds outside the groups of ids `hidden`,
/// keeping none of its geometry.
fn painted_like(drawing: &Element, id: String, hidden: &[String]) -> Element {
    let mut surface = Element::new("path").with("id", id);
    for element in shape_path(drawing, hidden) {
        for (name, value) in &element.attrs {
            if !GEOMETRY.contains(&name.as_str()) {
                surface.set(name.as_str(), value.as_str());
            }
        }
    }
    surface
}

/// Opacities the fill and the stroke of the last of `shapes` show with, each element holding the
/// next and `around` the first.
fn see_through(around: &Element, shapes: &[&Element]) -> [f64; 2] {
    let number = |element: &Element, property: &str| {
        declared(element, property)
            .and_then(|value| value.parse::<f64>().ok())
            .map(|value| value.clamp(0.0, 1.0))
    };
    let whole: f64 = shapes
        .iter()
        .filter_map(|element| number(element, "opacity"))
        .product();
    ["fill-opacity", "stroke-opacity"].map(|property| {
        let own = shapes
            .iter()
            .rev()
            .copied()
            .chain([around])
            .find_map(|element| number(element, property));
        whole * own.unwrap_or(1.0)
    })
}

/// Sets `property` of `element` to `value` in place of any `style` declaration of it.
fn paint_over(element: &mut Element, property: &str, value: &str) {
    if let Some(style) = element.remove("style") {
        let kept: Vec<&str> = style
            .split(';')
            .filter(|declaration| {
                declaration
                    .split_once(':')
                    .is_some_and(|(name, _)| name.trim() != property)
            })
            .collect();
        if !kept.is_empty() {
            element.set("style", kept.join(";"));
        }
    }
    element.set(property, value);
}

/// Id of the layer of the liquid of `instance` in the paint of its `layer`th extract.
fn extract_id(instance: &str, layer: usize) -> String {
    format!("{instance}--extract-{layer}-{LIQUID_PART}")
}

/// Id of the layer of the liquid of `instance` in the `layer`th paint mixed into it.
fn mix_id(instance: &str, layer: usize) -> String {
    format!("{instance}--mix-{layer}-{LIQUID_PART}")
}

/// Replaces what the wrapper of the `liquid` part of instance `key` holds in `drawing` with a
/// `<path>` through the first outline of the liquid, painted as the first shape the part drew,
/// outside the groups of ids `hidden` when it drew one there, over it a layer in each paint mixed
/// into it and one in the paint of each of its extracts, and over those the turbid liquid and the
/// pellet of what it carries, in the paint of that.
fn pour(drawing: &mut Element, key: &str, hidden: &[String], poured: &Poured) {
    let part = part_id(key, LIQUID_PART);
    let around = width_within(drawing, &part);
    let wrapper = drawing
        .find_mut(&part)
        .expect("a sloshing liquid part is drawn as an animated part");
    let hidden: &[String] = if shape_path(wrapper, hidden).is_empty() {
        &[]
    } else {
        hidden
    };
    let mut surface = painted_like(wrapper, surface_id(key), hidden);
    let shapes = shape_path(wrapper, hidden);
    let [fill, stroke] = see_through(wrapper, &shapes);
    if fill < 1.0 || stroke < 1.0 || poured.under.is_some() {
        let under = poured
            .under
            .as_deref()
            .map_or(fill, |under| steady(under).unwrap_or(1.0));
        paint_over(&mut surface, "opacity", "1");
        paint_over(&mut surface, "stroke-opacity", &fmt_num(stroke));
        paint_over(&mut surface, "fill-opacity", &fmt_num(under));
    }
    let drawn = shapes
        .into_iter()
        .fold(Affine::default(), |transform, element| {
            transform.then(&local_transform(element))
        });
    stretch_strokes(&mut surface, around, drawn.length_scale());
    let outlined = |mut element: Element, outlines: &[Outline]| {
        if let Some(first) = outlines.first() {
            element.set(
                "d",
                crate::timeline::path_data(&[closed(first)], &first.corners),
            );
        }
        Node::Element(element)
    };
    let mut layers = Vec::new();
    let mut layer = |id: String, paint: &str, outlines: &[Outline], opacity: f64| {
        let mut layer = surface.clone();
        layer.set("id", id);
        paint_over(&mut layer, "fill", paint);
        layer.set("fill-opacity", fmt_num(opacity));
        layers.push(outlined(layer, outlines));
    };
    for (id, _, tint) in poured.layers(key) {
        layer(
            id,
            &tint.paint,
            &poured.surface,
            steady(&tint.shade).unwrap_or(1.0),
        );
    }
    for (solid, settled) in poured.settled.iter().enumerate() {
        layer(
            turbid_id(key, solid),
            &settled.paint,
            &settled.turbid,
            steady(&settled.veil).unwrap_or(1.0),
        );
    }
    for (solid, settled) in poured.settled.iter().enumerate() {
        layer(pellet_id(key, solid), &settled.paint, &settled.pellet, 1.0);
    }
    wrapper.children = vec![outlined(surface, &poured.surface)];
    wrapper.children.extend(layers);
}

/// The one closed run through every corner of `outline`.
fn closed(outline: &Outline) -> Contour {
    Contour {
        corners: outline.corners.len(),
        closed: true,
    }
}

/// A track through `outlines`, drawn as one closed run.
fn outline_track(outlines: Vec<Outline>) -> Track {
    let mut track = Track::new(Point::default());
    track.contours = outlines.first().map(closed).into_iter().collect();
    track.outlines = outlines;
    track
}

/// A track through `outlines` whose opacity follows `shade` while that changes.
fn shaded_track(outlines: Vec<Outline>, shade: Vec<Key>) -> Track {
    let mut track = outline_track(outlines);
    if steady(&shade).is_none() {
        track
            .channels
            .push(Channel::new(Prop::Opacity, Basis::Absolute, shade));
    }
    track
}

/// Gives the liquid of each instance keyed in `poured` a track through its outlines, its layers
/// of the paints mixed into it and its tint one through them too, and the turbid liquid and the
/// pellet of what it carries theirs, leaving its part's track the channels that do not move or
/// deform it.
fn add_surface_tracks(poured: Vec<(String, Poured)>, tracks: &mut BTreeMap<String, Track>) {
    for (key, poured) in poured {
        tracks
            .get_mut(&part_id(&key, LIQUID_PART))
            .expect("a sloshing liquid part has the track of an animated part")
            .channels
            .retain(|channel| matches!(channel.prop, Prop::Opacity | Prop::Draw | Prop::Stroke));
        for (id, _, tint) in poured.layers(&key) {
            tracks.insert(id, shaded_track(poured.surface.clone(), tint.shade.clone()));
        }
        tracks.insert(
            surface_id(&key),
            shaded_track(poured.surface, poured.under.unwrap_or_default()),
        );
        for (solid, settled) in poured.settled.into_iter().enumerate() {
            tracks.insert(
                turbid_id(&key, solid),
                shaded_track(settled.turbid, settled.veil),
            );
            tracks.insert(pellet_id(&key, solid), outline_track(settled.pellet));
        }
    }
}

fn stream_id(instance: &str) -> String {
    format!("{instance}--stream-{LIQUID_PART}")
}

/// Id of the layer of the stream leaving `instance` in the `layer`th paint mixed into its liquid.
fn stream_mix_id(instance: &str, layer: usize) -> String {
    format!("{instance}--stream-mix-{layer}-{LIQUID_PART}")
}

/// Id of the layer of the stream leaving `instance` in the paint of the `layer`th extract of its
/// liquid.
fn stream_extract_id(instance: &str, layer: usize) -> String {
    format!("{instance}--stream-extract-{layer}-{LIQUID_PART}")
}

/// Pushes to `streams` the stream leaving instance `key` through `outlines`, painted as its
/// liquid in `drawing`, and over it a layer painted as each layer of `poured` over that liquid
/// and shaded as that layer is, giving `tracks` theirs.
fn pour_stream(
    drawing: &Element,
    key: &str,
    (outlines, poured): (Vec<Outline>, Option<&Poured>),
    streams: &mut Vec<Element>,
    tracks: &mut BTreeMap<String, Track>,
) {
    streams.push(stream(
        drawing,
        &surface_id(key),
        stream_id(key),
        &outlines[0],
    ));
    let under = poured.and_then(|poured| poured.under.clone());
    for (id, streamed, tint) in poured.into_iter().flat_map(|poured| poured.layers(key)) {
        streams.push(stream(drawing, &id, streamed.clone(), &outlines[0]));
        tracks.insert(streamed, shaded_track(outlines.clone(), tint.shade.clone()));
    }
    tracks.insert(
        stream_id(key),
        shaded_track(outlines, under.unwrap_or_default()),
    );
}
/// A `<path>` `id` through the outline `first`, painted as the layer `painting` of a liquid in
/// `drawing` and never stroked.
fn stream(drawing: &Element, painting: &str, id: String, first: &Outline) -> Element {
    let mut stream = Element::new("path").with("id", id);
    let surface = drawing
        .find(painting)
        .expect("a liquid whose stream is drawn has its layers drawn");
    for (name, value) in &surface.attrs {
        if !GEOMETRY.contains(&name.as_str()) {
            stream.set(name.as_str(), value.as_str());
        }
    }
    stream.set("stroke", "none");
    stream.set(
        "d",
        crate::timeline::path_data(&[closed(first)], &first.corners),
    );
    stream
}

/// What the liquid of one instance and the stream leaving it draw through the scene.
struct Flowed {
    /// What its liquid draws, absent when it neither moves nor flows.
    liquid: Option<Poured>,
    /// The stream leaving it, absent when nothing leaves it.
    stream: Option<Flowing>,
}

/// The stream leaving one instance through the scene.
struct Flowing {
    /// Its outlines in scene units.
    outlines: Vec<Outline>,
    /// Instant it first shows at.
    start: f64,
}

/// An element after the depth it is drawn at.
type Deep = (f64, Element);

/// An element of the scene itself, drawn over every free instance unless it names one.
struct Loose {
    element: Element,
    /// Depth it is drawn at.
    depth: f64,
    /// Instance it is drawn beneath, by index.
    under: Option<usize>,
}

/// Overlays drawn for the scene.
struct DrawnOverlays {
    /// Those of the scene itself.
    scene: Vec<Loose>,
    /// Those behind and those in front of each instance.
    instances: BTreeMap<usize, (Vec<Element>, Vec<Element>)>,
}

/// An instance whose `liquid` part sits in a clip.
struct Container<'a> {
    index: usize,
    vessel: Vessel,
    opening: Option<Opening>,
    part: &'a Part,
    /// Closures attached over its mouth.
    closures: Vec<Closing>,
    /// Where it draws liquid up and lets it out, absent unless its asset marks a tip.
    tool: Option<Tool>,
}

/// What moves the liquid of each of some containers, as a pose function gives the poses that
/// place them. Each holds where its inside lies in the scene, the area its keys ask its liquid to
/// hold, the pull the turning of what carries it adds and whether a closure shuts its mouth, at
/// every time.
struct Vessels<'s> {
    frames: Vec<Box<dyn Fn(f64) -> Affine + 's>>,
    amounts: Vec<Box<dyn Fn(f64) -> f64 + 's>>,
    whirled: Vec<Box<dyn Fn(f64) -> Point + 's>>,
    closed: Vec<Box<dyn Fn(f64) -> bool + 's>>,
    /// How the liquid of each starts, with that liquid, every paint it names resolved in its
    /// container's slots.
    started: Vec<(Moment, Liquid)>,
    /// Paint and opacity the liquid of each starts in, with their changes in order.
    paints: Vec<((String, f64), Vec<Repaint>)>,
}

const MOUTH: &str = "mouth";

const TIP: &str = "tip";

const INTAKE: &str = "intake";

/// The area a flowing liquid holds through the scene, in the units of its container.
struct Level {
    vessel: Vessel,
    /// Area at each instant, ascending in time.
    amounts: Vec<(f64, f64)>,
}

impl Level {
    /// Area at `time`, straight between the instants either side of it.
    fn at(&self, time: f64) -> f64 {
        let after = self
            .amounts
            .partition_point(|&(instant, _)| instant < time)
            .min(self.amounts.len() - 1);
        let (since, from) = self.amounts[after.saturating_sub(1)];
        let (until, to) = self.amounts[after];
        let fraction = if until > since {
            ((time - since) / (until - since)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        from + (to - from) * fraction
    }

    /// `pose` of the `liquid` part `part` scaled from its pivot to cover the area held at `time`.
    fn posed(&self, part: &Part, pose: Pose, time: f64) -> Pose {
        Pose {
            scale_y: covering(&self.vessel, part, &pose, self.at(time)),
            ..pose
        }
    }
}

/// Outlines in `vessel` of the liquid turbid with the `solid`th solid the liquid carries and of
/// its layer of the pellet, which `carried` describes, with the opacity of its veil, at each of
/// `times` that `sloshing` gives a bed for.
fn settled(
    (solid, carried): (usize, &Carried),
    vessel: &Vessel,
    times: &[f64],
    sloshing: &Sloshing,
) -> Settled {
    let instants = || {
        times
            .iter()
            .zip(sloshing.surfaces.iter().zip(&sloshing.beds))
            .map(move |(time, (surface, bed))| (time, (surface, bed, &bed.strata[solid])))
    };
    Settled {
        paint: carried.paint.clone(),
        veil: shade(instants().map(|(&time, (.., stratum))| (time, stratum.veil()))),
        turbid: thinned(
            instants().map(|(&time, (surface, bed, stratum))| Outline {
                time,
                corners: surface.turbid(vessel, bed, stratum),
            }),
            LIQUID_TOLERANCE,
        ),
        pellet: thinned(
            instants().map(|(&time, (_, bed, stratum))| Outline {
                time,
                corners: bed.pellet(vessel, stratum),
            }),
            LIQUID_TOLERANCE,
        ),
    }
}

/// A layer in each paint other than its container's that the liquid `sloshing` gives holds at
/// one of `times`, over the opacity of the liquid under them. Together they show each paint in its
/// share at the opacity of the liquid. The liquid under them has no opacity of its own while it is
/// opaque, or while it has no layer and keeps its opacity.
fn mixed_layers(times: &[f64], sloshing: &Sloshing) -> (Option<Vec<Key>>, Vec<Tint>) {
    let own = sloshing.paint;
    let others: Vec<usize> = (0..sloshing.paints.len())
        .filter(|&paint| paint != own && sloshing.mixes.iter().any(|mix| mix[paint] > 0.0))
        .collect();
    let shown =
        |paint: usize, beneath: &[usize], over: &[usize]| {
            shade(times.iter().zip(&sloshing.opacities).enumerate().map(
                |(at, (&time, &opacity))| {
                    let share = |paint: usize| {
                        let whole = if paint == own { 1.0 } else { 0.0 };
                        sloshing.mixes.get(at).map_or(whole, |mix| mix[paint])
                    };
                    let taken = share(paint);
                    if taken <= 0.0 {
                        return (time, 0.0);
                    }
                    let sum = |paints: &[usize]| paints.iter().copied().map(share).sum::<f64>();
                    let seen = sum(beneath) + taken + sum(over) * (1.0 - opacity);
                    (time, taken * opacity / seen)
                },
            ))
        };
    let layers = others
        .iter()
        .enumerate()
        .map(|(layer, &paint)| {
            let beneath: Vec<usize> = core::iter::once(own)
                .chain(others[..layer].iter().copied())
                .collect();
            Tint {
                paint: sloshing.paints[paint].clone(),
                shade: shown(paint, &beneath, &others[layer + 1..]),
            }
        })
        .collect();
    let clear = sloshing.opacities.iter().any(|&opacity| opacity < 1.0);
    let changes = sloshing
        .opacities
        .windows(2)
        .any(|pair| (pair[0] - pair[1]).abs() > 1e-9);
    let under = (clear && (changes || !others.is_empty())).then(|| shown(own, &[], &others));
    (under, layers)
}

/// A layer in the paint of each extract the liquid `sloshing` gives holds at one of `times`,
/// veiling it as deeply as a solid taking the extract's share would.
fn tint_layers(times: &[f64], sloshing: &Sloshing) -> Vec<Tint> {
    (0..sloshing.tinted.len())
        .filter(|&tint| sloshing.tints.iter().any(|shares| shares[tint] > 0.0))
        .map(|tint| Tint {
            paint: sloshing.tinted[tint].clone(),
            shade: shade(
                times
                    .iter()
                    .zip(&sloshing.tints)
                    .map(|(&time, shares)| (time, veil(shares[tint]))),
            ),
        })
        .collect()
}

/// Distance in asset units within which two corners of the outline of a bent body or of a light
/// mark look alike.
const OUTLINE_TOLERANCE: f64 = 0.01;

/// Distance in asset units within which two corners of the outline of a liquid, of its turbid
/// part, of its pellet or of the stream it pours look alike.
const LIQUID_TOLERANCE: f64 = 0.25;

/// `outlines` without those the straight move between the outlines kept around them reproduces
/// within `tolerance`, the first and the last kept.
fn thinned(outlines: impl IntoIterator<Item = Outline>, tolerance: f64) -> Vec<Outline> {
    let equal = |one: &Outline, other: &Outline| one.corners == other.corners;
    thinned_by(outlines, equal, |from, to, outline| {
        let progress = (outline.time - from.time) / (to.time - from.time);
        outline
            .corners
            .iter()
            .zip(from.corners.iter().zip(&to.corners))
            .all(|(corner, (start, end))| {
                let moved = Point::new(
                    start.x + (end.x - start.x) * progress,
                    start.y + (end.y - start.y) * progress,
                );
                within(*corner, moved, tolerance)
            })
    })
}

/// `keys` without those the straight move between the keys kept around them reproduces within
/// `tolerance`, the first and the last kept.
fn thinned_keys(keys: impl IntoIterator<Item = Key>, tolerance: f64) -> Vec<Key> {
    let equal = |one: &Key, other: &Key| one.value.to_bits() == other.value.to_bits();
    thinned_by(keys, equal, |from, to, key| {
        let progress = (key.time - from.time) / (to.time - from.time);
        (from.value + (to.value - from.value) * progress - key.value).abs() <= tolerance
    })
}

/// `items` without those that `reproduced` finds the straight move between the items kept around
/// them, its first two arguments, reproduces, the first and the last kept. Of a run of items
/// `equal` but for their times only the two ends are looked at, as no item between them lies
/// farther from a straight move than both.
fn thinned_by<T>(
    items: impl IntoIterator<Item = T>,
    equal: impl Fn(&T, &T) -> bool,
    reproduced: impl Fn(&T, &T, &T) -> bool,
) -> Vec<T> {
    let mut items = items.into_iter();
    let mut kept: Vec<T> = items.next().into_iter().collect();
    let mut pending: Vec<T> = Vec::new();
    for item in items {
        if let Some(from) = kept.last()
            && !pending
                .iter()
                .all(|between| reproduced(from, &item, between))
        {
            kept.extend(pending.pop());
            pending.clear();
        }
        if let [.., before, last] = pending.as_slice()
            && equal(before, last)
            && equal(last, &item)
        {
            pending.pop();
        }
        pending.push(item);
    }
    kept.extend(pending.pop());
    kept
}

fn overlay_id(index: usize) -> String {
    format!("ov{index}")
}

/// Paints an element passes to its children.
const INHERITED_PAINTS: [&str; 3] = ["fill", "stroke", "color"];

/// Tint suffix of an `ink` paint, empty when untinted, absent for any other paint.
fn ink_tint(value: &str) -> Option<&str> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("currentcolor") {
        return Some("");
    }
    let tint = value.strip_prefix("role:")?.strip_prefix(INK)?;
    (tint.is_empty() || tint.starts_with('/')).then_some(tint)
}

/// Paint `property` set on `element`, its `style` declaration winning over its attribute.
fn declared<'e>(element: &'e Element, property: &str) -> Option<&'e str> {
    element
        .get("style")
        .and_then(|style| {
            style
                .split(';')
                .filter_map(|declaration| declaration.split_once(':'))
                .rfind(|(name, _)| name.trim() == property)
                .map(|(_, value)| value.trim())
        })
        .or_else(|| element.get(property))
}

/// Turns the `ink` paints of `element` into `role`, a bound part's role replacing it inside that
/// part. Where a binding starts, the `ink` paints the element inherits, given as tints in
/// `inherited`, are set on it.
fn rebind(
    element: &mut Element,
    role: Option<&str>,
    part_roles: &BTreeMap<String, String>,
    inherited: &[Option<String>; 3],
) {
    let outer = role;
    let role = element
        .id()
        .and_then(|id| id.strip_prefix("part-"))
        .and_then(|name| part_roles.get(name))
        .map(String::as_str)
        .or(role);
    let mut inks = inherited.clone();
    for (ink, property) in inks.iter_mut().zip(INHERITED_PAINTS) {
        if let Some(value) = declared(element, property) {
            *ink = ink_tint(value).map(str::to_owned);
        } else if let (Some(role), Some(tint)) = (role.filter(|_| role != outer), ink.as_deref()) {
            element.set(property, format!("role:{role}{tint}"));
        }
    }
    if let Some(role) = role {
        for (key, value) in &mut element.attrs {
            let rebound = if key == "style" {
                Some(rebound_style(value, role))
            } else if paint_attributes().contains(&key.as_str()) {
                ink_tint(value).map(|tint| format!("role:{role}{tint}"))
            } else {
                None
            };
            if let Some(rebound) = rebound {
                *value = rebound;
            }
        }
    }
    for child in element.elements_mut() {
        rebind(child, role, part_roles, &inks);
    }
}

/// `style` with its `ink` paint declarations turned into `role`.
fn rebound_style(style: &str, role: &str) -> String {
    style
        .split(';')
        .map(|declaration| match declaration.split_once(':') {
            Some((property, value)) if paint_attributes().contains(&property.trim()) => {
                match ink_tint(value) {
                    Some(tint) => format!("{}:role:{role}{tint}", property.trim()),
                    None => declaration.to_owned(),
                }
            }
            _ => declaration.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// A `style` attribute whose paint declarations hold the literal colour and then the page-variable one.
fn themed_style(
    theme: &Theme,
    style: &str,
    slot: &dyn Fn(&str) -> String,
) -> Result<String, PaintError> {
    let mut rebuilt = Vec::new();
    for (property, raw) in style
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
    {
        let property = property.trim();
        if !paint_attributes().contains(&property) {
            rebuilt.push(format!("{property}:{}", raw.trim()));
            continue;
        }
        match theme.resolve(raw, property == "fill", slot)? {
            Paint::Value(resolved) => {
                rebuilt.push(format!("{property}:{}", resolved.literal));
                if let Some(css) = resolved.themed {
                    rebuilt.push(format!("{property}:{css}"));
                }
            }
            Paint::Keep => rebuilt.push(format!("{property}:{}", raw.trim())),
        }
    }
    Ok(rebuilt.join(";"))
}

/// Resolves drawing paints while preserving themed styles and the first error.
pub(crate) fn resolve_paints(
    element: &mut Element,
    theme: &Theme,
    lookup: &dyn Fn(&str) -> String,
) -> Result<(), PaintError> {
    let mut error = None;
    element.walk_mut(&mut |node| {
        let mut themed = Vec::new();
        for (key, value) in &mut node.attrs {
            if paint_attributes().contains(&key.as_str()) {
                match theme.resolve(value, key == "fill", lookup) {
                    Ok(Paint::Value(resolved)) => {
                        if let Some(css) = resolved.themed {
                            themed.push(format!("{key}:{css}"));
                        }
                        *value = resolved.literal;
                    }
                    Ok(Paint::Keep) => {}
                    Err(paint) => error = error.take().or(Some(paint)),
                }
            } else if key == "style" {
                match themed_style(theme, value, lookup) {
                    Ok(style) => *value = style,
                    Err(paint) => error = error.take().or(Some(paint)),
                }
            }
        }
        // Page variables reach paints through style declarations.
        if !themed.is_empty() {
            let style = match node.get("style") {
                Some(existing) if !existing.is_empty() => {
                    format!("{};{existing}", themed.join(";"))
                }
                _ => themed.join(";"),
            };
            node.set("style", style);
        }
    });
    error.map_or(Ok(()), Err)
}

/// The state an instance starts a scene in while it plays, from `ends`, and the one it ends it in
/// once it is over.
fn end_state<T: Clone>(ends: Option<&(Option<T>, Option<T>)>, playing: bool) -> Option<T> {
    ends.and_then(|(start, end)| if playing { start } else { end }.clone())
}

/// Opacity of one state group: 1 while it is the shown state, cross-fading at each change.
fn state_channel(state: &str, initial: &str, changes: &[&StateChange]) -> Channel {
    let shown = |name: &str| if name == state { 1.0 } else { 0.0 };
    let mut keys = vec![Key::new(0.0, shown(initial))];
    let mut current = shown(initial);
    for change in changes {
        let target = shown(&change.state);
        if (target - current).abs() < f64::EPSILON {
            continue;
        }
        if change.fade > 0.0 {
            keys.push(Key::new(change.time, current));
        } else {
            if let Some(last) = keys.last_mut() {
                last.easing = Easing::Steps(1);
            }
            keys.push(Key::new(change.time, current).eased(Easing::Steps(1)));
        }
        keys.push(Key::new(
            change.time + libm::fmaximum_num(change.fade, 1e-3),
            target,
        ));
        current = target;
    }
    Channel::new(Prop::Opacity, Basis::Relative, keys)
}

impl<'a> Compositor<'a> {
    /// Mount of `instance` on the instance it is attached to or contained in, if any.
    fn parent_mount(
        spec: &SceneSpec,
        drawings: &[Fitted<'_>],
        scene: &str,
        instance: &InstanceSpec,
    ) -> Result<Option<Mount>, BuildError> {
        let (to, anchor, contained) = match (&instance.attach, &instance.inside) {
            (Some(_), Some(_)) => {
                return Err(BuildError::TwoParents {
                    scene: scene.to_owned(),
                    instance: instance.id.clone(),
                });
            }
            (Some(attach), None) => (attach.to.as_str(), attach.anchor.as_str(), false),
            (None, Some(container)) => (container.as_str(), "inside", true),
            (None, None) => return Ok(None),
        };
        Self::mount(spec, drawings, to, anchor, contained).map(Some)
    }

    fn new(
        spec: &'a SceneSpec,
        drawings: &[Fitted<'a>],
        reader: stated::Reader<'a>,
        values: Option<&'a Values>,
    ) -> Result<Self, BuildError> {
        let (registry, theme) = (reader.registry, reader.theme);
        let scene = spec.id.clone();
        if !valid_id(&scene) {
            return Err(BuildError::InvalidSceneId(scene));
        }
        let mut seen = BTreeSet::new();
        let mut instances = Vec::with_capacity(spec.instances.len());
        let mut channels = Vec::new();
        let mut assets_used = BTreeSet::new();
        for (instance, drawing) in spec.instances.iter().zip(drawings) {
            if !usable_id(&instance.id) || !seen.insert(instance.id.as_str()) {
                return Err(BuildError::InvalidInstanceId {
                    scene,
                    id: instance.id.clone(),
                });
            }
            let asset = drawing.asset(&scene)?;
            Self::check_drawn(&scene, instance, asset)?;
            assets_used.insert(drawing.name.clone());
            let mut placement = Placement {
                at: instance.at.numbers(),
                scale: instance.scale,
                origin: asset.info().origin,
            };
            let mount = Self::parent_mount(spec, drawings, &scene, instance)?;
            if let Some(mount) = &mount {
                placement.at = Point::new(
                    mount.anchor.x + placement.at.x,
                    mount.anchor.y + placement.at.y,
                );
            }
            channels.extend(
                instance
                    .pose
                    .channels()
                    .map(|channel| (Slot::Root(instances.len()), channel)),
            );
            channels.extend(Self::part_channels(
                &scene,
                instance,
                asset,
                instances.len(),
            )?);
            Self::check_roles(&scene, instance, asset, theme)?;
            instances.push(Placed {
                key: instance.id.clone(),
                spec: Self::slotted_liquid(&scene, instance)?,
                drawing: drawing.clone(),
                asset,
                placement,
                mount,
                from: None,
            });
        }
        Self::check_cycles(&scene, &instances)?;
        Self::frame_carried(&scene, &mut instances)?;
        for (index, placed) in instances.iter().enumerate() {
            uptake_masses(&instances, index).map_err(|error| BuildError::Liquid {
                scene: scene.clone(),
                instance: placed.spec.id.clone(),
                error,
            })?;
        }
        let entered = instances.len();
        let mut compositor = Self {
            scene,
            view_box: spec.view_box,
            duration: spec.duration.as_secs_f64(),
            registry,
            theme,
            reader,
            values,
            instances,
            channels,
            states: Vec::new(),
            whirls: Vec::new(),
            overlays: Vec::new(),
            diagnostics: Vec::new(),
            assets_used,
            missing_values: BTreeSet::new(),
            layers: Vec::new(),
            released: Vec::new(),
            swaps: BTreeMap::new(),
            transfers: Vec::new(),
            shots: Shots::new(camera::whole(spec.view_box)),
            camera_steps: Vec::new(),
            liquids: Liquids::default(),
            camera_end: 0.0,
            model: Model::entering(entered),
            holds: Vec::new(),
            kept: RefCell::new(None),
            lights: lights::scene_lights(spec)?,
        };
        compositor.settle()?;
        Ok(compositor)
    }

    /// Channels of `instance`'s starting part poses and of its released parts, hidden, `index`
    /// being its place among the instances.
    fn part_channels(
        scene: &str,
        instance: &InstanceSpec,
        asset: &dyn Asset,
        index: usize,
    ) -> Result<Vec<(Slot, Channel)>, BuildError> {
        let mut channels = Vec::new();
        let posed = instance.parts.iter().map(|(part, pose)| (part, Some(pose)));
        let released = instance.released.iter().map(|part| (part, None));
        for (part, pose) in posed.chain(released) {
            if asset.info().part(part).is_none() {
                return Err(BuildError::UnknownPart {
                    scene: scene.to_owned(),
                    instance: instance.id.clone(),
                    part: part.clone(),
                });
            }
            let slot = || Slot::Part(index, part.clone());
            match pose {
                Some(pose) => channels.extend(pose.channels().map(|channel| (slot(), channel))),
                None => channels.push((
                    slot(),
                    Channel::constant(Prop::Opacity, Basis::Relative, 0.0),
                )),
            }
        }
        Ok(channels)
    }

    /// Parent, carrying part and anchor point of an instance attached at `anchor` of instance `to`,
    /// or drawn inside it when `contained`.
    fn mount(
        spec: &SceneSpec,
        drawings: &[Fitted<'_>],
        to: &str,
        anchor: &str,
        contained: bool,
    ) -> Result<Mount, BuildError> {
        let parent = spec
            .instances
            .iter()
            .position(|candidate| candidate.id == to)
            .ok_or_else(|| BuildError::UnknownInstance {
                scene: spec.id.clone(),
                step: usize::MAX,
                name: to.to_owned(),
            })?;
        let parent_asset = drawings[parent].asset(&spec.id)?;
        Mount::on(parent_asset.info(), parent, anchor, contained).ok_or_else(|| {
            BuildError::MissingPart {
                scene: spec.id.clone(),
                animation: if contained { "inside" } else { "attach" }.to_owned(),
                instance: to.to_owned(),
                kind: "anchor",
                name: anchor.to_owned(),
            }
        })
    }

    /// Gives every instance that rides on or lies inside a free instance, directly or not, the
    /// depth of that one, or fixes it to the frame with it. Fails when an instance fixed to the
    /// frame rides on or lies inside one the camera moves, and when a depth cannot hold.
    fn frame_carried(scene: &str, instances: &mut [Placed]) -> Result<(), BuildError> {
        let fail = |placed: &Placed, error| BuildError::Depth {
            scene: scene.to_owned(),
            instance: placed.spec.id.clone(),
            error,
        };
        for placed in instances.iter() {
            if let Some(depth) = placed.spec.depth
                && !(depth.is_finite() && depth > 0.0)
            {
                return Err(fail(placed, DepthError::NotPositive(depth)));
            }
        }
        for index in 0..instances.len() {
            let mut carrier = index;
            while let Some(mount) = &instances[carrier].mount {
                carrier = mount.parent;
            }
            let fixed = instances[carrier].spec.fixed;
            if instances[index].spec.fixed && !fixed {
                return Err(BuildError::FixedCarried {
                    scene: scene.to_owned(),
                    instance: instances[index].spec.id.clone(),
                    carrier: instances[carrier].spec.id.clone(),
                });
            }
            if let Some(depth) = instances[index].spec.depth {
                let around = instances[carrier].spec.shown_depth();
                if fixed {
                    return Err(fail(&instances[index], DepthError::Fixed));
                }
                if depth.total_cmp(&around).is_ne() {
                    let carrier = instances[carrier].spec.id.clone();
                    return Err(fail(
                        &instances[index],
                        DepthError::Carried {
                            depth,
                            carrier,
                            carried: around,
                        },
                    ));
                }
            }
            instances[index].spec.fixed = fixed;
            instances[index].spec.depth = instances[carrier].spec.depth;
        }
        Ok(())
    }

    /// Fails when following parents from some instance comes back to it.
    fn check_cycles(scene: &str, instances: &[Placed]) -> Result<(), BuildError> {
        for start in 0..instances.len() {
            let mut current = start;
            for _ in 0..=instances.len() {
                match &instances[current].mount {
                    Some(mount) => current = mount.parent,
                    None => break,
                }
                if current == start {
                    return Err(BuildError::AttachmentCycle {
                        scene: scene.to_owned(),
                        instance: instances[start].spec.id.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// The liquid of an instance stating `stated` as a scene continuing from `state` takes it,
/// holding the solids, extracts and liquids mixed in `state` gives, the solids `stated` carries
/// when `state` gives none, and `stated` with neither extracts nor liquids mixed in when `state`
/// gives nothing.
fn continued_liquid(stated: Option<&Liquid>, state: &InstanceState) -> Option<Liquid> {
    if state.carries.is_empty() && state.extracts.is_empty() && state.mixed.is_empty() {
        return stated.map(|liquid| Liquid {
            extracts: Vec::new(),
            mixed: Vec::new(),
            ..liquid.clone()
        });
    }
    let stated = stated.cloned().unwrap_or_default();
    Some(Liquid {
        carries: if state.carries.is_empty() {
            stated.carries
        } else {
            state.carries.clone()
        },
        extracts: state.extracts.clone(),
        mixed: state.mixed.clone(),
        ..stated
    })
}

/// Each solid the liquid of instance `index` carries that takes up a mass of grains, by its
/// index among the solids, with the index among `instances` of that mass.
///
/// # Errors
///
/// Returns [`LiquidError::Mass`] when an instance one names is no mass of grains lying inside
/// instance `index`.
fn uptake_masses(
    instances: &[Placed<'_>],
    index: usize,
) -> Result<Vec<(usize, usize)>, LiquidError> {
    let Some(liquid) = &instances[index].spec.liquid else {
        return Ok(Vec::new());
    };
    liquid
        .carries
        .iter()
        .enumerate()
        .filter_map(|(solid, carried)| Some((solid, carried.takes_up.as_ref()?)))
        .map(|(solid, uptake)| {
            instances
                .iter()
                .position(|placed| {
                    placed.spec.id == uptake.mass
                        && placed.spec.grains.is_some()
                        && placed
                            .mount
                            .as_ref()
                            .is_some_and(|mount| mount.contained && mount.parent == index)
                })
                .map(|mass| (solid, mass))
                .ok_or_else(|| LiquidError::Mass(uptake.mass.clone()))
        })
        .collect()
}

impl<'a> Compositor<'a> {
    /// Fails when `instance` starts in a state its asset lacks or states a piece outline that
    /// cannot be one.
    fn check_drawn(
        scene: &str,
        instance: &InstanceSpec,
        asset: &dyn Asset,
    ) -> Result<(), BuildError> {
        if let Some(state) = &instance.state
            && !asset.info().has_state(state)
        {
            return Err(BuildError::UnknownState {
                scene: scene.to_owned(),
                instance: instance.id.clone(),
                state: state.clone(),
            });
        }
        if let Some(piece) = &instance.piece
            && !valid_piece(piece)
        {
            return Err(BuildError::InvalidPiece {
                scene: scene.to_owned(),
                instance: instance.id.clone(),
            });
        }
        Ok(())
    }

    /// `instance` with the paints its liquid states resolved in its slots.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::Liquid`] when that liquid is invalid, two of its solids or two of
    /// its extracts resolving to one paint included.
    fn slotted_liquid(scene: &str, instance: &InstanceSpec) -> Result<InstanceSpec, BuildError> {
        let mut placed = instance.clone();
        let liquid = placed.liquid.take();
        placed.liquid = liquid.map(|liquid| painted(liquid, &placed.slots));
        if let Some(liquid) = &placed.liquid {
            liquid.check().map_err(|error| BuildError::Liquid {
                scene: scene.to_owned(),
                instance: instance.id.clone(),
                error,
            })?;
        }
        Ok(placed)
    }

    /// Fails when `instance` binds a part its asset lacks or a role the theme lacks.
    fn check_roles(
        scene: &str,
        instance: &InstanceSpec,
        asset: &dyn Asset,
        theme: &Theme,
    ) -> Result<(), BuildError> {
        if let Some(part) = instance
            .part_roles
            .keys()
            .find(|part| asset.info().part(part).is_none())
        {
            return Err(BuildError::UnknownPart {
                scene: scene.to_owned(),
                instance: instance.id.clone(),
                part: part.clone(),
            });
        }
        match instance
            .role
            .iter()
            .chain(instance.part_roles.values())
            .find(|role| theme.role(role).is_none())
        {
            Some(role) => Err(BuildError::Paint {
                scene: scene.to_owned(),
                instance: instance.id.clone(),
                error: PaintError::UnknownRole(role.clone()),
            }),
            None => Ok(()),
        }
    }

    /// Role instance `index`'s ink takes, its own binding or else the one where it rides.
    fn bound_role(&self, index: usize) -> Option<&str> {
        let placed = &self.instances[index];
        if let Some(role) = &placed.spec.role {
            return Some(role);
        }
        let mount = placed.mount.as_ref().filter(|mount| !mount.contained)?;
        match &mount.part {
            Some(part) => self.part_role(mount.parent, part),
            None => self.bound_role(mount.parent),
        }
    }

    /// Role the ink of `part` of instance `index` takes, the innermost bound part around it winning.
    fn part_role(&self, index: usize, part: &str) -> Option<&str> {
        let roles = &self.instances[index].spec.part_roles;
        self.part_chain(index, part)
            .iter()
            .find_map(|name| roles.get(name))
            .map(String::as_str)
            .or_else(|| self.bound_role(index))
    }

    /// `part` of instance `index` and the parts it is drawn inside, innermost first.
    fn part_chain(&self, index: usize, part: &str) -> Vec<String> {
        let info = self.instances[index].asset.info();
        let mut chain = Vec::new();
        let mut current = Some(part);
        while let Some(name) = current {
            chain.push(name.to_owned());
            current = info.part(name).and_then(|part| part.within.as_deref());
        }
        chain
    }

    /// Element id of the element `slot` drives.
    fn slot_element(&self, slot: &Slot) -> String {
        match slot {
            Slot::Root(index) => root_id(&self.instances[*index].key),
            Slot::Part(index, part) => part_id(&self.instances[*index].key, part),
            Slot::Overlay(index) => self.overlay_element_id(*index),
        }
    }

    fn location(&self, instance: Option<&str>, time: Option<(f64, f64)>) -> Location {
        Location {
            scene: Some(self.scene.clone()),
            instance: instance.map(str::to_owned),
            asset: None,
            time,
        }
    }

    fn diagnose(
        &mut self,
        code: DiagnosticCode,
        severity: Severity,
        message: String,
        location: Location,
    ) {
        self.diagnostics.push(Diagnostic {
            code,
            severity,
            message,
            location,
        });
    }

    fn pose(channels: &[(Slot, Channel)], slot: &Slot, time: f64) -> Pose {
        let mut track = Track::default();
        track.channels.extend(
            channels
                .iter()
                .filter(|(key, _)| key == slot)
                .map(|(_, channel)| channel.clone()),
        );
        track.pose_at(time)
    }

    fn step_rank(animation: &str) -> u8 {
        match animation {
            RELEASE => 0,
            CONTAIN => 1,
            _ => 2,
        }
    }

    fn step_order(first: &StepSpec, second: &StepSpec) -> std::cmp::Ordering {
        first.start.total_cmp(&second.start).then_with(|| {
            Self::step_rank(&first.animation).cmp(&Self::step_rank(&second.animation))
        })
    }

    /// `spec`'s steps with composites expanded and the paints they read turned into roles, each
    /// with the index of the step it came from.
    fn expanded_steps(&self, spec: &SceneSpec) -> Result<Vec<(usize, StepSpec)>, BuildError> {
        let mut acts: BTreeMap<_, _> = self
            .instances
            .iter()
            .map(|placed| {
                let act = placed.asset.info().act.as_deref();
                (placed.spec.id.as_str(), act.map_or(Act::Absent, Act::Named))
            })
            .collect();
        for step in &spec.steps {
            if step.animation == RELEASE
                && let Some(ParamValue::Text(name)) = step.params.get("as")
            {
                acts.entry(name.as_str()).or_insert(Act::Absent);
            }
        }
        let mut steps = composite::expand(
            &self.scene,
            self.duration,
            &spec.steps,
            self.registry,
            &spec.marks,
            &acts,
        )?
        .steps;
        for (_, step) in &mut steps {
            self.reader.read_step(step)?;
        }
        Ok(steps)
    }

    fn run(
        mut self,
        spec: SceneSpec,
        inherited: Option<CameraState>,
    ) -> Result<Built<StandardScene>, BuildError> {
        let entry_instances = self.instances.len();
        let steps = self.expanded_steps(&spec)?;
        let mut order: Vec<usize> = (0..steps.len()).collect();
        order.sort_by(|&first, &second| Self::step_order(&steps[first].1, &steps[second].1));
        for position in order {
            let (index, step) = &steps[position];
            self.apply_step(position, *index, step)?;
        }
        self.check_transfers()?;
        self.simulate(entry_instances)?;
        self.frame_entry(spec.camera.as_ref(), inherited, entry_instances)?;
        for (index, target, step) in std::mem::take(&mut self.camera_steps) {
            self.camera_step(index, target, &step)?;
        }
        self.add_displays(&spec.displays)?;
        let (root, tracks) = self.compose(spec.caption.as_ref())?;
        let view = self.view_box;
        let mut defs = vec![
            Element::new("clipPath").with("id", CLIP_ID).child(
                Element::new("rect")
                    .with("x", fmt_num(view.x))
                    .with("y", fmt_num(view.y))
                    .with("width", fmt_num(view.width))
                    .with("height", fmt_num(view.height)),
            ),
        ];
        let mut text = String::new();
        root.write(&mut text);
        for pattern in self.theme.pattern_defs() {
            if pattern
                .id()
                .is_some_and(|id| text.contains(&format!("url(#{id})")))
            {
                defs.push(pattern);
            }
        }
        let timeline = Timeline {
            view_box: self.view_box,
            duration: self.duration,
            defs,
            root,
            tracks,
        };
        self.check_conflicts(&timeline, &steps);
        self.check_bounds();
        self.check_pacing(&timeline, &steps, spec.allowances);
        self.check_waiting(&timeline, &steps);
        self.check_rushed(&timeline, &steps, spec.allowances);
        self.check_brief(&timeline, &steps, spec.allowances);
        self.check_crowded(&timeline, &steps, spec.allowances);
        self.check_covered(&timeline, &steps, spec.allowances)?;
        let count = timeline.root.count() + timeline.defs.iter().map(Element::count).sum::<usize>();
        let limit = spec.element_limit.unwrap_or(DEFAULT_ELEMENT_LIMIT);
        if count > limit {
            let location = self.location(None, None);
            self.diagnose(
                DiagnosticCode::ElementLimit,
                Severity::Warning,
                format!("{count} elements, limit {limit}"),
                location,
            );
        }
        let entry = self.state_at(&timeline, 0.0, self.shots.opening());
        let exit = self.state_at(&timeline, self.duration, self.shots.closing());
        let continued = self.continued(&timeline, &exit);
        let assets_used = self.assets_used.iter().cloned().collect();
        let instances = self
            .instances
            .iter()
            .filter(|placed| placed.key == placed.spec.id)
            .map(|placed| DrawnInstance {
                id: placed.spec.id.clone(),
                drawn: placed.spec.drawn.clone(),
                drawing: placed.drawing.name.clone(),
            })
            .collect();
        let values = self.values;
        let caption = spec.caption.as_ref().map(|caption| Caption {
            step: caption.step.clone(),
            text: substitute(&caption.text, &|key| {
                values
                    .and_then(|values| values.get(key))
                    .map(ToString::to_string)
            })
            .0,
        });
        Ok(Built {
            output: StandardScene {
                spec,
                timeline,
                entry,
                exit,
                assets_used,
                instances,
                caption,
                continued,
            },
            diagnostics: self.diagnostics,
        })
    }

    /// Instances visible in `exit`, placed and posed as they are there, an attached one keeping its
    /// parent and anchor.
    fn continued(&self, timeline: &Timeline, exit: &SceneState) -> Vec<InstanceSpec> {
        self.instances
            .iter()
            .enumerate()
            .filter(|(_, placed)| placed.key == placed.spec.id)
            .filter_map(|(index, placed)| {
                let state = exit.instances.get(&placed.spec.id)?;
                let pose = timeline
                    .tracks
                    .get(&root_id(&placed.key))
                    .map(|track| track.pose_at(self.duration))
                    .unwrap_or_default();
                let modelled = placed.spec.mechanics.is_some() && placed.mount.is_none();
                let (offset, turn) = state
                    .bodies
                    .as_ref()
                    .filter(|_| modelled)
                    .map_or(([0.0; 2], 0.0), |bodies| (bodies.offset, bodies.turn));
                let (x, y) = (
                    placed.placement.at.x + pose.translate_x - offset[0],
                    placed.placement.at.y + pose.translate_y - offset[1],
                );
                let at = match &placed.mount {
                    Some(mount) => [x - mount.anchor.x, y - mount.anchor.y],
                    None => [x, y],
                };
                let mut released = placed.spec.released.clone();
                released.extend(
                    self.released
                        .iter()
                        .filter(|(owner, _, _)| *owner == index)
                        .map(|(_, part, _)| part.clone()),
                );
                let parts = if modelled {
                    state
                        .parts
                        .iter()
                        .map(|(name, pose)| {
                            let shown = PartState {
                                opacity: pose.opacity,
                                draw: pose.draw,
                                ..PartState::default()
                            };
                            (name.clone(), shown)
                        })
                        .filter(|(_, pose)| *pose != PartState::default())
                        .collect()
                } else {
                    state.parts.clone()
                };
                Some(InstanceSpec {
                    at: at.into(),
                    state: state.state.clone(),
                    parts,
                    pose: PartState {
                        translate_x: 0.0,
                        translate_y: 0.0,
                        rotate: pose.rotate - turn,
                        ..pose.into()
                    },
                    released,
                    swing: state.swing.clone(),
                    sediment: state.sediment.clone(),
                    liquid: continued_liquid(placed.spec.liquid.as_ref(), state),
                    mechanics: placed
                        .spec
                        .mechanics
                        .clone()
                        .filter(|_| modelled || placed.spec.grains.is_some()),
                    bodies: state.bodies.clone().filter(|_| modelled),
                    grains: placed.spec.grains.map(|grains| {
                        state
                            .heap
                            .as_ref()
                            .and_then(|heap| u32::try_from(heap.grains.len()).ok())
                            .map_or(grains, Grains::new)
                    }),
                    heap: state.heap.clone(),
                    ..placed.spec.clone()
                })
            })
            .collect()
    }

    /// Instance indices of a step's targets, checked against the animation's requirements.
    fn resolve_targets(
        &self,
        index: usize,
        step: &StepSpec,
        animation: &dyn Animation,
    ) -> Result<Vec<usize>, BuildError> {
        let scene = || self.scene.clone();
        let mut indices = Vec::with_capacity(step.targets.len());
        for name in &step.targets {
            let found = self
                .instances
                .iter()
                .rposition(|placed| &placed.spec.id == name);
            indices.push(found.ok_or_else(|| BuildError::UnknownInstance {
                scene: scene(),
                step: index,
                name: name.clone(),
            })?);
        }
        let requirements = animation.requirements(&step.params);
        let (least, most) = (requirements.required(), requirements.targets.len());
        let count_ok = indices.len() >= least && (requirements.variadic || indices.len() <= most);
        if !count_ok {
            let expected = if requirements.variadic {
                format!("at least {least}")
            } else if least < most {
                format!("{least} to {most}")
            } else {
                most.to_string()
            };
            return Err(BuildError::TargetCount {
                scene: scene(),
                animation: step.animation.clone(),
                got: indices.len(),
                expected,
            });
        }
        for (position, &instance_index) in indices.iter().enumerate() {
            let Some(requirement) = requirements.for_target(position) else {
                continue;
            };
            let instance = &self.instances[instance_index].spec;
            let info = self.instances[instance_index].asset.info();
            let missing_part = requirement
                .parts
                .iter()
                .find(|part| info.part(part).is_none())
                .map(|name| ("part", name));
            let missing_state = requirement
                .states
                .iter()
                .find(|state| !info.has_state(state))
                .map(|name| ("state", name));
            let missing_anchor = requirement
                .anchors
                .iter()
                .find(|anchor| !info.anchors.contains_key(*anchor))
                .map(|name| ("anchor", name));
            if let Some((kind, name)) = missing_part.or(missing_anchor).or(missing_state) {
                return Err(BuildError::MissingPart {
                    scene: scene(),
                    animation: step.animation.clone(),
                    instance: instance.id.clone(),
                    kind,
                    name: name.clone(),
                });
            }
        }
        Ok(indices)
    }

    fn apply_step(
        &mut self,
        position: usize,
        index: usize,
        step: &StepSpec,
    ) -> Result<(), BuildError> {
        let placed = self.placed_step(index, step)?;
        let step = &*placed;
        let scene = self.scene.clone();
        let asked = match step.animation.as_str() {
            WIND => Some(self.wind(index, step)),
            PULL => Some(self.pull(index, step)),
            ADD_GRAINS => Some(self.add_grains(index, step)),
            FRAGMENT => Some(self.fragment(index, step)),
            RELEASE => Some(self.release(index, step)),
            PLACE_INTO | CONTAIN => Some(self.transfer_into(index, step)),
            _ => None,
        };
        if let Some(asked) = asked {
            // What these ask of the model of bodies moves it from the start.
            self.kept.take();
            return asked;
        }
        if step.animation == lights::LIGHT {
            return self.light_step(index, step);
        }
        if step.animation == HOLD {
            return self.hold(index, step);
        }
        if step.animation == CAMERA {
            let target = self.sole_target(index, step)?;
            self.camera_steps.push((index, target, step.clone()));
            return Ok(());
        }
        let animation = self.registry.animation(&step.animation).ok_or_else(|| {
            BuildError::UnknownAnimation {
                scene: scene.clone(),
                name: step.animation.clone(),
            }
        })?;
        let indices = self.resolve_targets(index, step, animation)?;
        let targets: Vec<Target<'_>> = indices
            .iter()
            .map(|&index| {
                let placed = &self.instances[index];
                Target {
                    instance: &placed.spec.id,
                    asset_name: &placed.drawing.name,
                    asset: placed.asset,
                    placement: placed.placement,
                    slots: &placed.spec.slots,
                    liquid: placed.spec.liquid.as_ref(),
                }
            })
            .collect();
        let overlay_base = self.overlays.len();
        let empty = Values::new();
        let channels = &self.channels;
        let earlier = |path: &TargetPath, time: f64| {
            Self::pose(channels, &slot_for(&indices, overlay_base, path), time)
        };
        let liquid = self.liquid_reader(&indices);
        let placed_in = |target: usize, time: f64| {
            let pose = |slot: &Slot, time: f64| Self::pose(channels, slot, time);
            self.parent_frame(indices[target], time, &pose).affine
        };
        let mut context = AnimationContext {
            start: step.start,
            end: step.end,
            view_box: self.view_box,
            targets: &targets,
            params: &step.params,
            values: self.values.unwrap_or(&empty),
            registry: self.registry,
            earlier: &earlier,
            liquid: &liquid,
            placed_in: &placed_in,
            out: StepOutput::default(),
        };
        animation
            .apply(&mut context)
            .map_err(|error| self.step_error(index, &step.animation, error.0))?;
        let mut output = context.out;
        for (_, channel) in &mut output.channels {
            channel.step = Some(position);
        }
        drop((targets, liquid, placed_in));
        self.merge_output(index, step, &indices, overlay_base, output)
    }

    /// Records one step's channels, state changes, overlays and diagnostics against the scene's instances.
    fn merge_output(
        &mut self,
        index: usize,
        step: &StepSpec,
        indices: &[usize],
        overlay_base: usize,
        output: StepOutput,
    ) -> Result<(), BuildError> {
        let StepOutput {
            channels,
            whirls,
            states,
            overlays,
            warnings,
            notes,
        } = output;
        let failure = |message| self.step_error(index, &step.animation, message);
        let slot_of = |path: &TargetPath| {
            let slot = slot_for(indices, overlay_base, path);
            match &slot {
                Slot::Root(instance) | Slot::Part(instance, _) if *instance == usize::MAX => {
                    Err(failure(format!("{path:?} is not a target")))
                }
                Slot::Part(instance, name)
                    if self.instances[*instance].asset.info().part(name).is_none() =>
                {
                    Err(BuildError::MissingPart {
                        scene: self.scene.clone(),
                        animation: step.animation.clone(),
                        instance: self.instances[*instance].spec.id.clone(),
                        kind: "part",
                        name: name.clone(),
                    })
                }
                Slot::Overlay(overlay) if *overlay >= overlay_base + overlays.len() => {
                    Err(failure(format!("{path:?} does not exist")))
                }
                _ => Ok(slot),
            }
        };
        let placed = channels
            .into_iter()
            .map(|(path, channel)| Ok((slot_of(&path)?, channel)))
            .collect::<Result<Vec<_>, BuildError>>()?;
        let whirled = whirls
            .into_iter()
            .map(|(path, channel)| Ok((slot_of(&path)?, channel)))
            .collect::<Result<Vec<_>, BuildError>>()?;
        self.keep_through(&placed, whirled.is_empty() && states.is_empty());
        let base = format!("{}:{}", step.animation, step.targets.join("+"));
        let mut parented: Vec<PlacedOverlay> = Vec::with_capacity(overlays.len());
        for overlay in overlays {
            let parent = match overlay.parent {
                Some(parent_index) => Some(*indices.get(parent_index).ok_or_else(|| {
                    failure(format!("overlay parent #{parent_index} is not a target"))
                })?),
                None => None,
            };
            let name = Self::overlay_name(&base, &self.overlays, &parented);
            let source = match &overlay.source {
                OverlaySource::Asset { name, .. } => name.clone(),
                OverlaySource::Drawing(_) | OverlaySource::Connector { .. } => {
                    step.animation.clone()
                }
            };
            let joins = match &overlay.source {
                OverlaySource::Connector { points, .. } => points
                    .iter()
                    .map(|point| self.joined_instance(index, step, indices, point))
                    .collect::<Result<Vec<_>, _>>()?,
                OverlaySource::Asset { .. } | OverlaySource::Drawing(_) => Vec::new(),
            };
            let under = self.beneath_overlay(index, step, &overlay)?;
            let depth = self.common_depth(indices);
            parented.push(PlacedOverlay {
                layer: self.overlays.len() + parented.len(),
                name,
                source,
                text: None,
                at: overlay.at,
                scale: overlay.scale,
                overlay,
                parent,
                joins,
                depth,
                under,
            });
        }
        self.channels.extend(placed);
        self.whirls.extend(whirled);
        self.overlays.extend(parented);
        for mut change in states {
            change.target = indices[change.target];
            self.states.push(change);
        }
        let time = Some((step.start, step.end));
        for (severity, messages) in [(Severity::Warning, warnings), (Severity::Note, notes)] {
            for message in messages {
                let location = self.location(step.targets.first().map(String::as_str), time);
                self.diagnose(
                    DiagnosticCode::Animation,
                    severity,
                    format!("{}: {message}", step.animation),
                    location,
                );
            }
        }
        Ok(())
    }

    /// Instance `overlay` of step `step`, number `index`, is drawn beneath, failing when the scene
    /// lacks the one it names.
    fn beneath_overlay(
        &self,
        index: usize,
        step: &StepSpec,
        overlay: &Overlay,
    ) -> Result<Option<usize>, BuildError> {
        let Some(name) = &overlay.under else {
            return Ok(None);
        };
        self.shown_copy(name, step.start)
            .map(Some)
            .ok_or_else(|| BuildError::UnknownInstance {
                scene: self.scene.clone(),
                step: index,
                name: name.clone(),
            })
    }

    /// Instance the connector point `point` of step `step`, number `index`, lies on, failing when
    /// it is no target or lacks the anchor.
    fn joined_instance(
        &self,
        index: usize,
        step: &StepSpec,
        indices: &[usize],
        point: &TargetPoint,
    ) -> Result<usize, BuildError> {
        let instance = indices
            .get(point.target)
            .copied()
            .filter(|&instance| instance != usize::MAX)
            .ok_or_else(|| {
                self.step_error(
                    index,
                    &step.animation,
                    format!(
                        "connector point on target #{} is not an instance",
                        point.target
                    ),
                )
            })?;
        if let Some(anchor) = &point.anchor
            && !self.instances[instance]
                .asset
                .info()
                .anchors
                .contains_key(anchor)
        {
            return Err(BuildError::MissingPart {
                scene: self.scene.clone(),
                animation: step.animation.clone(),
                instance: self.instances[instance].spec.id.clone(),
                kind: "anchor",
                name: anchor.clone(),
            });
        }
        Ok(instance)
    }

    /// The point `anchor` of instance `instance`, or its origin, fixed in the deepest element
    /// moving it, shifted by `offset`.
    fn control_point(&self, instance: usize, anchor: Option<&str>, offset: Point) -> ControlPoint {
        let placed = &self.instances[instance];
        let info = placed.asset.info();
        let at = anchor
            .and_then(|name| info.anchors.get(name))
            .copied()
            .unwrap_or(info.origin);
        let animated = self.animated_parts(instance);
        let carrier = anchor
            .and_then(|name| {
                info.parts
                    .iter()
                    .find(|part| part.anchors.iter().any(|carried| carried == name))
            })
            .and_then(|part| {
                self.part_chain(instance, &part.name)
                    .into_iter()
                    .find(|name| animated.contains(name))
            });
        match carrier {
            Some(part) => ControlPoint {
                element: part_id(&placed.key, &part),
                at,
                offset,
            },
            None => ControlPoint {
                element: root_id(&placed.key),
                at: placed.placement.affine().apply(at),
                offset,
            },
        }
    }

    /// Parent instance, position and scale of a value display.
    fn display_position(
        &self,
        display: &DisplaySpec,
        parent: Option<usize>,
    ) -> Result<(Option<usize>, Point, f64), BuildError> {
        let Some(index) = parent else {
            let [x, y] = display.at.unwrap_or([self.view_box.x, self.view_box.y]);
            return Ok((None, Point::new(x, y), display.scale));
        };
        let parent = &self.instances[index];
        let name = &parent.spec.id;
        let parent_asset = parent.asset;
        let anchor = display.anchor();
        let point = parent_asset
            .info()
            .anchors
            .get(anchor)
            .copied()
            .ok_or_else(|| BuildError::MissingPart {
                scene: self.scene.clone(),
                animation: format!("display {}", display.key),
                instance: name.clone(),
                kind: "anchor",
                name: anchor.to_owned(),
            })?;
        Ok((Some(index), point, display.scale / self.total_scale(index)))
    }

    fn add_displays(&mut self, displays: &[DisplaySpec]) -> Result<(), BuildError> {
        let mut copies = Vec::new();
        for display in displays {
            let asset_name = display.style.asset_name();
            let asset =
                self.registry
                    .asset(asset_name)
                    .ok_or_else(|| BuildError::UnknownAsset {
                        scene: self.scene.clone(),
                        name: asset_name.to_owned(),
                    })?;
            let parent = display
                .instance
                .as_deref()
                .map(|name| self.find_instance(usize::MAX, name))
                .transpose()?;
            let layer = self.overlays.len();
            self.add_display(display, asset, parent, layer)?;
            if let Some(parent) = parent {
                for (index, placed) in self.instances.iter().enumerate() {
                    if index != parent && placed.spec.id == self.instances[parent].spec.id {
                        copies.push((display, asset, Some(index), layer));
                    }
                }
            }
        }
        for (display, asset, parent, layer) in copies {
            self.add_display(display, asset, parent, layer)?;
        }
        Ok(())
    }

    fn add_display(
        &mut self,
        display: &DisplaySpec,
        asset: &dyn Asset,
        parent: Option<usize>,
        layer: usize,
    ) -> Result<(), BuildError> {
        let asset_name = display.style.asset_name();
        let (parent, at, scale) = self.display_position(display, parent)?;
        let value = self
            .values
            .and_then(|values| values.get(&display.key))
            .cloned();
        if value.is_none() && self.missing_values.insert(display.key.clone()) {
            let location = self.location(display.instance.as_deref(), None);
            self.diagnose(
                DiagnosticCode::MissingValue,
                Severity::Warning,
                format!(
                    "`{}` has no value, rendered as {}",
                    display.key,
                    crate::params::MISSING
                ),
                location,
            );
        }
        let mut drawing = asset.render();
        let shown = value
            .as_ref()
            .map_or_else(|| crate::params::MISSING.to_owned(), ToString::to_string);
        drawing.walk_text_mut(&mut |text| {
            *text = text
                .replace("{value}", &shown)
                .replace("{unit}", &display.unit);
        });
        let origin = asset.info().origin;
        let mut placed = Element::new("g")
            .with(
                "transform",
                format!(
                    "translate({} {}) scale({}) translate({} {})",
                    fmt_num(at.x),
                    fmt_num(at.y),
                    fmt_num(scale),
                    fmt_num(-origin.x),
                    fmt_num(-origin.y)
                ),
            )
            .child(drawing);
        if let DisplayStyle::Dial { min, max } = display.style {
            point_needle(&mut placed, asset, value.as_ref(), min, max);
        }
        self.assets_used.insert(asset_name.to_owned());
        let overlay = Overlay {
            parent: None,
            ..Overlay::drawing(placed)
        };
        let base = match &display.instance {
            Some(instance) => format!("display:{}@{instance}", display.key),
            None => format!("display:{}", display.key),
        };
        let name = if layer < self.overlays.len() {
            self.overlays[layer].name.clone()
        } else {
            Self::overlay_name(&base, &self.overlays, &[])
        };
        self.overlays.push(PlacedOverlay {
            layer,
            overlay,
            parent,
            name,
            source: asset_name.to_owned(),
            text: Some(format!("{shown}{}", display.unit)),
            at,
            scale,
            joins: Vec::new(),
            depth: 1.0,
            under: None,
        });
        Ok(())
    }

    /// Resolves colour tokens and `{key}` text in an imported drawing.
    fn finish_drawing(
        &mut self,
        element: &mut Element,
        owner: &str,
        slots: &BTreeMap<String, String>,
    ) -> Result<(), BuildError> {
        let mut unbound = BTreeSet::new();
        let theme = self.theme;
        let slot = |name: &str| -> String {
            slots.get(name).cloned().unwrap_or_else(|| {
                unbound.insert(name.to_owned());
                "ink/35".to_owned()
            })
        };
        let slot_cell = std::cell::RefCell::new(slot);
        let lookup = |name: &str| (slot_cell.borrow_mut())(name);
        if let Err(error) = resolve_paints(element, theme, &lookup) {
            return Err(BuildError::Paint {
                scene: self.scene.clone(),
                instance: owner.to_owned(),
                error,
            });
        }
        for name in unbound {
            let location = self.location(Some(owner), None);
            self.diagnose(
                DiagnosticCode::UnboundSlot,
                Severity::Warning,
                format!("slot `{name}` has no role, drawn as ink/35"),
                location,
            );
        }
        let values = self.values;
        let mut missing = Vec::new();
        element.walk_text_mut(&mut |text| {
            let (replaced, absent) = substitute(text, &|key| {
                values
                    .and_then(|values| values.get(key))
                    .map(ToString::to_string)
            });
            *text = replaced;
            missing.extend(absent);
        });
        for key in missing {
            if self.missing_values.insert(key.clone()) {
                let location = self.location(Some(owner), None);
                self.diagnose(
                    DiagnosticCode::MissingValue,
                    Severity::Warning,
                    format!(
                        "`{key}` has no value, rendered as {}",
                        crate::params::MISSING
                    ),
                    location,
                );
            }
        }
        Ok(())
    }

    /// Wraps `part-*` groups listed in `parts` and every `state-*` group in id-bearing `<g>`s, then
    /// prefixes ids. A wrapped part inside transformed groups gets their transform again on a `<g>`
    /// inside its wrapper, so the wrapper holds asset units.
    fn import(
        mut drawing: Element,
        prefix: &str,
        info: &AssetInfo,
        parts: &BTreeSet<String>,
        stumps: &BTreeSet<String>,
    ) -> Element {
        fn wrap(
            element: &mut Element,
            info: &AssetInfo,
            parts: &BTreeSet<String>,
            stumps: &BTreeSet<String>,
        ) {
            for child in &mut element.children {
                let Node::Element(inner) = child else {
                    continue;
                };
                wrap(inner, info, parts, stumps);
                let Some(id) = inner.id() else {
                    continue;
                };
                let part = id
                    .strip_prefix("part-")
                    .filter(|name| parts.contains(*name));
                if part.is_none()
                    && !id.starts_with("state-")
                    && !id
                        .strip_prefix("stump-")
                        .is_some_and(|name| stumps.contains(name))
                {
                    continue;
                }
                let frame = part
                    .and_then(|name| info.part(name))
                    .map(|part| part.frame)
                    .filter(|frame| *frame != Affine::default());
                let wrapper_id = format!("-{id}");
                let mut content = std::mem::take(inner);
                if let Some(frame) = frame {
                    content = Element::new("g")
                        .with(
                            "transform",
                            format!("matrix({})", frame.matrix().map(fmt_num).join(" ")),
                        )
                        .child(content);
                }
                *inner = Element::new("g").with("id", wrapper_id).child(content);
            }
        }
        wrap(&mut drawing, info, parts, stumps);
        drawing.prefix_ids(prefix);
        drawing
    }

    fn overlay_element(&mut self, index: usize) -> Result<(Element, Track), BuildError> {
        let overlay = self.overlays[index].overlay.clone();
        let id = self.overlay_element_id(index);
        let owner = id.clone();
        let mut content = match overlay.source {
            OverlaySource::Asset { name, state } => {
                let asset = self
                    .registry
                    .asset(&name)
                    .ok_or_else(|| BuildError::UnknownAsset {
                        scene: self.scene.clone(),
                        name: name.clone(),
                    })?;
                self.assets_used.insert(name);
                let mut drawing = match state {
                    Some(state) => asset.render_state(&state),
                    None => match &asset.info().default_state {
                        Some(state) => asset.render_state(state),
                        None => asset.render(),
                    },
                };
                let none = BTreeSet::new();
                drawing = Self::import(drawing, &format!("{id}-"), asset.info(), &none, &none);
                let origin = asset.info().origin;
                Element::new("g")
                    .with(
                        "transform",
                        format!(
                            "translate({} {}) scale({}) translate({} {})",
                            fmt_num(overlay.at.x),
                            fmt_num(overlay.at.y),
                            fmt_num(overlay.scale),
                            fmt_num(-origin.x),
                            fmt_num(-origin.y)
                        ),
                    )
                    .child(drawing)
            }
            OverlaySource::Drawing(mut drawing) => {
                drawing.prefix_ids(&format!("{id}-"));
                drawing
            }
            OverlaySource::Connector {
                points,
                bundling,
                width,
                dashes,
                role,
            } => {
                let points = points
                    .iter()
                    .zip(&self.overlays[index].joins)
                    .map(|(point, &instance)| {
                        self.control_point(instance, point.anchor.as_deref(), point.offset)
                    })
                    .collect();
                let mut path = Element::new("path").with("id", id);
                let fill = match width {
                    Width::Stroke(width) => {
                        path.set("fill", "none");
                        path.set("stroke", format!("role:{role}"));
                        path.set("stroke-width", fmt_num(width));
                        path.set("stroke-linecap", "round");
                        if let Some(Dashes { dash, gap }) = dashes {
                            path.set(
                                "stroke-dasharray",
                                format!("{} {}", fmt_num(dash), fmt_num(gap)),
                            );
                        }
                        None
                    }
                    Width::Taper(taper) => {
                        path.set("fill", format!("role:{role}"));
                        Some(Fill { taper, dashes })
                    }
                };
                self.finish_drawing(&mut path, &owner, &overlay.slots)?;
                let mut track = Track::new(Point::default());
                track.connector = Some(Connector {
                    points,
                    bundling,
                    fill,
                });
                overlay_showing(&mut track, overlay.showing);
                return Ok((path, track));
            }
        };
        self.finish_drawing(&mut content, &owner, &overlay.slots)?;
        let wrapper = Element::new("g").with("id", id).child(content);
        let mut track = Track::new(overlay.pivot.unwrap_or(overlay.at));
        overlay_showing(&mut track, overlay.showing);
        Ok((wrapper, track))
    }

    /// The state instance `index` starts in, empty when it has none, and its changes in order.
    fn shown_states(&self, index: usize) -> (&str, Vec<&StateChange>) {
        let placed = &self.instances[index];
        let initial = placed
            .spec
            .state
            .as_deref()
            .or(placed.asset.info().default_state.as_deref())
            .unwrap_or_default();
        let mut changes: Vec<_> = self
            .states
            .iter()
            .filter(|change| change.target == index)
            .collect();
        changes.sort_by(|first, second| first.time.total_cmp(&second.time));
        (initial, changes)
    }

    /// Each state instance `index` shows through the scene, empty when it has none, with when it
    /// starts to, in order.
    fn states_through(&self, index: usize) -> impl DoubleEndedIterator<Item = (f64, &str)> {
        let (initial, changes) = self.shown_states(index);
        core::iter::once((f64::NEG_INFINITY, initial)).chain(
            changes
                .into_iter()
                .map(|change| (change.time, change.state.as_str())),
        )
    }

    /// The state instance `index` shows at `time`, the one it changes to while it changes, empty
    /// when it has none.
    fn shown_state(&self, index: usize, time: f64) -> &str {
        self.states_through(index)
            .rfind(|(from, _)| *from <= time + 1e-9)
            .map_or("", |(_, state)| state)
    }

    /// Ids of the groups instance `index` hides in the state it starts in.
    fn hidden_at_start(&self, index: usize) -> Vec<String> {
        self.hidden_groups(index, self.shown_states(index).0)
    }

    /// Ids of the groups instance `index` hides while it shows `shown`.
    fn hidden_groups(&self, index: usize, shown: &str) -> Vec<String> {
        let placed = &self.instances[index];
        let states = placed.asset.info().states.iter();
        states
            .filter(|state| *state != shown)
            .map(|state| state_id(&placed.key, state))
            .collect()
    }

    /// One opacity track per state group of instance `index`, switching at its state changes.
    fn add_state_tracks(&self, index: usize, tracks: &mut BTreeMap<String, Track>) {
        let info = self.instances[index].asset.info();
        if info.states.is_empty() {
            return;
        }
        let (initial, changes) = self.shown_states(index);
        for state in &info.states {
            let mut track = Track::new(Point::default());
            track.channels.push(state_channel(state, initial, &changes));
            tracks.insert(state_id(&self.instances[index].key, state), track);
        }
    }

    /// Adds every recorded channel to the track of the element it drives, the opacity of an overlay
    /// shown only in the poster going to the poster.
    fn attach_channels(&self, tracks: &mut BTreeMap<String, Track>) {
        for (slot, channel) in &self.channels {
            let (id, poster) = match slot {
                Slot::Root(_) | Slot::Part(..) => (self.slot_element(slot), false),
                Slot::Overlay(overlay) => (
                    self.overlay_element_id(*overlay),
                    self.overlays[*overlay].overlay.showing == Showing::Poster
                        && channel.prop == Prop::Opacity,
                ),
            };
            if let Some(track) = tracks.get_mut(&id) {
                if poster {
                    track.poster.push(channel.clone());
                } else {
                    track.channels.push(channel.clone());
                }
            }
        }
    }

    fn swap(&mut self, instance: usize, time: f64, appears: bool) {
        let times = self.swaps.entry(instance).or_default();
        if appears {
            times.appears = Some(time);
        } else {
            times.disappears = Some(time);
        }
        self.channels
            .push((Slot::Root(instance), swap_channel(time, appears)));
    }

    /// Times `instance` is drawn in, from the latest its rides appear to the earliest they leave.
    fn present(&self, mut instance: usize) -> std::ops::Range<f64> {
        let mut present = f64::NEG_INFINITY..f64::INFINITY;
        loop {
            if let Some(times) = self.swaps.get(&instance) {
                present.start =
                    libm::fmaximum_num(present.start, times.appears.unwrap_or(f64::NEG_INFINITY));
                present.end =
                    libm::fminimum_num(present.end, times.disappears.unwrap_or(f64::INFINITY));
            }
            let Some(mount) = &self.instances[instance].mount else {
                return present;
            };
            instance = mount.parent;
        }
    }

    /// The copy of instance `name` drawn at `time`, the latest one when none is, absent when the
    /// scene has no such instance.
    fn shown_copy(&self, name: &str, time: f64) -> Option<usize> {
        let mut copies = (0..self.instances.len())
            .rev()
            .filter(|&index| self.instances[index].spec.id == name);
        copies
            .clone()
            .find(|&index| self.present(index).contains(&time))
            .or_else(|| copies.next())
    }

    /// Instance the stream leaving instance `index` from `time` on is drawn beneath.
    fn beneath_stream(&self, index: usize, time: f64) -> Option<usize> {
        self.instances[index]
            .spec
            .stream_under
            .as_ref()
            .and_then(|name| self.shown_copy(name, time))
    }

    /// Fails when a stream is to be drawn beneath an instance the scene lacks.
    fn check_streams(&self) -> Result<(), BuildError> {
        for Placed { spec, .. } in &self.instances {
            if let Some(under) = &spec.stream_under
                && self.instances.iter().all(|other| other.spec.id != *under)
            {
                return Err(BuildError::UnknownStreamUnder {
                    scene: self.scene.clone(),
                    instance: spec.id.clone(),
                    under: under.clone(),
                });
            }
        }
        Ok(())
    }

    fn undrawn(&self, instance: usize) -> bool {
        self.present(instance).is_empty()
    }

    fn add_part_tracks(
        &self,
        index: usize,
        parts: &BTreeSet<String>,
        tracks: &mut BTreeMap<String, Track>,
    ) {
        let placed = &self.instances[index];
        let info = placed.asset.info();
        for name in parts {
            let track = info.part(name).map_or_else(Track::default, |part| Track {
                pivot: part.pivot,
                axis: part.axis,
                to_parent: part
                    .frame
                    .inverse()
                    .expect("parsing refuses a part its groups flatten"),
                ..Track::default()
            });
            tracks.insert(part_id(&placed.key, name), track);
        }
        for (owner, part, time) in &self.released {
            if *owner == index {
                let mut track = Track::new(Point::default());
                track.channels.push(swap_channel(*time, true));
                tracks.insert(stump_id(&placed.key, part), track);
            }
        }
    }

    /// Parts of instance `index` some channel drives or some instance rides.
    fn animated_parts(&self, index: usize) -> BTreeSet<String> {
        self.channels
            .iter()
            .filter_map(|(slot, _)| match slot {
                Slot::Part(owner, name) if *owner == index => Some(name.clone()),
                _ => None,
            })
            .chain(self.instances.iter().filter_map(|child| {
                child
                    .mount
                    .as_ref()
                    .filter(|mount| mount.parent == index)
                    .and_then(|mount| mount.part.clone())
            }))
            .collect()
    }

    fn compose(
        &mut self,
        caption: Option<&Caption>,
    ) -> Result<(Element, BTreeMap<String, Track>), BuildError> {
        self.check_streams()?;
        let mut tracks: BTreeMap<String, Track> = BTreeMap::new();
        let mut root = Element::new("g");
        let DrawnOverlays {
            scene: scene_overlays,
            instances: mut instance_overlays,
        } = self.overlay_elements(&mut tracks)?;
        let mut pieces = Vec::with_capacity(self.instances.len());
        let mut surfaces = Vec::new();
        let mut streams = Vec::new();
        let mut flowed = self.flow();
        for index in 0..self.instances.len() {
            if self.undrawn(index) {
                pieces.push(None);
                continue;
            }
            let (asset, placement) = (self.instances[index].asset, self.instances[index].placement);
            let id = self.instances[index].key.clone();
            let slots = self.instances[index].spec.slots.clone();
            let info = asset.info();
            let Flowed {
                liquid,
                stream: flowing,
            } = flowed.remove(&index).unwrap_or(Flowed {
                liquid: None,
                stream: None,
            });
            let mut animated_parts = self.animated_parts(index);
            if liquid.is_some() {
                animated_parts.insert(LIQUID_PART.to_owned());
            }
            let mut drawing = self.drawing(index, &animated_parts);
            if let Some(poured) = &liquid {
                pour(&mut drawing, &id, &self.hidden_at_start(index), poured);
            }
            self.add_shines(index, &id, &mut drawing, liquid.as_ref(), &mut tracks);
            self.finish_drawing(&mut drawing, &id, &slots)?;
            if let Some(Flowing { outlines, start }) = flowing {
                let mut poured = Vec::new();
                pour_stream(
                    &drawing,
                    &id,
                    (outlines, liquid.as_ref()),
                    &mut poured,
                    &mut tracks,
                );
                let depth = self.instances[index].spec.shown_depth();
                let under = self.beneath_stream(index, start);
                streams.extend(poured.into_iter().map(|element| Loose {
                    element,
                    depth,
                    under,
                }));
            }
            if let Some(poured) = liquid {
                surfaces.push((id.clone(), poured));
            }
            divide_strokes(&mut drawing, self.stroke_scale(index));
            let drawing = self.scatter(index, &id, drawing, &mut tracks)?;
            let affine = placement.affine().matrix();
            let mut placed = Element::new("g").with(
                "transform",
                format!("matrix({})", affine.map(fmt_num).join(" ")),
            );
            let (mut behind, mut front) = instance_overlays.remove(&index).unwrap_or_default();
            for overlay in behind.iter_mut().chain(&mut front) {
                divide_strokes(overlay, self.total_scale(index));
            }
            placed
                .children
                .extend(behind.into_iter().map(Node::Element));
            let drawing_index = placed.children.len();
            placed.push(drawing);
            pieces.push(Some((placed, front, drawing_index)));
            let mut root_track = Track::new(placement.to_scene(info.pivot));
            root_track.strokes = if self.instances[index].spec.strokes_follow_size {
                Strokes::Sized
            } else {
                Strokes::Kept
            };
            tracks.insert(root_id(&id), root_track);
            self.add_part_tracks(index, &animated_parts, &mut tracks);
            self.add_bend_tracks(index, &id, &mut tracks);
            self.add_state_tracks(index, &mut tracks);
        }
        self.attach_channels(&mut tracks);
        add_surface_tracks(surfaces, &mut tracks);
        let (mut free, fixed) = self.nest(pieces, &tracks)?;
        let streams = self.slip_under(&mut free, streams, |own, _| own);
        let over = self.slip_under(&mut free, scene_overlays, |_, around| around);
        let content = free.into_iter().chain(streams).chain(over);
        root.children = self.at_depths(content, &mut tracks);
        self.add_turnovers(&mut root, &mut tracks);
        self.frame_content(&mut root, fixed, &mut tracks);
        if let Some(caption) = caption {
            let mut element = self.caption_element(caption);
            self.finish_drawing(&mut element, "caption", &BTreeMap::new())?;
            root.push(element);
        }
        Ok((root, tracks))
    }

    /// The depth of every one of `instances` when they share one and none is fixed to the frame,
    /// else 1.
    fn common_depth(&self, instances: &[usize]) -> f64 {
        let mut depths = instances
            .iter()
            .map(|&index| self.instances[index].spec.shown_depth());
        depths
            .next()
            .filter(|first| depths.all(|depth| depth.total_cmp(first).is_eq()))
            .unwrap_or(1.0)
    }

    /// `content`, each element after its depth, in its order, every run of one depth other than 1
    /// in a group that gives it its share of the camera's motion.
    fn at_depths(
        &self,
        content: impl Iterator<Item = Deep>,
        tracks: &mut BTreeMap<String, Track>,
    ) -> Vec<Node> {
        let mut drawn: Vec<Node> = Vec::new();
        let mut groups = 0_usize;
        let mut last = 1.0_f64;
        for (depth, element) in content {
            let apart = depth.total_cmp(&1.0).is_ne();
            if apart && depth.total_cmp(&last).is_ne() {
                groups += 1;
                let id = format!("{DEPTH_ID}{groups}");
                drawn.push(Node::Element(Element::new("g").with("id", id.clone())));
                tracks.insert(id, self.shots.track(self.view_box, Some(depth)));
            }
            match drawn.last_mut() {
                Some(Node::Element(group)) if apart => group.push(element),
                _ => drawn.push(Node::Element(element)),
            }
            last = depth;
        }
        drawn
    }

    /// Moves what `root` holds into the group the camera moves, puts the groups `fixed` to the
    /// frame over it and cuts both at the frame.
    fn frame_content(
        &self,
        root: &mut Element,
        fixed: Vec<Element>,
        tracks: &mut BTreeMap<String, Track>,
    ) {
        let mut framed = Element::new("g")
            .with("id", CAMERA_ID)
            .with("stroke-width", "1");
        framed.children = std::mem::take(&mut root.children);
        root.push(framed);
        if !fixed.is_empty() {
            let mut layer = Element::new("g").with("id", FIXED_ID);
            layer.children = fixed.into_iter().map(Node::Element).collect();
            root.push(layer);
        }
        root.set("clip-path", format!("url(#{CLIP_ID})"));
        tracks.insert(CAMERA_ID.to_owned(), self.shots.track(self.view_box, None));
    }

    /// Puts each of `loose` directly beneath the group in `free` of the free instance it is under
    /// or that carries the one it is under, at the depth `depth_of` picks from its own and that
    /// group's. Returns the rest, drawn over every instance the camera moves.
    fn slip_under(
        &self,
        free: &mut Vec<Deep>,
        loose: Vec<Loose>,
        depth_of: impl Fn(f64, f64) -> f64,
    ) -> Vec<Deep> {
        let mut over = Vec::with_capacity(loose.len());
        for Loose {
            element,
            depth,
            under,
        } in loose
        {
            let beneath = under.and_then(|mut carrier| {
                while let Some(mount) = &self.instances[carrier].mount {
                    carrier = mount.parent;
                }
                let id = root_id(&self.instances[carrier].key);
                free.iter()
                    .position(|(_, group)| group.id() == Some(id.as_str()))
            });
            match beneath {
                Some(position) => {
                    free.insert(position, (depth_of(depth, free[position].0), element));
                }
                None => over.push((depth, element)),
            }
        }
        over
    }

    /// Drawn overlays, their tracks added to `tracks`.
    fn overlay_elements(
        &mut self,
        tracks: &mut BTreeMap<String, Track>,
    ) -> Result<DrawnOverlays, BuildError> {
        let mut scene_overlays = Vec::new();
        let mut instance_overlays: BTreeMap<usize, (Vec<Element>, Vec<Element>)> = BTreeMap::new();
        for index in 0..self.overlays.len() {
            let placed = &self.overlays[index];
            if placed
                .parent
                .iter()
                .chain(&placed.joins)
                .any(|&instance| self.undrawn(instance))
            {
                continue;
            }
            let (element, mut track) = self.overlay_element(index)?;
            let id = element.id().unwrap_or_default().to_owned();
            if self.overlays[index].parent.is_some() {
                track.strokes = Strokes::Kept;
            }
            tracks.insert(id, track);
            let PlacedOverlay {
                overlay,
                parent,
                depth,
                under,
                ..
            } = &self.overlays[index];
            match parent {
                Some(instance) => {
                    let entry = instance_overlays.entry(*instance).or_default();
                    if overlay.behind {
                        entry.0.push(element);
                    } else {
                        entry.1.push(element);
                    }
                }
                None => scene_overlays.push(Loose {
                    element,
                    depth: *depth,
                    under: *under,
                }),
            }
        }
        Ok(DrawnOverlays {
            scene: scene_overlays,
            instances: instance_overlays,
        })
    }

    /// Instance `index`'s drawing recoloured by its bindings, with the stumps of released parts
    /// shown and ids prefixed, `animated_parts` and parts released in this scene wrapped for tracks.
    fn drawing(&self, index: usize, animated_parts: &BTreeSet<String>) -> Element {
        let placed = &self.instances[index];
        let mut raw = placed.asset.render();
        if let Some(bends) = self.model.bends.get(&index) {
            bend(&mut raw, bends);
        }
        rebind(
            &mut raw,
            self.bound_role(index),
            &placed.spec.part_roles,
            &Default::default(),
        );
        let timed: BTreeSet<String> = self
            .released
            .iter()
            .filter(|(owner, _, _)| *owner == index)
            .map(|(_, part, _)| part.clone())
            .collect();
        reveal_stumps(&mut raw, &|name| {
            timed.contains(name) || placed.spec.released.contains(name)
        });
        if let Some(piece) = &placed.spec.piece {
            let points: Vec<String> = piece
                .iter()
                .map(|[x, y]| format!("{},{}", fmt_num(*x), fmt_num(*y)))
                .collect();
            let clip = Element::new("clipPath")
                .with("id", "-piece")
                .child(Element::new("polygon").with("points", points.join(" ")));
            let mut shown = Element::new("g").with("clip-path", "url(#-piece)");
            shown.children = std::mem::take(&mut raw.children);
            raw.children = vec![Node::Element(clip), Node::Element(shown)];
        }
        Self::import(
            raw,
            &format!("{}-", placed.key),
            placed.asset.info(),
            animated_parts,
            &timed,
        )
    }

    /// `part` of instance `target` with the parts nested in it, and the instances riding them with
    /// what is attached to those.
    fn carried_with(&self, target: usize, part: &str) -> (Vec<String>, Vec<usize>) {
        let carried: Vec<String> = self.instances[target]
            .asset
            .info()
            .parts
            .iter()
            .filter(|candidate| {
                self.part_chain(target, &candidate.name)
                    .iter()
                    .any(|name| name == part)
            })
            .map(|candidate| candidate.name.clone())
            .collect();
        let riders = (0..self.instances.len())
            .filter(|&child| {
                self.instances[child].mount.as_ref().is_some_and(|mount| {
                    mount.parent == target
                        && mount
                            .part
                            .as_ref()
                            .is_some_and(|ridden| carried.contains(ridden))
                })
            })
            .flat_map(|rider| self.subtree(rider))
            .collect();
        (carried, riders)
    }

    /// Puts each attached instance's group into its parent, in front of the parent's drawing or
    /// inside the carrying part, and each contained one under the container's `front`, and ranks
    /// instances in drawing order, contents before attachments and what the camera moves before
    /// what is fixed to the frame. Returns the free groups the camera moves, each after its depth,
    /// and those fixed to the frame.
    fn nest(
        &mut self,
        mut pieces: Vec<Option<(Element, Vec<Element>, usize)>>,
        tracks: &BTreeMap<String, Track>,
    ) -> Result<(Vec<Deep>, Vec<Element>), BuildError> {
        let depth = |mut index: usize| {
            let mut depth = 0_usize;
            while let Some(mount) = &self.instances[index].mount {
                index = mount.parent;
                depth += 1;
            }
            depth
        };
        let mut deepest_first: Vec<usize> = (0..self.instances.len()).collect();
        deepest_first.sort_by_key(|&index| {
            (
                std::cmp::Reverse(depth(index)),
                !self.instances[index]
                    .mount
                    .as_ref()
                    .is_some_and(|mount| mount.contained),
                index,
            )
        });
        let mut free = Vec::new();
        for index in deepest_first {
            let Some((mut placed, front, _)) = pieces[index].take() else {
                continue;
            };
            placed.children.extend(front.into_iter().map(Node::Element));
            let element = Element::new("g")
                .with("id", root_id(&self.instances[index].key))
                .child(placed);
            let Some(mount) = &self.instances[index].mount else {
                free.push((index, element));
                continue;
            };
            let parent_key = &self.instances[mount.parent].key;
            let element = if mount.contained && !self.mass(index) {
                self.clipped(index, mount.parent, element)
            } else {
                element
            };
            let (parent, _, drawing_index) = pieces[mount.parent]
                .as_mut()
                .expect("a parent is composed after its attachments");
            let holder = match &mount.part {
                Some(part) => parent
                    .find_mut(&part_id(parent_key, part))
                    .expect("a carrying part is wrapped"),
                None => parent,
            };
            if mount.contained {
                let (drawing, inherited) = if mount.part.is_some() {
                    (holder, Affine::default())
                } else {
                    let Node::Element(drawing) = &mut holder.children[*drawing_index] else {
                        unreachable!("a holder contains its drawing");
                    };
                    let inherited = drawing
                        .get("transform")
                        .and_then(Affine::parse)
                        .unwrap_or_default();
                    (drawing, inherited)
                };
                insert_content(
                    drawing,
                    &format!("{parent_key}-front"),
                    element,
                    tracks,
                    inherited,
                )
                .map_err(|reason| BuildError::Containment {
                    scene: self.scene.clone(),
                    instance: parent_key.clone(),
                    reason,
                })?;
            } else {
                holder.push(element);
            }
        }
        free.sort_by_key(|(index, _)| *index);
        self.rank_layers();
        let (fixed, framed): (Vec<_>, Vec<_>) = free
            .into_iter()
            .partition(|(index, _)| self.instances[*index].spec.fixed);
        let framed = framed
            .into_iter()
            .map(|(index, element)| (self.instances[index].spec.shown_depth(), element))
            .collect();
        let fixed = fixed.into_iter().map(|(_, element)| element).collect();
        Ok((framed, fixed))
    }

    /// Ranks instances in drawing order, free ones by their place among the instances, what the
    /// camera moves before what is fixed to the frame, each followed by what it carries, contents
    /// before attachments.
    fn rank_layers(&mut self) {
        self.layers = vec![0; self.instances.len()];
        let mut rank = 0;
        let mut pending: Vec<usize> = (0..self.instances.len())
            .rev()
            .filter(|&index| self.instances[index].mount.is_none())
            .collect();
        pending.sort_by_key(|&index| !self.instances[index].spec.fixed);
        while let Some(index) = pending.pop() {
            self.layers[index] = rank;
            rank += 1;
            let instances = &self.instances;
            let riding = |contained: bool| {
                (0..instances.len()).rev().filter(move |&child| {
                    instances[child]
                        .mount
                        .as_ref()
                        .is_some_and(|mount| mount.parent == index && mount.contained == contained)
                })
            };
            pending.extend(riding(false).chain(riding(true)));
        }
    }

    /// Contained instance `index`'s group wrapped in one clipped by the `inside` shape of instance
    /// `container` and the region past its mouth, or left as it is when the container has no
    /// `inside` shape.
    fn clipped(&self, index: usize, container: usize, element: Element) -> Element {
        let id = clip_id(&self.instances[index].key);
        match self.inside_clip(container, &id, Affine::default()) {
            Some(clip) => Element::new("g")
                .with("clip-path", format!("url(#{id})"))
                .child(clip)
                .child(element),
            None => element,
        }
    }

    /// `<clipPath>` `id` of the `inside` shape of instance `container`, for an element whose units
    /// `within` maps to those the contents of the container lie in, or `None` when the container
    /// has no inside.
    fn inside_clip(&self, container: usize, id: &str, within: Affine) -> Option<Element> {
        let mut shape = self.instances[container].asset.info().inside.clone()?;
        for paint in paint_attributes().iter().chain(&["style"]) {
            shape.remove(paint);
        }
        let back = if within == Affine::default() {
            None
        } else {
            let back = within.inverse()?.matrix().map(fmt_num).join(" ");
            Some(format!("matrix({back})"))
        };
        if let Some(back) = &back {
            let own = shape
                .get("transform")
                .map(|own| format!(" {own}"))
                .unwrap_or_default();
            shape.set("transform", format!("{back}{own}"));
        }
        let mut clip = Element::new("clipPath").with("id", id).child(shape);
        if let Some(corners) = past_mouth(self.instances[container].asset.info()) {
            let mut beyond = Element::new("path").with(
                "d",
                crate::timeline::path_data(
                    &[Contour {
                        corners: corners.len(),
                        closed: true,
                    }],
                    &corners,
                ),
            );
            if let Some(back) = back {
                beyond.set("transform", back);
            }
            clip = clip.child(beyond);
        }
        Some(clip)
    }

    /// Gives every part its track turns over, scaling it through zero, a copy drawn last among the
    /// part's siblings and shown while it is turned over, the part itself hidden meanwhile, so a
    /// folded panel lands on top.
    fn add_turnovers(&self, root: &mut Element, tracks: &mut BTreeMap<String, Track>) {
        let samples = self.sample_times(20.0);
        for placed in &self.instances {
            for part in &placed.asset.info().parts {
                let id = part_id(&placed.key, &part.name);
                let Some((turned, switches)) = tracks
                    .get(&id)
                    .map(|track| turnovers(track, &samples))
                    .filter(|(turned, switches)| *turned || !switches.is_empty())
                else {
                    continue;
                };
                let parent = parent_of(root, &id).expect("a tracked part is drawn");
                let original = parent
                    .elements_mut()
                    .find(|child| child.id() == Some(id.as_str()))
                    .expect("the parent holds the part");
                let mut copy = original.clone();
                let mut copied = Vec::new();
                copy.walk_mut(&mut |element| {
                    if let Some(inner) = element.id().map(str::to_owned) {
                        element.set("id", format!("{inner}{FLIPPED}"));
                        copied.push(inner);
                    }
                });
                *original = Element::new("g")
                    .with("id", format!("{id}{UNFLIPPED}"))
                    .child(std::mem::take(original));
                parent.push(copy);
                for inner in copied {
                    let Some(track) = tracks.get(&inner).cloned() else {
                        continue;
                    };
                    tracks.insert(format!("{inner}{FLIPPED}"), track);
                }
                tracks
                    .entry(format!("{id}{FLIPPED}"))
                    .or_default()
                    .channels
                    .push(toggle_channel(turned, &switches));
                let mut hidden = Track::new(Point::default());
                hidden.channels.push(toggle_channel(!turned, &switches));
                tracks.insert(format!("{id}{UNFLIPPED}"), hidden);
            }
        }
    }

    fn caption_element(&self, caption: &Caption) -> Element {
        let height = self.view_box.height;
        let size = libm::fmaximum_num(height * 0.045, 8.0);
        Element::new("g")
            .with("class", compile::CAPTION_CLASS)
            .child(
                Element::new("text")
                    .with("x", fmt_num(self.view_box.x + size * 0.8))
                    .with("y", fmt_num(self.view_box.bottom() - size * 0.8))
                    .with("font-family", "sans-serif")
                    .with("font-size", fmt_num(size))
                    .with("fill", "role:ink")
                    .child(
                        Element::new("tspan")
                            .with("font-weight", "bold")
                            .child(caption.step.as_str()),
                    )
                    .child(Node::Text(format!(" {}", caption.text))),
            )
    }

    fn check_conflicts(&mut self, timeline: &Timeline, steps: &[(usize, StepSpec)]) {
        let mut found = Vec::new();
        for (id, track) in &timeline.tracks {
            if id.ends_with(FLIPPED) {
                continue;
            }
            let mut reported = BTreeSet::new();
            for (index, first) in track.channels.iter().enumerate() {
                for second in &track.channels[index + 1..] {
                    if first.prop != second.prop
                        || first.step.is_none()
                        || second.step.is_none()
                        || first.step == second.step
                    {
                        continue;
                    }
                    let (Some(first_span), Some(second_span)) =
                        (first.active_span(), second.active_span())
                    else {
                        continue;
                    };
                    if first_span.0 < second_span.1 - 1e-6
                        && second_span.0 < first_span.1 - 1e-6
                        && reported.insert(first.prop)
                    {
                        found.push((
                            id.clone(),
                            first.prop,
                            (
                                libm::fmaximum_num(first_span.0, second_span.0),
                                libm::fminimum_num(first_span.1, second_span.1),
                            ),
                            first.step,
                            second.step,
                        ));
                    }
                }
            }
        }
        for (id, prop, span, first, second) in found {
            let instance = id.split("--").next().unwrap_or(&id).to_owned();
            let location = self.location(Some(&instance), Some(span));
            self.diagnose(
                DiagnosticCode::PropertyConflict,
                Severity::Warning,
                format!(
                    "steps {} and {} both drive {prop:?} of `{id}`",
                    steps[first.unwrap_or_default()].0,
                    steps[second.unwrap_or_default()].0
                ),
                location,
            );
        }
    }

    /// Evenly spaced instants with at most one million intervals.
    fn sample_times(&self, per_second: f64) -> Vec<f64> {
        let steps = (self.duration * per_second).ceil().clamp(1.0, 1e6);
        debug_assert!(steps.is_finite(), "scene durations are finite");
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number clamped to 1..=1e6"
        )]
        let count = steps as u32;
        (0..=count)
            .map(|sample| self.duration * f64::from(sample) / f64::from(count))
            .collect()
    }

    /// Scene frame of the units instance `index` is placed in, poses read through `pose`.
    fn parent_frame(&self, index: usize, time: f64, pose: &dyn Fn(&Slot, f64) -> Pose) -> Frame {
        match &self.instances[index].mount {
            None => Frame::SCENE,
            Some(mount) => self.part_frame(mount.parent, mount.part.as_deref(), time, pose),
        }
    }

    /// Scene frame of `part` of instance `index`, moved by every part it is drawn inside.
    fn part_frame(
        &self,
        index: usize,
        part: Option<&str>,
        time: f64,
        pose: &dyn Fn(&Slot, f64) -> Pose,
    ) -> Frame {
        let mut frame = self.frame(index, time, pose);
        let Some(part) = part else {
            return frame;
        };
        let info = self.instances[index].asset.info();
        for name in self.part_chain(index, part).into_iter().rev() {
            let (pivot, axis) = info
                .part(&name)
                .map_or_else(|| (Point::default(), 0.0), |part| (part.pivot, part.axis));
            frame = frame.within(&pose(&Slot::Part(index, name), time), pivot, axis, None);
        }
        frame
    }

    /// Finds the only target of a step.
    fn sole_target(&self, index: usize, step: &StepSpec) -> Result<usize, BuildError> {
        let [name] = step.targets.as_slice() else {
            return Err(BuildError::TargetCount {
                scene: self.scene.clone(),
                animation: step.animation.clone(),
                got: step.targets.len(),
                expected: "1".to_owned(),
            });
        };
        self.find_instance(index, name)
    }

    /// Swaps a step's target, attached or carrying the part the step names, for a free instance.
    fn release(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let scene = self.scene.clone();
        let target = self.sole_target(index, step)?;
        let name = &self.instances[target].spec.id;
        let fail = |error| BuildError::Release {
            scene: scene.clone(),
            step: index,
            instance: name.clone(),
            error,
        };
        let text = |key: &'static str| match step.params.get(key) {
            None => Ok(None),
            Some(ParamValue::Text(text)) => Ok(Some(text.as_str())),
            Some(_) => Err(fail(ReleaseError::NotAName(key))),
        };
        if self.mass(target) {
            return Err(self.mechanics_error(target, MechanicsError::MovedGrains));
        }
        match text("part")? {
            Some(part) => {
                let new_id = text("as")?.ok_or_else(|| fail(ReleaseError::NotAName("as")))?;
                self.release_part(index, target, part, new_id, step.start)
            }
            None if self.modelled(target) && self.instances[target].mount.is_none() => {
                self.drop_bodies(target, step.start)
            }
            None if self.instances[target].mount.is_none() => Err(fail(ReleaseError::Free)),
            None => self.release_attached(index, target, step.start),
        }
    }

    /// Swaps attached instance `target` and what it carries for free copies at `time`.
    fn release_attached(
        &mut self,
        step: usize,
        target: usize,
        time: f64,
    ) -> Result<(), BuildError> {
        let subtree = self.subtree(target);
        let mut slots = self.carriers(target);
        slots.extend(self.slots_of(&subtree));
        let id = self.instances[target].spec.id.clone();
        self.check_still(step, &id, &slots, &subtree, time)?;
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let world = self.frame(target, time, &pose);
        let (placement, root_pose) = free_pose(&world, self.instances[target].asset.info());
        let spec = InstanceSpec {
            at: [placement.at.x, placement.at.y].into(),
            scale: placement.scale,
            attach: None,
            inside: None,
            role: self.bound_role(target).map(str::to_owned),
            ..self.instances[target].spec.clone()
        };
        let copy = self.copy(target, spec, placement, None, &root_pose, time);
        self.swap(target, time, false);
        self.swap(copy, time, true);
        self.copy_attachments(target, copy, &|part| Some(part.map(str::to_owned)), time);
        Ok(())
    }

    /// Index of the latest instance with id `name`, named by step `step`.
    fn find_instance(&self, step: usize, name: &str) -> Result<usize, BuildError> {
        self.instances
            .iter()
            .rposition(|placed| placed.spec.id == name)
            .ok_or_else(|| BuildError::UnknownInstance {
                scene: self.scene.clone(),
                step,
                name: name.to_owned(),
            })
    }

    /// Swaps a free item into a container, optionally lifting and dropping it first.
    fn transfer_into(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let scene = self.scene.clone();
        let animation = if step.animation == CONTAIN {
            CONTAIN
        } else {
            PLACE_INTO
        };
        let [item_name, container_name] = step.targets.as_slice() else {
            return Err(BuildError::TargetCount {
                scene,
                animation: animation.to_owned(),
                got: step.targets.len(),
                expected: "2".to_owned(),
            });
        };
        let (item, container) = (
            self.find_instance(index, item_name)?,
            self.find_instance(index, container_name)?,
        );
        let fail = |error| BuildError::PlaceInto {
            animation,
            scene: scene.clone(),
            step: index,
            instance: item_name.clone(),
            error,
        };
        if item == container {
            return Err(BuildError::AttachmentCycle {
                scene,
                instance: item_name.clone(),
            });
        }
        if self.modelled(item) || self.mass(item) {
            return Err(BuildError::Mechanics {
                scene,
                instance: item_name.clone(),
                error: MechanicsError::Transferred,
            });
        }
        if self.instances[item].mount.is_some() {
            return Err(fail(PlaceError::NotFree));
        }
        if self.instances[item].spec.fixed != self.instances[container].spec.fixed {
            return Err(fail(PlaceError::Fixed));
        }
        let depth = |index: usize| self.instances[index].spec.shown_depth();
        if depth(item).total_cmp(&depth(container)).is_ne() {
            return Err(fail(PlaceError::Depth));
        }
        let info = self.instances[container].asset.info();
        let missing = |name: &str| BuildError::MissingPart {
            scene: scene.clone(),
            animation: animation.to_owned(),
            instance: container_name.clone(),
            kind: "anchor",
            name: name.to_owned(),
        };
        let mount = Mount::on(info, container, "inside", true).ok_or_else(|| missing("inside"))?;
        let (start, end) = (step.start, step.end);
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let holder = self.part_frame(container, mount.part.as_deref(), start, &pose);
        let landed = self.frame(item, if animation == CONTAIN { start } else { end }, &pose);
        if landed.opacity > holder.opacity * (1.0 + 1e-9) {
            return Err(fail(PlaceError::TransparentContainer));
        }
        let inverse = holder
            .affine
            .inverse()
            .ok_or_else(|| fail(PlaceError::Flat))?;
        let part = mount.part.clone();
        self.transfers.push(Transfer {
            step: index,
            animation,
            item: item_name.clone(),
            source: item,
            container,
            part,
            holder,
            item_opacity: landed.opacity,
            start,
            end: if animation == CONTAIN { start } else { end },
        });
        if animation == CONTAIN {
            self.contain(item, mount, (inverse, holder.opacity), None, [start; 3]);
            return Ok(());
        }
        self.place_into(index, item, mount, holder, inverse, step)
    }

    /// Lifts, carries and drops an item through the container's mouth.
    fn place_into(
        &mut self,
        index: usize,
        item: usize,
        mount: Mount,
        holder: Frame,
        inverse: Affine,
        step: &StepSpec,
    ) -> Result<(), BuildError> {
        let (clearance, at) =
            place_params(&step.params).map_err(|error| BuildError::PlaceInto {
                animation: PLACE_INTO,
                scene: self.scene.clone(),
                step: index,
                instance: self.instances[item].spec.id.clone(),
                error,
            })?;
        let container = &self.instances[mount.parent];
        let mouth = container
            .asset
            .info()
            .anchors
            .get("mouth")
            .copied()
            .ok_or_else(|| BuildError::MissingPart {
                scene: self.scene.clone(),
                animation: PLACE_INTO.to_owned(),
                instance: container.spec.id.clone(),
                kind: "anchor",
                name: "mouth".to_owned(),
            })?;
        let (start, end) = (step.start, step.end);
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let (lifted, over) = (start + 0.3 * (end - start), start + 0.6 * (end - start));
        let item_info = self.instances[item].asset.info();
        let world = self.frame(item, start, &pose);
        let origin = world.affine.apply(item_info.origin);
        let lowest = world.affine.apply_rect(&item_info.view_box).bottom() - origin.y;
        let mouth = holder.affine.apply(mouth);
        let rest = holder
            .affine
            .apply(Point::new(mount.anchor.x + at.x, mount.anchor.y + at.y));
        let top = mouth.y - clearance - lowest;
        let legs = |prop, values: [f64; 3]| {
            let times = [start, lifted, over, end];
            let values = [0.0, values[0], values[1], values[2]];
            let keys = times.into_iter().zip(values);
            Channel::new(
                prop,
                Basis::Relative,
                keys.map(|(time, value)| Key::new(time, value)).collect(),
            )
        };
        let (across, rise, landing) = (rest.x - origin.x, top - origin.y, rest.y - origin.y);
        self.channels.push((
            Slot::Root(item),
            legs(Prop::TranslateX, [0.0, across, across]),
        ));
        self.channels.push((
            Slot::Root(item),
            legs(Prop::TranslateY, [rise, rise, landing]),
        ));
        let crossing = (clearance / libm::fmaximum_num(rest.y - top, 1e-9)).clamp(0.0, 1.0);
        let swap = over + crossing * (end - over);
        let fallen = inverse.apply(Point::new(rest.x, top));
        let rested = inverse.apply(rest);
        let offset = Point::new(fallen.x - rested.x, fallen.y - rested.y);
        self.contain(
            item,
            mount,
            (inverse, holder.opacity),
            Some(offset),
            [over, swap, end],
        );
        Ok(())
    }

    /// Swaps the item for a contained copy at `times[1]`, optionally falling to its final pose.
    fn contain(
        &mut self,
        item: usize,
        mount: Mount,
        (inverse, holder_opacity): (Affine, f64),
        offset: Option<Point>,
        times: [f64; 3],
    ) {
        let [over, swap, end] = times;
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let landed = self.frame(item, end, &pose);
        let relative = Frame {
            affine: inverse.then(&landed.affine),
            opacity: if holder_opacity == 0.0 {
                0.0
            } else {
                libm::fminimum_num(landed.opacity / holder_opacity, 1.0)
            },
            ..Frame::SCENE
        };
        let (placement, root_pose) = free_pose(&relative, self.instances[item].asset.info());
        let spec = InstanceSpec {
            at: [
                placement.at.x - mount.anchor.x,
                placement.at.y - mount.anchor.y,
            ]
            .into(),
            scale: placement.scale,
            inside: Some(self.instances[mount.parent].spec.id.clone()),
            ..self.instances[item].spec.clone()
        };
        let copy = self.copy(item, spec, placement, Some(mount), &root_pose, swap);
        if let Some(offset) = offset {
            for (prop, offset) in [(Prop::TranslateX, offset.x), (Prop::TranslateY, offset.y)] {
                self.channels.push((
                    Slot::Root(copy),
                    Channel::new(
                        prop,
                        Basis::Relative,
                        vec![Key::new(over, offset), Key::new(end, 0.0)],
                    ),
                ));
            }
        }
        self.swap(item, swap, false);
        self.swap(copy, swap, true);
        self.copy_attachments(item, copy, &|part| Some(part.map(str::to_owned)), swap);
    }

    /// Rejects transfers while their required frames move.
    fn check_transfers(&self) -> Result<(), BuildError> {
        for transfer in &self.transfers {
            let fail = |error| BuildError::PlaceInto {
                animation: transfer.animation,
                scene: self.scene.clone(),
                step: transfer.step,
                instance: transfer.item.clone(),
                error,
            };
            let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
            let holder = self.part_frame(
                transfer.container,
                transfer.part.as_deref(),
                transfer.start,
                &pose,
            );
            if transfer.item_opacity > holder.opacity * (1.0 + 1e-9) {
                return Err(fail(PlaceError::TransparentContainer));
            }
            if holder
                .affine
                .matrix()
                .into_iter()
                .zip(transfer.holder.affine.matrix())
                .any(|(actual, captured)| (actual - captured).abs() > 1e-9)
            {
                return Err(fail(PlaceError::Moving(
                    self.instances[transfer.container].spec.id.clone(),
                )));
            }
            let mut slots = self.carriers(transfer.container);
            slots.push(Slot::Root(transfer.container));
            if let Some(part) = &transfer.part {
                slots.extend(
                    self.part_chain(transfer.container, part)
                        .into_iter()
                        .map(|name| Slot::Part(transfer.container, name)),
                );
            }
            if transfer.animation == CONTAIN {
                slots.extend(self.carriers(transfer.source));
                let instances = self.subtree(transfer.source);
                slots.extend(self.slots_of(&instances));
                if let Some(element) = self.moving_state(&instances, transfer.start) {
                    return Err(fail(PlaceError::Moving(element)));
                }
            }
            let during =
                |(from, to): (f64, f64)| from < transfer.end - 1e-9 && to > transfer.start + 1e-9;
            let moving = self.channels.iter().find(|(slot, channel)| {
                slots.contains(slot) && channel.active_span().is_some_and(during)
            });
            if let Some((slot, _)) = moving {
                return Err(fail(PlaceError::Moving(self.slot_element(slot))));
            }
        }
        Ok(())
    }

    /// Drawing `whole` cut down to its part `part`, at the same size.
    fn part_asset(
        &self,
        whole: &Fitted<'a>,
        part: &str,
    ) -> Result<(Fitted<'a>, &'a dyn Asset), BuildError> {
        let registry = whole.registry;
        let name = registry.part_name(&whole.name, part);
        let cut = registry
            .try_asset(&name)
            .map_err(|error| BuildError::PartCut {
                scene: self.scene.clone(),
                asset: whole.name.clone(),
                part: part.to_owned(),
                error,
            })?;
        match cut {
            Some(cut) => Ok((
                Fitted {
                    name,
                    ..whole.clone()
                },
                cut,
            )),
            None => Err(BuildError::UnknownAsset {
                scene: self.scene.clone(),
                name,
            }),
        }
    }

    /// Hides `part` of instance `target` at `time`, shows its stump, and puts a free instance
    /// `new_id` of the part cut out of the asset in its place, carrying what rides the part.
    fn release_part(
        &mut self,
        step: usize,
        target: usize,
        part: &str,
        new_id: &str,
        time: f64,
    ) -> Result<(), BuildError> {
        let scene = self.scene.clone();
        let (id, info) = (
            self.instances[target].spec.id.clone(),
            self.instances[target].asset.info(),
        );
        if info.part(part).is_none() {
            return Err(BuildError::MissingPart {
                scene,
                animation: RELEASE.to_owned(),
                instance: id,
                kind: "part",
                name: part.to_owned(),
            });
        }
        if !usable_id(new_id) || self.instances.iter().any(|placed| placed.spec.id == new_id) {
            return Err(BuildError::InvalidInstanceId {
                scene,
                id: new_id.to_owned(),
            });
        }
        let (drawing, asset) = self.part_asset(&self.instances[target].drawing, part)?;
        let (carried, riders) = self.carried_with(target, part);
        let mut slots = self.carriers(target);
        slots.push(Slot::Root(target));
        slots.extend(
            self.part_chain(target, part)
                .into_iter()
                .chain(carried.iter().cloned())
                .map(|name| Slot::Part(target, name)),
        );
        slots.extend(self.slots_of(&riders));
        if !self.modelled(target) {
            self.check_still(step, &id, &slots, &riders, time)?;
        }
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        let world = self.part_frame(target, Some(part), time, &pose);
        let (placement, root_pose) = free_pose(&world, asset.info());
        let source = &self.instances[target].spec;
        let spec = InstanceSpec {
            scale: placement.scale,
            slots: source.slots.clone(),
            role: self.part_role(target, part).map(str::to_owned),
            part_roles: source
                .part_roles
                .iter()
                .filter(|(name, _)| *name != part && carried.contains(name))
                .map(|(name, role)| (name.clone(), role.clone()))
                .collect(),
            strokes_follow_size: source.strokes_follow_size,
            fixed: source.fixed,
            depth: source.depth,
            fit: source.fit.clone(),
            state: Some(self.shown_state(target, time))
                .filter(|state| !state.is_empty())
                .map(str::to_owned),
            ..InstanceSpec::drawn(
                new_id,
                source.drawn.piece(part, &drawing.name),
                [placement.at.x, placement.at.y],
            )
        };
        let index = self.instances.len();
        for name in carried.iter().filter(|name| *name != part) {
            self.copy_pose(
                &Slot::Part(target, name.clone()),
                &Slot::Part(index, name.clone()),
                time,
            );
        }
        self.add_pose(&Slot::Root(index), &root_pose);
        self.instances.push(Placed {
            key: new_id.to_owned(),
            spec,
            drawing: drawing.clone(),
            asset,
            placement,
            mount: None,
            from: None,
        });
        self.assets_used.insert(drawing.name);
        if self.modelled(target) {
            self.cut_bodies(target, part, index, time);
        }
        self.channels.push((
            Slot::Part(target, part.to_owned()),
            swap_channel(time, false),
        ));
        self.swap(index, time, true);
        self.released.push((target, part.to_owned(), time));
        let ridden = |ridden: Option<&str>| {
            let ridden = ridden.filter(|ridden| carried.iter().any(|name| name == ridden))?;
            Some((ridden != part).then(|| ridden.to_owned()))
        };
        self.copy_attachments(target, index, &ridden, time);
        Ok(())
    }

    /// Instance `index` and every instance attached to it, directly or not, parents first.
    fn subtree(&self, index: usize) -> Vec<usize> {
        let mut found = vec![index];
        let mut next = 0;
        while let Some(&parent) = found.get(next) {
            found.extend((0..self.instances.len()).filter(|&child| {
                self.instances[child]
                    .mount
                    .as_ref()
                    .is_some_and(|mount| mount.parent == parent)
            }));
            next += 1;
        }
        found
    }

    /// Roots of the instances carrying instance `index`, and the parts its anchors and theirs ride.
    fn carriers(&self, mut index: usize) -> Vec<Slot> {
        let mut slots = Vec::new();
        while let Some(mount) = &self.instances[index].mount {
            if let Some(part) = &mount.part {
                slots.extend(
                    self.part_chain(mount.parent, part)
                        .into_iter()
                        .map(|name| Slot::Part(mount.parent, name)),
                );
            }
            slots.push(Slot::Root(mount.parent));
            index = mount.parent;
        }
        slots
    }

    /// Roots, parts and overlays of each of `instances`.
    fn slots_of(&self, instances: &[usize]) -> Vec<Slot> {
        let mut slots = Vec::new();
        for &index in instances {
            slots.push(Slot::Root(index));
            slots.extend(
                self.instances[index]
                    .asset
                    .info()
                    .parts
                    .iter()
                    .map(|part| Slot::Part(index, part.name.clone())),
            );
        }
        slots.extend(
            self.overlays
                .iter()
                .enumerate()
                .filter(|(_, overlay)| {
                    overlay
                        .parent
                        .is_some_and(|parent| instances.contains(&parent))
                })
                .map(|(index, _)| Slot::Overlay(index)),
        );
        slots
    }

    /// Fails when a channel of `slots`, or a state change of one of `instances`, is under way at
    /// `time`.
    fn check_still(
        &self,
        step: usize,
        instance: &str,
        slots: &[Slot],
        instances: &[usize],
        time: f64,
    ) -> Result<(), BuildError> {
        let under_way = |(from, to): (f64, f64)| from < time - 1e-9 && to > time + 1e-9;
        let moving = self
            .channels
            .iter()
            .find(|(slot, channel)| {
                slots.contains(slot) && channel.active_span().is_some_and(under_way)
            })
            .map(|(slot, _)| self.slot_element(slot))
            .or_else(|| self.moving_state(instances, time));
        match moving {
            Some(element) => Err(BuildError::Release {
                scene: self.scene.clone(),
                step,
                instance: instance.to_owned(),
                error: ReleaseError::Moving(element),
            }),
            None => Ok(()),
        }
    }

    fn moving_state(&self, instances: &[usize], time: f64) -> Option<String> {
        self.states
            .iter()
            .find(|change| {
                instances.contains(&change.target)
                    && change.time < time - 1e-9
                    && change.time + change.fade > time + 1e-9
            })
            .map(|change| state_id(&self.instances[change.target].key, &change.state))
    }

    /// Appends a copy of instance `source` as `spec`, shown from `time`, its root posed at `pose`
    /// and its parts and state as they are at `time`, and gives `source` the ids of a held copy.
    fn copy(
        &mut self,
        source: usize,
        mut spec: InstanceSpec,
        placement: Placement,
        mount: Option<Mount>,
        pose: &PartState,
        time: f64,
    ) -> usize {
        let index = self.instances.len();
        let held = self
            .instances
            .iter()
            .filter(|placed| placed.spec.id == spec.id)
            .count();
        spec.state = self
            .states
            .iter()
            .filter(|change| change.target == source && change.time <= time)
            .max_by(|first, second| first.time.total_cmp(&second.time))
            .map(|change| change.state.clone())
            .or(spec.state);
        spec.released.extend(
            self.released
                .iter()
                .filter(|(owner, _, _)| *owner == source)
                .map(|(_, part, _)| part.clone()),
        );
        let asset = self.instances[source].asset;
        for part in &asset.info().parts {
            self.copy_pose(
                &Slot::Part(source, part.name.clone()),
                &Slot::Part(index, part.name.clone()),
                time,
            );
        }
        self.add_pose(&Slot::Root(index), pose);
        self.instances[source].key = format!("{}--held{held}", spec.id);
        self.instances.push(Placed {
            key: spec.id.clone(),
            spec,
            drawing: self.instances[source].drawing.clone(),
            asset,
            placement,
            mount,
            from: Some((source, time)),
        });
        index
    }

    /// Copies every instance attached to `parent` whose anchor rides where `ridden` maps to a place
    /// on `copy`, with what is attached to it in turn.
    fn copy_attachments(
        &mut self,
        parent: usize,
        copy: usize,
        ridden: &dyn Fn(Option<&str>) -> Option<Option<String>>,
        time: f64,
    ) {
        let children: Vec<(usize, Option<String>, Point, bool)> = (0..self.instances.len())
            .filter_map(|child| {
                if self.instances[child].key != self.instances[child].spec.id {
                    return None;
                }
                let mount = self.instances[child].mount.as_ref()?;
                let part = ridden(mount.part.as_deref()).filter(|_| mount.parent == parent)?;
                Some((child, part, mount.anchor, mount.contained))
            })
            .collect();
        for (child, part, anchor, contained) in children {
            let mut spec = self.instances[child].spec.clone();
            let parent_id = &self.instances[copy].spec.id;
            if let Some(attach) = &mut spec.attach {
                attach.to.clone_from(parent_id);
            }
            if let Some(container) = &mut spec.inside {
                container.clone_from(parent_id);
            }
            let pose = PartState::from(Self::pose(&self.channels, &Slot::Root(child), time));
            let mount = Mount {
                parent: copy,
                part,
                anchor,
                contained,
            };
            let placement = self.instances[child].placement;
            let twin = self.copy(child, spec, placement, Some(mount), &pose, time);
            self.copy_attachments(child, twin, &|part| Some(part.map(str::to_owned)), time);
        }
    }

    /// Holds the pose `from` has at `time` on `to` for all time.
    fn copy_pose(&mut self, from: &Slot, to: &Slot, time: f64) {
        let pose = PartState::from(Self::pose(&self.channels, from, time));
        self.add_pose(to, &pose);
    }

    /// Holds `pose` on `slot` for all time.
    fn add_pose(&mut self, slot: &Slot, pose: &PartState) {
        let channels: Vec<Channel> = pose.channels().collect();
        self.channels
            .extend(channels.into_iter().map(|channel| (slot.clone(), channel)));
    }

    /// Scene frame of instance `index`'s asset units.
    fn frame(&self, index: usize, time: f64, pose: &dyn Fn(&Slot, f64) -> Pose) -> Frame {
        let placed = &self.instances[index];
        self.parent_frame(index, time, pose).within(
            &pose(&Slot::Root(index), time),
            placed.placement.to_scene(placed.asset.info().pivot),
            0.0,
            Some(&placed.placement),
        )
    }

    /// Inside of the container instance `index` draws and its `liquid` part, when that part sits
    /// in a clip that keeps it inside.
    fn vessel(&self, index: usize) -> Option<(Vessel, &'a Part)> {
        let asset = self.instances[index].asset;
        Some((vessel_of(asset)?, asset.info().part(LIQUID_PART)?))
    }

    /// Inside, mouth and `liquid` part of instance `index` when that part sits in a clip, with
    /// the closures over its mouth and where it draws liquid up and lets it out.
    fn container(&self, index: usize) -> Option<Container<'a>> {
        let info = self.instances[index].asset.info();
        let (vessel, part) = self.vessel(index)?;
        let opening = info
            .anchors
            .get(MOUTH)
            .and_then(|&mouth| Opening::new(&vessel, mouth));
        let tool = info.anchors.get(TIP).map(|&tip| Tool {
            tip,
            intake: info.anchors.get(INTAKE).copied().unwrap_or(tip),
        });
        Some(Container {
            index,
            vessel,
            opening,
            part,
            closures: self.closures(index),
            tool,
        })
    }

    /// Whether the liquid of container `index` carries a solid or moves at the start, the model
    /// of bodies moved it, what holds its `liquid` part is turned at the start, moves at one of
    /// `samples` or whirls, or it copies a container whose liquid sloshes, poses read through
    /// `pose`.
    fn sloshes(&self, index: usize, pose: &dyn Fn(&Slot, f64) -> Pose, samples: &[f64]) -> bool {
        let placed = &self.instances[index];
        let first = self.holder_frame(index, 0.0, pose);
        let [_, sideways, _, down, ..] = first.matrix();
        placed.spec.swing.is_some()
            || placed.spec.liquid.as_ref().is_some_and(|liquid| {
                !liquid.carries.is_empty()
                    || !liquid.extracts.is_empty()
                    || !liquid.mixed.is_empty()
            })
            || sideways.abs() > 1e-9
            || down <= 0.0
            || self.model.liquids.get(&index).is_some_and(|moved| {
                moved.held
                    && moved
                        .sloshing
                        .surfaces
                        .windows(2)
                        .any(|pair| pair[0] != pair[1])
            })
            || samples
                .iter()
                .any(|&time| self.holder_frame(index, time, pose) != first)
            || self
                .whirls
                .iter()
                .any(|(slot, _)| self.carries(slot, index))
            || placed.from.is_some_and(|(source, _)| {
                self.vessel(source).is_some() && self.sloshes(source, pose, samples)
            })
    }

    /// Containers among the drawn instances whose liquid the liquids moved at once take in, each
    /// with whether its liquid sloshes as [`Self::sloshes`] tells. Those are the containers that
    /// slosh, flow or stand beside a tool, and those `kept` keeps.
    fn moving_containers(
        &self,
        pose: &dyn Fn(&Slot, f64) -> Pose,
        kept: &dyn Fn(usize) -> bool,
    ) -> Vec<(Container<'a>, bool)> {
        let samples = self.sample_times(20.0);
        let containers: Vec<(Container<'a>, bool)> = (0..self.instances.len())
            .filter(|&index| !self.undrawn(index))
            .filter_map(|index| self.container(index))
            .map(|container| {
                let sloshes = self.sloshes(container.index, pose, &samples);
                (container, sloshes)
            })
            .collect();
        let tools = containers
            .iter()
            .any(|(container, _)| container.tool.is_some());
        containers
            .into_iter()
            .filter(|(container, sloshes)| {
                tools || *sloshes || container.opening.is_some() || kept(container.index)
            })
            .collect()
    }

    /// What moves the liquid of each of `containers`, poses read through `pose`.
    fn vessels<'s>(
        &'s self,
        containers: &'s [Container<'a>],
        pose: &'s dyn Fn(&Slot, f64) -> Pose,
    ) -> Vessels<'s> {
        let started = containers
            .iter()
            .map(|container| {
                let (start, copied) = self.liquid_copied(container.index);
                let placed = &self.instances[container.index];
                let liquid = copied
                    .or_else(|| placed.spec.liquid.clone())
                    .unwrap_or_default();
                (start, liquid)
            })
            .collect();
        let paints = containers
            .iter()
            .map(|container| self.liquid_paints(container.index))
            .collect();
        Vessels {
            frames: containers
                .iter()
                .map(|container| {
                    let index = container.index;
                    Box::new(move |time: f64| self.holder_frame(index, time, pose))
                        as Box<dyn Fn(f64) -> Affine + 's>
                })
                .collect(),
            amounts: containers
                .iter()
                .map(|container| {
                    let slot = Slot::Part(container.index, LIQUID_PART.to_owned());
                    let (part, vessel, tool) =
                        (container.part, &container.vessel, container.tool.is_some());
                    Box::new(move |time: f64| {
                        let pose = pose(&slot, time);
                        if tool {
                            asked(vessel, part, &pose)
                        } else {
                            covered(vessel, part, &pose)
                        }
                    }) as Box<dyn Fn(f64) -> f64 + 's>
                })
                .collect(),
            whirled: containers
                .iter()
                .map(|container| {
                    let index = container.index;
                    let pivot = self.instances[index].asset.info().pivot;
                    Box::new(move |time: f64| {
                        let at = self.holder_frame(index, time, pose).apply(pivot);
                        self.whirled(index, time, at, pose)
                    }) as Box<dyn Fn(f64) -> Point + 's>
                })
                .collect(),
            closed: containers
                .iter()
                .map(|container| {
                    Box::new(seated(&container.closures, pose)) as Box<dyn Fn(f64) -> bool + 's>
                })
                .collect(),
            started,
            paints,
        }
    }

    /// Paint and opacity the liquid of instance `index` starts in, with their changes in order.
    /// Each is of the fill of the first shape its `liquid` part draws in the state shown, with a slot it names
    /// turned into the role bound to that slot. A state that draws none there changes no paint.
    fn liquid_paints(&self, index: usize) -> ((String, f64), Vec<Repaint>) {
        let placed = &self.instances[index];
        let mut drawing = placed.asset.render();
        rebind(
            &mut drawing,
            self.bound_role(index),
            &placed.spec.part_roles,
            &Default::default(),
        );
        let part = drawing.find(&format!("part-{LIQUID_PART}"));
        let drawn = |hidden: &[String]| part.map_or_else(Vec::new, |part| shape_path(part, hidden));
        let fill = |shapes: &[&Element]| {
            let fill = shapes
                .iter()
                .rev()
                .find_map(|element| declared(element, "fill"));
            let paint = slotted(fill.unwrap_or("black"), &placed.spec.slots);
            let [opacity, _] = part.map_or([1.0; 2], |part| see_through(part, shapes));
            (paint, opacity)
        };
        let shown_in = |shown: &str| {
            let hidden: Vec<String> = placed
                .asset
                .info()
                .states
                .iter()
                .filter(|state| *state != shown)
                .map(|state| format!("state-{state}"))
                .collect();
            let shapes = drawn(&hidden);
            (!shapes.is_empty()).then(|| fill(&shapes))
        };
        let (initial, changes) = self.shown_states(index);
        let first = shown_in(initial).unwrap_or_else(|| fill(&drawn(&[])));
        let repaints = changes
            .into_iter()
            .filter_map(|change| {
                let (paint, opacity) = shown_in(&change.state)?;
                Some(Repaint {
                    time: change.time,
                    fade: change.fade,
                    paint,
                    opacity,
                })
            })
            .collect();
        (first, repaints)
    }

    /// The liquid of each of `containers` as `vessels` moves it.
    fn sloshed<'v>(
        &'v self,
        containers: &'v [Container<'a>],
        vessels: &'v Vessels<'_>,
    ) -> Vec<Sloshed<'v>> {
        containers
            .iter()
            .enumerate()
            .map(|(position, container)| {
                let placed = &self.instances[container.index];
                let (start, liquid) = &vessels.started[position];
                Sloshed {
                    liquid,
                    vessel: &container.vessel,
                    frame: &vessels.frames[position],
                    amount: &vessels.amounts[position],
                    whirled: &vessels.whirled[position],
                    full: container
                        .vessel
                        .area_within(&container.part.bounds.corners()),
                    pivot: placed.asset.info().pivot,
                    start: start.swing.as_ref(),
                    sediment: start.sediment.as_ref(),
                    opening: container.opening.as_ref(),
                    closed: &vessels.closed[position],
                    tool: container.tool.as_ref(),
                    present: self.present(container.index),
                    succeeds: placed.from.and_then(|(source, _)| {
                        containers.iter().position(|other| other.index == source)
                    }),
                    paint: &vessels.paints[position].0.0,
                    opacity: vessels.paints[position].0.1,
                    repaints: &vessels.paints[position].1,
                }
            })
            .collect()
    }

    /// Whether what `slot` names carries instance `index`, being it or what it rides.
    fn carries(&self, slot: &Slot, index: usize) -> bool {
        let mut current = index;
        loop {
            if *slot == Slot::Root(current) {
                return true;
            }
            let Some(mount) = &self.instances[current].mount else {
                return false;
            };
            if let (Slot::Part(owner, name), Some(part)) = (slot, &mount.part)
                && *owner == mount.parent
                && self.part_chain(mount.parent, part).contains(name)
            {
                return true;
            }
            current = mount.parent;
        }
    }

    /// Pull in the scene that the turning about their upright axes of what carries instance
    /// `index` adds at `time` to a liquid at `at`.
    fn whirled(
        &self,
        index: usize,
        time: f64,
        at: Point,
        pose: &dyn Fn(&Slot, f64) -> Pose,
    ) -> Point {
        const SPAN: f64 = 1.0 / 1200.0;
        let mut pull = Point::default();
        for (slot, channel) in &self.whirls {
            let (frame, pivot) = match slot {
                Slot::Root(owner) if self.carries(slot, index) => (
                    self.frame(*owner, time, pose).affine,
                    self.instances[*owner].asset.info().pivot,
                ),
                Slot::Part(owner, name) if self.carries(slot, index) => (
                    self.part_frame(*owner, Some(name), time, pose).affine,
                    self.instances[*owner]
                        .asset
                        .info()
                        .part(name)
                        .map_or_else(Point::default, |part| part.pivot),
                ),
                _ => continue,
            };
            let rate = (channel.value_at(time + SPAN) - channel.value_at(time - SPAN)).to_radians()
                / (2.0 * SPAN);
            let [_, _, c, d, ..] = frame.matrix();
            let length = libm::hypot(c, d);
            if length <= 1e-9 {
                continue;
            }
            let (upright, axis) = (Point::new(c / length, d / length), frame.apply(pivot));
            let away = Point::new(at.x - axis.x, at.y - axis.y);
            let along = away.x * upright.x + away.y * upright.y;
            pull.x += rate * rate * (away.x - along * upright.x);
            pull.y += rate * rate * (away.y - along * upright.y);
        }
        pull
    }

    /// Drawn instances of a closure asset attached over the mouth of instance `index`.
    fn closures(&self, index: usize) -> Vec<Closing> {
        let mouth = self.instances[index]
            .asset
            .info()
            .anchors
            .get(MOUTH)
            .copied();
        self.instances
            .iter()
            .enumerate()
            .filter(|&(closure, placed)| {
                !self.undrawn(closure)
                    && placed.mount.as_ref().is_some_and(|mount| {
                        mount.parent == index && !mount.contained && Some(mount.anchor) == mouth
                    })
            })
            .filter_map(|(attached, placed)| {
                let closure = placed.asset.info().closure.as_ref()?;
                let shut = self
                    .states_through(attached)
                    .rev()
                    .map(|(from, state)| (from, closure.shuts_in(state)))
                    .collect();
                Some(Closing {
                    index: attached,
                    shut,
                })
            })
            .collect()
    }

    /// A track for each slot some channel drives, holding its channels.
    fn slot_tracks(&self) -> BTreeMap<Slot, Track> {
        let mut tracks: BTreeMap<Slot, Track> = BTreeMap::new();
        for (slot, channel) in &self.channels {
            tracks
                .entry(slot.clone())
                .or_default()
                .channels
                .push(channel.clone());
        }
        tracks
    }

    /// Pose of `slot` at `time` among `tracks`, the drawn pose when none drives it.
    fn slot_pose(tracks: &BTreeMap<Slot, Track>, slot: &Slot, time: f64) -> Pose {
        tracks.get(slot).map_or_else(
            || Track::default().pose_at(time),
            |track| track.pose_at(time),
        )
    }

    /// Scene frame of the asset units the `liquid` part of instance `index` is posed in, its own
    /// pose left out.
    fn holder_frame(&self, index: usize, time: f64, pose: &dyn Fn(&Slot, f64) -> Pose) -> Affine {
        let part = self.instances[index]
            .asset
            .info()
            .part(LIQUID_PART)
            .and_then(|part| part.within.as_deref());
        self.part_frame(index, part, time, pose).affine
    }

    /// Area the liquid the instance `indices[target]` holds and the bodies lying in it take at a
    /// time in the units of its inside, as the steps applied so far leave them once liquid has
    /// flowed and the bodies have moved, absent when it draws no liquid inside a clip. The
    /// liquids and bodies are moved once for each time asked in a row.
    fn liquid_reader<'s>(
        &'s self,
        indices: &'s [usize],
    ) -> impl Fn(usize, f64) -> Option<f64> + 's {
        let simulated: RefCell<Option<(f64, BTreeMap<usize, f64>)>> = RefCell::new(None);
        move |target: usize, time: f64| {
            let index = *indices.get(target)?;
            let (vessel, part) = self.vessel(index)?;
            let mut simulated = simulated.borrow_mut();
            if simulated
                .as_ref()
                .is_none_or(|(at, _)| at.to_bits() != time.to_bits())
            {
                *simulated = Some((time, self.occupied_at(time)));
            }
            let keyed = || {
                let slot = Slot::Part(index, LIQUID_PART.to_owned());
                covered(&vessel, part, &Self::pose(&self.channels, &slot, time))
            };
            Some(
                simulated
                    .as_ref()
                    .and_then(|(_, amounts)| amounts.get(&index).copied())
                    .unwrap_or_else(keyed),
            )
        }
    }

    /// What the liquid of instance `index` starts as, with the liquid of a copy holding what the
    /// liquid of its source holds at the instant the copy is shown, absent for an instance that
    /// is no copy.
    fn liquid_copied(&self, index: usize) -> (Moment, Option<Liquid>) {
        let start = self.liquid_start(index);
        let placed = &self.instances[index];
        let copied = placed.from.map(|_| Liquid {
            carries: start.carries.clone(),
            extracts: start.extracts.clone(),
            ..placed.spec.liquid.clone().unwrap_or_default()
        });
        (start, copied)
    }

    /// How the liquid of instance `index` moves and what it holds when it starts, a copy of an
    /// instance whose liquid the model of bodies moves taking that liquid's state at the instant
    /// the copy is shown.
    fn liquid_start(&self, index: usize) -> Moment {
        let placed = &self.instances[index];
        placed
            .from
            .and_then(|(source, at)| {
                let modelled = self.model.liquids.get(&source)?;
                let key = modelled
                    .times
                    .iter()
                    .rposition(|&time| time <= at + 1e-9)
                    .unwrap_or(0);
                Some(modelled.states[key].clone())
            })
            .unwrap_or_else(|| {
                let liquid = placed.spec.liquid.as_ref();
                Moment {
                    swing: placed.spec.swing.clone(),
                    sediment: placed.spec.sediment.clone(),
                    carries: liquid.map_or_else(Vec::new, |liquid| liquid.carries.clone()),
                    extracts: liquid.map_or_else(Vec::new, |liquid| liquid.extracts.clone()),
                }
            })
    }

    /// Outlines of the liquid of every container that sloshes or has a mouth, of every container
    /// once any instance is a tool, and of each stream, as the liquids were moved through the scene
    /// at once. Warns when a liquid still moves at the end, when what its container draws over a
    /// moving liquid hides most of its surface throughout, when liquid poured out falls out of view
    /// and when it still falls at the end.
    fn flow(&mut self) -> BTreeMap<usize, Flowed> {
        let tracks = self.slot_tracks();
        let pose = |slot: &Slot, time: f64| Self::slot_pose(&tracks, slot, time);
        let containers: Vec<_> = self
            .moving_containers(&pose, &|_| false)
            .into_iter()
            .map(|(container, sloshes)| {
                let start = self.liquid_start(container.index);
                (container, sloshes, start)
            })
            .collect();
        let mut flowed = BTreeMap::new();
        for (container, sloshes, start) in containers {
            let index = container.index;
            let moved = self
                .model
                .liquids
                .remove(&index)
                .expect("the model of bodies moves the liquid of every moving container");
            let poured = self.poured(container, sloshes, (moved.sloshing, start), &moved.times);
            flowed.insert(index, poured);
        }
        flowed
    }

    /// Whether what container `index` draws over its liquid hides most of `surfaces`, one at each
    /// of `times`, throughout.
    fn hides_surface(&self, index: usize, times: &[f64], surfaces: &[Surface]) -> bool {
        const SHOWN: f64 = 0.5;
        let asset = self.instances[index].asset;
        let covering = covering_outlines(&asset.render(), LIQUID_PART, asset.info().view_box);
        let covers: Vec<(f64, Vec<&[Point]>)> = self
            .states_through(index)
            .map(|(from, shown)| {
                let covers = covering
                    .iter()
                    .filter(|(state, _)| state.as_deref().is_none_or(|state| state == shown))
                    .map(|(_, outline)| outline.as_slice())
                    .collect();
                (from, covers)
            })
            .collect();
        times.iter().zip(surfaces).all(|(&time, surface)| {
            let covers = covers
                .iter()
                .rfind(|(from, _)| *from <= time + 1e-9)
                .map_or(&[][..], |(_, covers)| covers.as_slice());
            surface.shown(covers) < SHOWN
        })
    }

    /// Outlines of the liquid of `container`, of the solid it carries and of its stream at each of
    /// `times` as `sloshing` gives them, the surface drawn when it `sloshes` or flows, keeping its
    /// amounts, swing and sediment for the exit state and reporting what it does.
    fn poured(
        &mut self,
        container: Container<'a>,
        sloshes: bool,
        (mut sloshing, start): (Sloshing, Moment),
        times: &[f64],
    ) -> Flowed {
        let index = container.index;
        let id = self.instances[index].spec.id.clone();
        let surface = if sloshes || sloshing.flowed {
            let outlines = thinned(
                times
                    .iter()
                    .zip(&sloshing.surfaces)
                    .map(|(&time, surface)| Outline {
                        time,
                        corners: surface.outline(&container.vessel),
                    }),
                LIQUID_TOLERANCE,
            );
            if sloshing.end.is_some() {
                let location = self.location(Some(&id), Some((self.duration, self.duration)));
                self.diagnose(
                    DiagnosticCode::Sloshing,
                    Severity::Warning,
                    "its liquid still moves when the scene ends".to_owned(),
                    location,
                );
            }
            let moves = outlines
                .windows(2)
                .any(|pair| pair[0].corners != pair[1].corners);
            if moves && self.hides_surface(index, times, &sloshing.surfaces) {
                let location = self.location(Some(&id), Some((0.0, self.duration)));
                self.diagnose(
                    DiagnosticCode::HiddenSurface,
                    Severity::Warning,
                    "what its container draws over its liquid hides most of the surface throughout"
                        .to_owned(),
                    location,
                );
            }
            let start = self.instances[index].spec.swing.clone();
            self.liquids
                .swings
                .insert(index, (start, sloshing.end.clone()));
            let settled = sloshing
                .carried
                .iter()
                .enumerate()
                .map(|carried| settled(carried, &container.vessel, times, &sloshing))
                .collect();
            let (under, mixed) = mixed_layers(times, &sloshing);
            Some(Poured {
                surface: outlines,
                under,
                mixed,
                settled,
                tints: tint_layers(times, &sloshing),
            })
        } else {
            None
        };
        self.report_pouring(&id, &sloshing);
        self.keep_carried(index, start, &mut sloshing);
        if sloshing.flowed {
            self.liquids.levels.insert(
                index,
                Level {
                    vessel: container.vessel,
                    amounts: times.iter().copied().zip(sloshing.amounts).collect(),
                },
            );
        }
        let shows = times
            .iter()
            .zip(&sloshing.stream)
            .find(|(_, corners)| area(corners) > 1e-9)
            .map(|(&time, _)| time);
        let stream = (!sloshing.stream.is_empty()).then(|| Flowing {
            outlines: thinned(
                times
                    .iter()
                    .zip(sloshing.stream)
                    .map(|(&time, corners)| Outline { time, corners }),
                LIQUID_TOLERANCE,
            ),
            start: shows.unwrap_or_default(),
        });
        Flowed {
            liquid: surface,
            stream,
        }
    }

    /// Keeps for the exit state where the solids the liquid of instance `index` carries lie,
    /// what it carries, its extracts and the liquids of other paints it holds, as `sloshing`
    /// ends them, leaving out each solid it ends with none of, packed or afloat.
    fn keep_carried(&mut self, index: usize, start: Moment, sloshing: &mut Sloshing) {
        self.liquids
            .mixes
            .insert(index, std::mem::take(&mut sloshing.mixed));
        if let Some(mut end) = sloshing.sediment.take() {
            let held = |layer: &Deposit| layer.pellet > 0.0 || layer.afloat > 0.0;
            let mut layers = end.layers.iter();
            sloshing.carried.retain(|_| layers.next().is_some_and(held));
            end.layers.retain(held);
            self.liquids.sediments.insert(
                index,
                (
                    sloshing.initial.take(),
                    (!end.layers.is_empty()).then_some(end),
                ),
            );
        }
        if !start.carries.is_empty() || !sloshing.carried.is_empty() {
            self.liquids.solids.insert(
                index,
                (start.carries, std::mem::take(&mut sloshing.carried)),
            );
        }
        let extracts = sloshing.extracts(sloshing.amounts.len().saturating_sub(1));
        if !start.extracts.is_empty() || !extracts.is_empty() {
            self.liquids
                .extracts
                .insert(index, (start.extracts, extracts));
        }
    }

    /// Warns when liquid poured out of instance `id` falls out of view, when it draws up or lets
    /// out less than its steps state and when liquid it poured out still falls at the end, as
    /// `sloshing` tells.
    fn report_pouring(&mut self, id: &str, sloshing: &Sloshing) {
        if let Some(span) = sloshing.spilled {
            let location = self.location(Some(id), Some(span));
            self.diagnose(
                DiagnosticCode::Spilled,
                Severity::Warning,
                "liquid poured out of it falls out of view".to_owned(),
                location,
            );
        }
        if let Some(span) = sloshing.short {
            let location = self.location(Some(id), Some(span));
            self.diagnose(
                DiagnosticCode::ShortTransfer,
                Severity::Warning,
                "it draws up or lets out less liquid than its steps state".to_owned(),
                location,
            );
        }
        if sloshing.falling {
            let location = self.location(Some(id), Some((self.duration, self.duration)));
            self.diagnose(
                DiagnosticCode::Pouring,
                Severity::Warning,
                "liquid poured out of it still falls when the scene ends".to_owned(),
                location,
            );
        }
    }

    /// Product of the placement scales of instance `index` and of what carries it.
    fn total_scale(&self, index: usize) -> f64 {
        let mut scale = 1.0;
        let mut current = Some(index);
        while let Some(at) = current {
            let placed = &self.instances[at];
            scale *= placed.placement.scale.abs();
            current = placed.mount.as_ref().map(|mount| mount.parent);
        }
        scale
    }

    /// Factor the stroke widths of instance `index`'s drawing are divided by, 1 when they follow
    /// its size.
    fn stroke_scale(&self, index: usize) -> f64 {
        if self.instances[index].spec.strokes_follow_size {
            1.0
        } else {
            self.total_scale(index)
        }
    }

    /// Scene point of instance `index`'s `anchor-focus`, or else its box centre, at `time`.
    fn focus(&self, index: usize, time: f64) -> Point {
        let info = self.instances[index].asset.info();
        let point = info
            .anchors
            .get("focus")
            .copied()
            .unwrap_or_else(|| info.view_box.center());
        let pose = |slot: &Slot, time: f64| Self::pose(&self.channels, slot, time);
        self.frame(index, time, &pose).affine.apply(point)
    }

    /// Centre of the framing that shows the [`Self::focus`] of instance `index` at `time` in the
    /// middle of the frame, whatever its depth.
    fn aim(&self, index: usize, time: f64) -> Point {
        self.centred(self.focus(index, time), index)
    }

    /// Centre of the framing that shows `focus`, a scene point of instance `index`, in the middle
    /// of the frame, whatever its depth.
    fn centred(&self, focus: Point, index: usize) -> Point {
        let centre = self.view_box.center();
        let depth = self.instances[index].spec.shown_depth();
        if depth.total_cmp(&1.0).is_eq() {
            return focus;
        }
        Point::new(
            centre.x + (focus.x - centre.x) * depth,
            centre.y + (focus.y - centre.y) * depth,
        )
    }

    /// Starts the camera on the framing `spec` names, else on `inherited`, else on the whole view.
    fn frame_entry(
        &mut self,
        spec: Option<&CameraSpec>,
        inherited: Option<CameraState>,
        entry_instances: usize,
    ) -> Result<(), BuildError> {
        let fail = |error| BuildError::Camera {
            scene: self.scene.clone(),
            step: None,
            error,
        };
        let start = match spec {
            Some(spec) => {
                let target = self.instances[..entry_instances]
                    .iter()
                    .rposition(|placed| placed.spec.id == spec.target)
                    .ok_or_else(|| fail(CameraError::UnknownTarget(spec.target.clone())))?;
                if self.instances[target].spec.fixed {
                    return Err(fail(CameraError::FixedTarget(spec.target.clone())));
                }
                if !(spec.zoom.is_finite() && spec.zoom > 0.0) {
                    return Err(fail(CameraError::Zoom(spec.zoom)));
                }
                let focus = self.aim(target, 0.0);
                CameraState {
                    x: focus.x,
                    y: focus.y,
                    zoom: spec.zoom,
                }
            }
            None => inherited.unwrap_or_else(|| camera::whole(self.view_box)),
        };
        self.shots = Shots::new(start);
        Ok(())
    }

    /// Moves the camera to frame the step's target at `zoom` along the `via` points, or keeps it
    /// on the target with the offset it starts with when `follow`.
    fn camera_step(
        &mut self,
        index: usize,
        target: usize,
        step: &StepSpec,
    ) -> Result<(), BuildError> {
        let scene = self.scene.clone();
        let fail = |error| BuildError::Camera {
            scene: scene.clone(),
            step: Some(index),
            error,
        };
        let param = |name: &str| fail(CameraError::Param(name.to_owned()));
        if step.start < self.camera_end - 1e-9 {
            return Err(fail(CameraError::Overlap));
        }
        if self.instances[target].spec.fixed {
            return Err(fail(CameraError::FixedTarget(
                self.instances[target].spec.id.clone(),
            )));
        }
        let from = self.shots.closing();
        let zoom = match step.params.get("zoom") {
            None => from.zoom,
            Some(ParamValue::Number(zoom)) if zoom.is_finite() && *zoom > 0.0 => *zoom,
            Some(ParamValue::Number(zoom)) => return Err(fail(CameraError::Zoom(*zoom))),
            Some(_) => return Err(param("zoom")),
        };
        let follow = match step.params.get("follow") {
            None => false,
            Some(ParamValue::Bool(follow)) => *follow,
            Some(_) => return Err(param("follow")),
        };
        let via = match step.params.get("via") {
            None => Vec::new(),
            Some(ParamValue::List(points)) => points
                .iter()
                .map(|point| match point {
                    ParamValue::Pair([x, y]) => Ok(Point::new(*x, *y)),
                    ParamValue::Anchor(point) => self.via_anchor(index, step, point),
                    _ => Err(param("via")),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(param("via")),
        };
        if follow && !via.is_empty() {
            return Err(fail(CameraError::FollowVia));
        }
        let easing = match step.params.get("easing") {
            None => Easing::SMOOTH,
            Some(ParamValue::Text(text)) => parse_easing(text).ok_or_else(|| param("easing"))?,
            Some(_) => return Err(param("easing")),
        };
        let zoomed = |progress: f64| from.zoom + (zoom - from.zoom) * progress;
        let mut shots = std::mem::replace(&mut self.shots, Shots::new(from));
        if follow {
            let start = self.aim(target, step.start);
            let offset = (from.x - start.x, from.y - start.y);
            shots.record(step.start, step.end, &easing, &mut |time, progress| {
                let focus = self.aim(target, time);
                CameraState {
                    x: focus.x + offset.0,
                    y: focus.y + offset.1,
                    zoom: zoomed(progress),
                }
            });
        } else {
            let mut points = vec![Point::new(from.x, from.y)];
            points.extend(via);
            points.push(self.aim(target, step.end));
            let along = camera::along(&points);
            shots.record(step.start, step.end, &easing, &mut |_, progress| {
                let centre = along(progress);
                CameraState {
                    x: centre.x,
                    y: centre.y,
                    zoom: zoomed(progress),
                }
            });
        }
        self.shots = shots;
        self.camera_end = step.end;
        Ok(())
    }

    /// The `inside` shape of every container instance `index`, or what carries it, is drawn in,
    /// with the region past its mouth when it has one, each in its container's asset units and
    /// paired with the instance whose parent frame places it. What shows of instance `index` lies
    /// in one of the shapes of every container.
    fn windows(&self, mut index: usize) -> Vec<(usize, Vec<Vec<Point>>)> {
        let mut windows = Vec::new();
        while let Some(mount) = &self.instances[index].mount {
            let info = self.instances[mount.parent].asset.info();
            if mount.contained
                && let Some(shape) = &info.inside
            {
                let mut shapes = vec![shape_hull(shape, info.view_box)];
                shapes.extend(past_mouth(info).map(Vec::from));
                windows.push((index, shapes));
            }
            index = mount.parent;
        }
        windows
    }

    /// Scene points of `hull` of instance `index` at `time`, in `frame` unless a part carries it,
    /// with the scene ellipse its stroke paints about each.
    fn hull_points<'h>(
        &self,
        index: usize,
        hull: &'h PaintedHull,
        frame: Frame,
        time: f64,
        pose: &dyn Fn(&Slot, f64) -> Pose,
        static_scale: f64,
    ) -> (impl Iterator<Item = Point> + Clone + 'h, Ellipse) {
        let frame = hull
            .part
            .as_deref()
            .map_or(frame, |part| self.part_frame(index, Some(part), time, pose));
        let unscaled = static_scale.recip();
        let stroke = hull
            .stroke
            .mapped(frame.affine.then(&Affine::scale(unscaled, unscaled)));
        let points = hull.points.iter().map(move |&point| {
            let point = hull.stroke_origin.map_or(point, |origin| {
                Point::new(
                    origin.x + (point.x - origin.x) / static_scale,
                    origin.y + (point.y - origin.y) / static_scale,
                )
            });
            frame.affine.apply(point)
        });
        (points, stroke)
    }

    /// Convex scene region `hull` of instance `index` paints at `time`, cut by its clips and masks.
    fn painted_region(
        &self,
        index: usize,
        hull: &PaintedHull,
        frame: Frame,
        time: f64,
        pose: &dyn Fn(&Slot, f64) -> Pose,
        static_scale: f64,
    ) -> Vec<Point> {
        let (points, stroke) = self.hull_points(index, hull, frame, time, pose, static_scale);
        let mut region: Vec<Point> = if hull.stroke == Ellipse::POINT {
            points.collect()
        } else {
            let corners = octagon(stroke);
            let mut widened: Vec<Point> = points
                .flat_map(|point| {
                    corners
                        .iter()
                        .map(move |corner| Point::new(point.x + corner.x, point.y + corner.y))
                })
                .collect();
            convex_hull(&mut widened);
            widened
        };
        for clip in &hull.clips {
            let mut window: Vec<Point> = clip
                .iter()
                .flat_map(|inner| {
                    self.painted_region(index, inner, frame, time, pose, static_scale)
                })
                .collect();
            convex_hull(&mut window);
            region = clip_convex(&region, &window);
        }
        region
    }

    /// Instance `index` painting `hulls` at `time` against `view`, `windows` its containers'
    /// openings in their own units.
    fn bounds_sample<'h>(
        &self,
        index: usize,
        (hulls, windows): (impl Iterator<Item = &'h PaintedHull>, &[Window]),
        time: f64,
        static_scale: f64,
        pose: &dyn Fn(&Slot, f64) -> Pose,
        view: &Rect,
    ) -> BoundsSample {
        let overhang = |point: Point, (half_width, half_height): (f64, f64)| {
            view.overhang(&Rect::new(
                point.x - half_width,
                point.y - half_height,
                2.0 * half_width,
                2.0 * half_height,
            ))
        };
        let frame = self.frame(index, time, pose);
        let windows: Vec<Vec<Vec<Point>>> = windows
            .iter()
            .map(|(child, shapes)| {
                let affine = self.parent_frame(*child, time, pose).affine;
                shapes
                    .iter()
                    .map(|shape| shape.iter().map(|&point| affine.apply(point)).collect())
                    .collect()
            })
            .collect();
        let mut outside = true;
        let overhang = hulls
            .map(|hull| {
                if hull.clips.is_empty() && windows.is_empty() {
                    let (points, stroke) =
                        self.hull_points(index, hull, frame, time, pose, static_scale);
                    let reach = stroke.half_extents();
                    let overhang = points
                        .clone()
                        .map(|point| overhang(point, reach))
                        .fold(0.0, libm::fmaximum_num);
                    outside = outside && overhang > 0.0 && misses(&points, &widened(view, stroke));
                    return overhang;
                }
                let regions = windows.iter().fold(
                    vec![self.painted_region(index, hull, frame, time, pose, static_scale)],
                    |regions, shapes| {
                        regions
                            .iter()
                            .flat_map(|region| {
                                shapes.iter().map(move |shape| clip_convex(region, shape))
                            })
                            .filter(|region| !region.is_empty())
                            .collect()
                    },
                );
                let reach = |region: &[Point]| {
                    region
                        .iter()
                        .map(|&point| overhang(point, (0.0, 0.0)))
                        .fold(0.0, libm::fmaximum_num)
                };
                outside = outside
                    && regions.iter().all(|region| {
                        reach(region) > 0.0 && misses(&region.iter().copied(), &view.corners())
                    });
                regions
                    .iter()
                    .map(|region| reach(region))
                    .fold(0.0, libm::fmaximum_num)
            })
            .fold(0.0, libm::fmaximum_num);
        BoundsSample {
            overhang,
            shown: frame.opacity > 0.01,
            outside,
        }
    }

    fn check_bounds(&mut self) {
        let times = self.sample_times(20.0);
        let mut found = Vec::new();
        let tracks = self.slot_tracks();
        let pose = |slot: &Slot, time: f64| Self::slot_pose(&tracks, slot, time);
        for (index, placed) in self.instances.iter().enumerate() {
            if self.undrawn(index) || placed.asset.info().painted_hulls.is_empty() {
                continue;
            }
            let static_scale = self.stroke_scale(index);
            let windows = self.windows(index);
            let view = self.shots.reach(self.view_box, placed.spec.shown_depth());
            let info = placed.asset.info();
            let (initial, changes) = self.shown_states(index);
            let states: BTreeMap<&str, Channel> = info
                .states
                .iter()
                .map(|state| (state.as_str(), state_channel(state, initial, &changes)))
                .collect();
            let shows = |hull: &PaintedHull, time: f64| {
                hull.state.as_deref().is_none_or(|state| {
                    states
                        .get(state)
                        .is_some_and(|shown| shown.value_at(time) > 0.01)
                })
            };
            let paints: Vec<bool> = times
                .iter()
                .map(|&time| info.painted_hulls.iter().any(|hull| shows(hull, time)))
                .collect();
            if !paints.contains(&true) {
                continue;
            }
            let samples: Vec<BoundsSample> = times
                .iter()
                .zip(paints)
                .map(|(&time, paints)| {
                    // While no state shows anything, all states stand for where it is.
                    let hulls = info
                        .painted_hulls
                        .iter()
                        .filter(|hull| !paints || shows(hull, time));
                    let mut sample = self.bounds_sample(
                        index,
                        (hulls, &windows),
                        time,
                        static_scale,
                        &pose,
                        &view,
                    );
                    sample.shown &= paints;
                    sample
                })
                .collect();
            let ever_visible = samples.iter().any(|sample| sample.shown && !sample.outside);
            let outside = BoundsSample::checked(&samples, placed.spec.enters, placed.spec.exits)
                .filter(|&sample| {
                    let sample = &samples[sample];
                    sample.shown && !sample.inside()
                })
                .map(|sample| times[sample])
                .fold(None, |span: Option<(f64, f64)>, time| {
                    Some(span.map_or((time, time), |(from, _)| (from, time)))
                });
            found.push((placed.spec.id.clone(), outside, ever_visible));
        }
        for (instance, outside, ever_visible) in found {
            if let Some(span) = outside {
                let location = self.location(Some(&instance), Some(span));
                self.diagnose(
                    DiagnosticCode::OutOfBounds,
                    Severity::Warning,
                    "leaves the scene's view box".to_owned(),
                    location,
                );
            }
            if !ever_visible {
                let location = self.location(Some(&instance), None);
                self.diagnose(
                    DiagnosticCode::NeverVisible,
                    Severity::Note,
                    "never visible".to_owned(),
                    location,
                );
            }
        }
    }

    /// The solids the liquid of instance `index` carries at the start while `playing` and at the
    /// end otherwise, none while it has no sediment.
    fn carried_at(&self, index: usize, playing: bool) -> Vec<Carried> {
        if end_state(self.liquids.sediments.get(&index), playing).is_none() {
            return Vec::new();
        }
        self.liquids
            .solids
            .get(&index)
            .map(|(start, end)| if playing { start } else { end }.clone())
            .unwrap_or_default()
    }

    fn state_at(&self, timeline: &Timeline, time: f64, camera: CameraState) -> SceneState {
        let pose = |slot: &Slot, time: f64| {
            let id = self.slot_element(slot);
            timeline
                .tracks
                .get(&id)
                .map(|track| track.pose_at(time))
                .unwrap_or_default()
        };
        let mut instances = BTreeMap::new();
        for (index, placed) in self.instances.iter().enumerate() {
            if self.undrawn(index) {
                continue;
            }
            let (instance, info, placement) = (&placed.spec, placed.asset.info(), placed.placement);
            let parent = self.parent_frame(index, time, &pose);
            let own = pose(&Slot::Root(index), time);
            let frame = parent.within(&own, placement.to_scene(info.pivot), 0.0, Some(&placement));
            if frame.opacity <= 0.01 {
                continue;
            }
            let (state, parts) = self.shown(timeline, time, index);
            let origin = parent.affine.apply(Point::new(
                placement.at.x + own.translate_x,
                placement.at.y + own.translate_y,
            ));
            let mounted = |contained: bool| {
                placed
                    .mount
                    .as_ref()
                    .filter(|mount| mount.contained == contained)
                    .map(|mount| self.instances[mount.parent].spec.id.clone())
            };
            instances.insert(
                instance.id.clone(),
                InstanceState {
                    asset: placed.drawing.name.clone(),
                    parent: mounted(false),
                    inside: mounted(true),
                    fixed: instance.fixed,
                    depth: instance.shown_depth(),
                    x: origin.x,
                    y: origin.y,
                    scale_x: frame.scale_x * placed.drawing.ratio,
                    scale_y: frame.scale_y * placed.drawing.ratio,
                    fitted: placed.drawing.ratio,
                    rotate: frame.rotate,
                    skew_x: own.skew_x,
                    opacity: frame.opacity,
                    layer: self.layers.get(index).copied().unwrap_or(index),
                    bounds: frame.affine.apply_rect(&shown_bounds(instance, info)),
                    state,
                    slots: instance.slots.clone(),
                    role: self.bound_role(index).map(str::to_owned),
                    part_roles: instance.part_roles.clone(),
                    parts,
                    piece: instance.piece.clone(),
                    swing: end_state(self.liquids.swings.get(&index), time < self.duration),
                    sediment: end_state(self.liquids.sediments.get(&index), time < self.duration),
                    carries: self.carried_at(index, time < self.duration),
                    extracts: self
                        .liquids
                        .extracts
                        .get(&index)
                        .map(|(start, end)| if time < self.duration { start } else { end })
                        .cloned()
                        .unwrap_or_default(),
                    mixed: self
                        .liquids
                        .mixes
                        .get(&index)
                        .filter(|_| time >= self.duration)
                        .or_else(|| placed.spec.liquid.as_ref().map(|liquid| &liquid.mixed))
                        .cloned()
                        .unwrap_or_default(),
                    bodies: end_state(self.model.states.get(&index), time < self.duration),
                    heap: end_state(self.model.masses.heaps.get(&index), time < self.duration),
                },
            );
        }
        SceneState {
            view_box: self.view_box,
            overlays: self.overlays_at(timeline, time, &instances),
            instances,
            camera: camera::framed(camera, self.view_box),
            lights: self.lights.iter().map(|light| light.stated(time)).collect(),
        }
    }

    /// State of every overlay shown at `time` whose parent, if any, is among `instances`.
    fn overlays_at(
        &self,
        timeline: &Timeline,
        time: f64,
        instances: &BTreeMap<String, InstanceState>,
    ) -> BTreeMap<String, OverlayState> {
        let mut overlays = BTreeMap::new();
        let pose_at = |slot: &Slot, time: f64| {
            timeline
                .tracks
                .get(&self.slot_element(slot))
                .map(|track| track.pose_at(time))
                .unwrap_or_default()
        };
        for (index, placed) in self.overlays.iter().enumerate() {
            let parent_opacity = if let Some(parent) = placed.parent {
                if self.undrawn(parent) || !instances.contains_key(&self.instances[parent].spec.id)
                {
                    continue;
                }
                self.frame(parent, time, &pose_at).opacity
            } else {
                1.0
            };
            let pose = timeline
                .tracks
                .get(&self.overlay_element_id(index))
                .map(|track| track.pose_at(time))
                .unwrap_or_default();
            if pose.opacity * parent_opacity <= 0.01 {
                continue;
            }
            overlays.insert(
                placed.name.clone(),
                OverlayState {
                    source: placed.source.clone(),
                    parent: placed
                        .parent
                        .map(|parent| self.instances[parent].spec.id.clone()),
                    x: placed.at.x + pose.translate_x,
                    y: placed.at.y + pose.translate_y,
                    scale_x: placed.scale * pose.scale_x,
                    scale_y: placed.scale * pose.scale_y,
                    rotate: pose.rotate,
                    skew_x: pose.skew_x,
                    opacity: pose.opacity,
                    text: placed.text.clone(),
                    content: overlay_fingerprint(&placed.overlay),
                    layer: placed.layer,
                },
            );
        }
        overlays
    }

    /// Visible state group and posed parts of instance `index`.
    fn shown(
        &self,
        timeline: &Timeline,
        time: f64,
        index: usize,
    ) -> (Option<String>, BTreeMap<String, PartState>) {
        let (id, info) = (
            &self.instances[index].key,
            self.instances[index].asset.info(),
        );
        let state = info
            .states
            .iter()
            .map(|state| {
                let opacity = timeline
                    .tracks
                    .get(&state_id(id, state))
                    .map_or(0.0, |track| track.pose_at(time).opacity);
                (state, opacity)
            })
            .max_by(|first, second| first.1.total_cmp(&second.1))
            .map(|(state, _)| state.clone());
        let parts = info
            .parts
            .iter()
            .filter_map(|part| {
                let pose = if part.name == LIQUID_PART && self.liquids.swings.contains_key(&index) {
                    let keyed =
                        Self::pose(&self.channels, &Slot::Part(index, part.name.clone()), time);
                    self.liquids
                        .levels
                        .get(&index)
                        .map_or(keyed, |level| level.posed(part, keyed, time))
                } else {
                    timeline.tracks.get(&part_id(id, &part.name))?.pose_at(time)
                };
                let neutral = pose.is_identity_transform()
                    && (pose.opacity - 1.0).abs() < 1e-6
                    && (pose.draw - 1.0).abs() < 1e-6;
                (!neutral).then(|| (part.name.clone(), PartState::from(pose)))
            })
            .collect();
        (state, parts)
    }

    /// Element id of overlay `index`, nested under its parent instance's id when it has one.
    fn overlay_element_id(&self, index: usize) -> String {
        match self.overlays[index].parent {
            Some(instance) => format!(
                "{}--{}",
                self.instances[instance].key,
                overlay_id(self.overlays[index].layer)
            ),
            None => overlay_id(self.overlays[index].layer),
        }
    }

    /// `base:N` with the first `N` from 1 that no overlay in `existing` or `pending` uses.
    fn overlay_name(base: &str, existing: &[PlacedOverlay], pending: &[PlacedOverlay]) -> String {
        let taken = existing.len() + pending.len();
        (1..=taken + 1)
            .map(|ordinal| format!("{base}:{ordinal}"))
            .find(|candidate| {
                !existing
                    .iter()
                    .chain(pending)
                    .any(|placed| &placed.name == candidate)
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_rest_is_thinned_by_looking_at_its_ends() {
        let values = [0.0_f64, 1.0, 2.0]
            .into_iter()
            .chain([3.0; 1000])
            .chain([3.5, 4.0, 4.0]);
        let keys = values
            .zip(0..)
            .map(|(value, time)| (f64::from(time), value));
        let looks = std::cell::Cell::new(0);
        let kept = thinned_by(
            keys,
            |one, other| one.1.to_bits() == other.1.to_bits(),
            |from, to, between| {
                looks.set(looks.get() + 1);
                let progress = (between.0 - from.0) / (to.0 - from.0);
                (from.1 + (to.1 - from.1) * progress - between.1).abs() <= 0.01
            },
        );
        let expected = [
            (0.0, 0.0),
            (3.0, 3.0),
            (1002.0, 3.0),
            (1004.0, 4.0),
            (1005.0, 4.0),
        ];
        assert_eq!(kept, expected);
        assert!(looks.get() < 3000, "{} looks", looks.get());
    }

    #[test]
    fn diagnostic_samples_bound_long_deserialized_durations() {
        let registry = Registry::standard();
        let theme = Theme::new(serde_json::from_str(r##"{"roles":{"ink":{"color":"#000000"},"paper":{"color":"#ffffff"}},"min_delta_e":0}"##).unwrap()).unwrap();
        for seconds in [50_001, 1_000_000_000_000] {
            let duration = Duration::from_secs(seconds);
            let builder = SceneBuilder::new(
                "long",
                Rect::new(0.0, 0.0, 100.0, 100.0),
                duration,
                &registry,
                &theme,
            );
            let spec: SceneSpec =
                serde_json::from_str(&serde_json::to_string(&builder.spec).unwrap()).unwrap();
            let reader = stated::Reader {
                scene: &spec.id,
                cast: &Cast::new(),
                registry: &registry,
                theme: &theme,
            };
            let compositor = Compositor::new(&spec, &[], reader, None).unwrap();
            let samples = compositor.sample_times(20.0);
            assert_eq!(samples.len(), 1_000_001);
            assert_eq!(samples.first(), Some(&0.0));
            assert_eq!(samples.last(), Some(&duration.as_secs_f64()));
        }
    }
}
