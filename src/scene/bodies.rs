//! The model of bodies of the instances that state [`Mechanics`], worked out once every step is
//! applied and written as the channels and outlines that draw it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::rc::Rc;

use super::grains::{Masses, Seeded};
use super::{
    Compositor, Frame, InstanceSpec, Mount, OUTLINE_TOLERANCE, Placed, Slot, StepSpec, free_pose,
    swap_channel, thinned, thinned_by,
};
use crate::animation::{Placement, StateChange, parse_easing};
use crate::asset::{Asset, AssetInfo, DrawnShape, drawn_shapes, shape_outline};
use crate::diagnostic::{BuildError, DiagnosticCode, MechanicsError, PullError, Severity};
use crate::geom::{Affine, Point};
use crate::liquid::{Flow, LIQUID_PART, Landing, Moment, Push, Sloshing, liquid_corners};
use crate::mechanics::fracture::{self, Break};
use crate::mechanics::rig::{self, Drawing, Rig, carried, densified, distance_to, nested, real};
use crate::mechanics::world::{
    Absorption, Blow, Body, Container, Gust, Meeting, Placing, Press, World, turned, walls,
};
use crate::mechanics::{Bodies, Fracture, JointState, Mechanics};
use crate::params::{ParamValue, Params};
use crate::time::Easing;
use crate::timeline::Pose;
use crate::timeline::{Basis, Channel, Contour, Key, Outline, Prop, Track};
use crate::xml::Element;

/// Step that blows wind on the bodies of its targets.
pub(super) const WIND: &str = "wind";

/// Step that pulls a point of its target to a place and lets go.
pub(super) const PULL: &str = "pull";

/// Step that breaks the bodies of its targets as a blow of a stated energy would.
pub(super) const FRAGMENT: &str = "fragment";

/// World frames between two keys written.
const FRAMES_PER_KEY: usize = 10;

/// Instants a second the liquid of every moving container is read at, before its outline keys
/// are thinned, often enough for the straight move between two of them to follow a thin layer
/// a fast turn carries round the inside.
const LIQUID_READS_PER_SECOND: f64 = 300.0;

/// Speed in scene units per second, and turning rate in degrees per second, over the last
/// stretch between keys, under which a body counts as at rest when the scene ends.
pub(super) const AT_REST: f64 = 1.0;

/// Distance in scene or asset units, and angle in degrees, within which a dropped key is
/// reproduced by the keys kept around it.
const KEY_TOLERANCE: f64 = 0.01;

/// A part a `release` step cuts off a modelled instance.
struct Cut {
    source: usize,
    part: String,
    /// The instance the part continues as.
    piece: usize,
    time: f64,
}

/// Where a `pull` step draws its point.
#[derive(Clone, Copy)]
enum Place {
    /// A place in the scene.
    To(Point),
    /// An offset from where the point lies as the pull starts.
    By(Point),
}

/// A point of a modelled instance a `pull` step draws to a place over its span.
struct Pull {
    instance: usize,
    /// Name of the anchor marking the point.
    point: String,
    start: f64,
    end: f64,
    place: Place,
    easing: Easing,
    /// Swings per second of the whole instance on the spring of the pull, rigid when absent.
    ring: Option<f64>,
    /// Fraction of the damping that would stop that swing without overshoot.
    damping: f64,
}

/// Where the pull of `params` draws its point, how it eases there, the swings per second of its
/// spring, none when rigid, and the fraction of critical damping of that spring.
fn pull_motion(params: &Params) -> Result<(Place, Easing, Option<f64>, f64), PullError> {
    let pair = |key: &'static str| match params.get(key) {
        None => Ok(None),
        Some(ParamValue::Pair([x, y])) if x.is_finite() && y.is_finite() => {
            Ok(Some(Point::new(*x, *y)))
        }
        Some(_) => Err(PullError::Param(key)),
    };
    let place = match (pair("to")?, pair("by")?) {
        (Some(to), _) => Place::To(to),
        (None, Some(by)) => Place::By(by),
        (None, None) => return Err(PullError::NoPlace),
    };
    let easing = match params.get("easing") {
        None => Easing::SMOOTH,
        Some(ParamValue::Text(text)) => parse_easing(text).ok_or(PullError::Param("easing"))?,
        Some(_) => return Err(PullError::Param("easing")),
    };
    let number = |key: &'static str, valid: fn(f64) -> bool| match params.get(key) {
        None => Ok(None),
        Some(ParamValue::Number(value)) if value.is_finite() && valid(*value) => Ok(Some(*value)),
        Some(_) => Err(PullError::Param(key)),
    };
    let ring = number("ring", |ring| ring > 0.0)?;
    let damping = match (ring, number("damping", |damping| damping >= 0.0)?) {
        (None, Some(_)) => return Err(PullError::RigidDamping),
        (_, damping) => damping.unwrap_or(1.0),
    };
    Ok((place, easing, ring, damping))
}

/// A `fragment` step breaking a body of a modelled instance.
struct Cue {
    /// Step index.
    step: usize,
    target: usize,
    /// Part whose body breaks, the drawing outside parts when absent.
    part: Option<String>,
    time: f64,
    energy: f64,
    /// Where the blow lands in asset units, the centre of mass of the body when absent.
    at: Option<Point>,
}

/// A piece a body broke into, an instance of its own once the model is stepped.
#[derive(Clone)]
struct Made<'a> {
    spec: InstanceSpec,
    drawing: super::Fitted<'a>,
    /// What `drawing` names, at its size.
    asset: &'a dyn Asset,
    placement: Placement,
    /// When it breaks off.
    time: f64,
}

/// What every piece of one broken body has in common.
struct Template<'a> {
    spec: InstanceSpec,
    drawing: super::Fitted<'a>,
    /// What `drawing` names, at its size.
    asset: &'a dyn Asset,
    /// Asset units to scene units as the broken body was drawn.
    placement: Placement,
    /// Id each piece's own number is appended to.
    prefix: String,
}

/// A body broken in the scene.
#[derive(Clone)]
struct Broke {
    /// Instance whose body broke.
    owner: usize,
    /// Part the body drew, absent for the drawing outside parts.
    part: Option<String>,
    time: f64,
}

/// What a blow does to a breakable body.
enum Struck {
    /// It breaks into pieces.
    Broke(Break),
    /// It turns into `count` grains of mass `mass`, the cracks taking `consumed`.
    Ground {
        mass: usize,
        count: usize,
        consumed: f64,
    },
}

impl Struck {
    /// Energy the cracks it opens take.
    fn consumed(&self) -> f64 {
        match self {
            Self::Broke(broken) => broken.consumed,
            Self::Ground { consumed, .. } => *consumed,
        }
    }
}

/// Where every body of `world` lies.
fn placings(world: &World) -> Vec<Placing> {
    world.bodies.iter().map(|body| body.placing).collect()
}

/// Where every grain of `world` lies and the container holding it.
fn grain_places(world: &World) -> Vec<(Point, Option<usize>)> {
    world
        .granular
        .grains
        .iter()
        .map(|grain| (grain.position, grain.contained))
        .collect()
}

/// Keys the bodies of `rig` that follow their keys by the poses `posed` of their instance at the
/// start of each frame.
fn key_bodies(world: &mut World, rig: &Rig, posed: &[(Affine, f64)]) {
    for body in &mut world.bodies[rig.bodies.clone()] {
        if body.keyed.is_some() {
            let drawn = body.drawn;
            body.keyed = Some(
                posed
                    .iter()
                    .map(|&(affine, angle)| Placing {
                        position: affine.apply(drawn),
                        angle,
                    })
                    .collect(),
            );
        }
    }
}

/// Stiffness and damping of the spring by which `pull` holds the bodies of `rig`.
fn pull_spring(pull: &Pull, rig: &Rig, world: &World) -> (f64, f64) {
    pull.ring.map_or((f64::INFINITY, 0.0), |ring| {
        let mass: f64 = rig
            .regions
            .values()
            .flat_map(|region| &region.bodies)
            .map(|&body| world.bodies[body].mass)
            .sum();
        let turn = TAU * ring;
        let stiffness = mass * (turn * turn);
        (stiffness, 2.0 * pull.damping * (stiffness * mass).sqrt())
    })
}

/// Extends each of `snapshots` of the places and containers of the grains of `world` with the
/// grains added to it since, each where it comes in.
fn backfill(snapshots: &mut [Vec<(Point, Option<usize>)>], world: &World) {
    for places in snapshots {
        places.extend(
            world.granular.grains[places.len()..]
                .iter()
                .map(|grain| (grain.position, None)),
        );
    }
}

/// What breaking bodies leave while the model is stepped.
#[derive(Clone, Default)]
struct Shards<'a> {
    /// Pieces made, the first the instance after the last the scene holds.
    made: Vec<Made<'a>>,
    /// Instance and part each body that can still break is of, by body.
    breakers: BTreeMap<usize, (usize, Option<String>)>,
    broke: Vec<Broke>,
}

/// What the steps of a scene ask of the model, and what it gives back for drawing.
#[derive(Default)]
pub(super) struct Model {
    /// Instances in the scene as it enters, before its steps add any.
    pub(super) entered: usize,
    cuts: Vec<Cut>,
    /// Instances freed of their keys, each with when.
    drops: Vec<(usize, f64)>,
    winds: Vec<Gust>,
    /// Pulls in the order they start.
    pulls: Vec<Pull>,
    cues: Vec<Cue>,
    /// Outlines each bent shape of an instance takes, by instance.
    pub(super) bends: BTreeMap<usize, Vec<Bend>>,
    /// How the bodies of each modelled instance move at the start and at the end.
    pub(super) states: BTreeMap<usize, (Option<Bodies>, Option<Bodies>)>,
    /// What the steps ask of the masses of grains and what the model gives back for them.
    pub(super) masses: Masses,
    /// The liquid of each container moved with the bodies, by instance.
    pub(super) liquids: BTreeMap<usize, Modelled>,
}

impl Model {
    /// The model of a scene `entered` instances enter with, before its steps ask anything of it.
    pub(super) fn entering(entered: usize) -> Self {
        Self {
            entered,
            ..Self::default()
        }
    }
}

/// The liquid of a container through the scene, as the model of bodies and the liquids stepped
/// together move it.
#[derive(Clone)]
pub(super) struct Modelled {
    /// Times of the keys.
    pub(super) times: Vec<f64>,
    /// Its surfaces and where what it carries lies at them, with how it moves at the end.
    pub(super) sloshing: Sloshing,
    /// How it moves and what it holds at each key.
    pub(super) states: Vec<Moment>,
    /// Whether the world holds it, lifting and holding back the bodies lying in it.
    pub(super) held: bool,
}

/// A liquid held by a modelled container.
struct Holder {
    liquid: usize,
    container: usize,
    carrier: usize,
    /// Each solid the liquid carries that takes up a mass of grains, with the index of that mass.
    masses: Vec<(usize, usize)>,
}

/// The bodies, grains and liquids as they lie at the start of a frame, with what happened to them
/// by then.
#[derive(Clone)]
struct Stepping<'a> {
    frame: usize,
    world: World,
    rigs: BTreeMap<usize, Rig>,
    /// Instance and mount of each container of the world.
    containers: Vec<(usize, Mount)>,
    /// Instance, container among the world's and carrier body of each liquid the world holds.
    pooled: Vec<(usize, usize, usize)>,
    overloaded: Vec<(usize, String, f64)>,
    /// Body each pull holds, the point as an offset from its centre of mass as drawn, and the
    /// joint pulling it.
    pulled: Vec<(usize, Point, usize)>,
    /// Place each pull draws its point to, once it has started.
    destinations: Vec<Option<Point>>,
    seeded: Vec<Seeded>,
    snapshots: Vec<(f64, Vec<Placing>)>,
    grain_snapshots: Vec<Vec<(Point, Option<usize>)>>,
    shards: Shards<'a>,
    /// How many breaks, cuts, changes of state and drops have come.
    struck: usize,
    cut: usize,
    restated: usize,
    dropped: usize,
    showing: BTreeMap<usize, usize>,
    history: History,
    crossings: Vec<Crossing>,
    inside_before: BTreeMap<usize, usize>,
    passes: Passes,
    /// The liquids, with their states at each key so far, absent before the first frame.
    flowing: Option<(Flow, Vec<Vec<Moment>>)>,
}

/// A run stopped short of `until`, which a later one goes on from while the steps applied since
/// change nothing before then.
pub(super) struct Kept<'a> {
    until: f64,
    entry: usize,
    /// Instance of each container whose liquid it moves.
    moving: Vec<usize>,
    stepping: Stepping<'a>,
}

/// Frames before the end of a run at which it is kept, more than the liquids read ahead.
const KEPT_SHORT: usize = 5;

/// The bodies, grains and liquids stepped together, with what happened to them.
pub(super) struct Run<'a> {
    /// Modelled instances among those the scene enters with.
    sources: Vec<usize>,
    world: World,
    rigs: BTreeMap<usize, Rig>,
    /// Instance and mount of each container of the world.
    containers: Vec<(usize, Mount)>,
    seeded: Vec<Seeded>,
    snapshots: Vec<(f64, Vec<Placing>)>,
    grain_snapshots: Vec<Vec<(Point, Option<usize>)>>,
    shards: Shards<'a>,
    crossings: Vec<Crossing>,
    /// Each pair of groups whose keyed bodies passed through each other, the lower first, with
    /// the seconds they did.
    passes: Vec<((usize, usize), (f64, f64))>,
    /// Instance showing each group of bodies at the end.
    showing: BTreeMap<usize, usize>,
    /// Joints that cannot hold what is drawn on them, with their instances and since when.
    overloaded: Vec<(usize, String, f64)>,
    /// The liquid of each container moved, by instance.
    liquids: BTreeMap<usize, Modelled>,
    /// Area the liquid of each container moved and the bodies lying in it take at the end, in
    /// the units of its inside, by instance.
    occupied: BTreeMap<usize, f64>,
    /// Pose at the end of each slot the bodies move.
    pub(super) posed: BTreeMap<Slot, Pose>,
}

impl Run<'_> {
    /// Instance and part of each body that broke, the part absent for the drawing outside parts.
    pub(super) fn broken(&self) -> impl Iterator<Item = (usize, Option<&String>)> {
        let broke = self.shards.broke.iter();
        broke.map(|broke| (broke.owner, broke.part.as_ref()))
    }
}

/// Placings of every body at the last three frame boundaries stepped, the oldest first.
#[derive(Clone)]
struct History {
    times: [f64; 3],
    placings: [Vec<Placing>; 3],
    /// Centre of mass as drawn of each body the scene starts with.
    drawn: Vec<Point>,
}

impl History {
    /// The bodies of `world` as they lie now at time zero, the two boundaries before moved back
    /// at the speeds they move at now.
    fn new(world: &World) -> Self {
        let back = |frames: f64| -> Vec<Placing> {
            let lapse = frames * World::FRAME;
            world
                .bodies
                .iter()
                .map(|body| Placing {
                    position: Point::new(
                        body.placing.position.x - body.velocity.x * lapse,
                        body.placing.position.y - body.velocity.y * lapse,
                    ),
                    angle: body.placing.angle - body.spin * lapse,
                })
                .collect()
        };
        Self {
            times: [-2.0 * World::FRAME, -World::FRAME, 0.0],
            placings: [
                back(2.0),
                back(1.0),
                world.bodies.iter().map(|body| body.placing).collect(),
            ],
            drawn: world.bodies.iter().map(|body| body.drawn).collect(),
        }
    }

    /// Tells where `body` was by the point `offset` from its centre of mass as drawn, its centre
    /// of mass from now on.
    fn recentre(&mut self, body: usize, offset: Point) {
        for placings in &mut self.placings {
            placings[body] = placings[body].about(offset);
        }
        let drawn = &mut self.drawn[body];
        *drawn = Point::new(drawn.x + offset.x, drawn.y + offset.y);
    }

    /// Notes the bodies of `world` as they lie at `time`, the boundary after the last noted.
    fn push(&mut self, time: f64, world: &World) {
        self.times.rotate_left(1);
        self.placings.rotate_left(1);
        self.times[2] = time;
        self.placings[2].clear();
        self.placings[2].extend(world.bodies.iter().map(|body| body.placing));
    }

    /// Placing of `body` at `time` on the parabola through its last three placings noted.
    fn placing(&self, body: usize, time: f64) -> Placing {
        let [first, second, third] = self.times;
        let weights = [
            (time - second) * (time - third) / ((first - second) * (first - third)),
            (time - first) * (time - third) / ((second - first) * (second - third)),
            (time - first) * (time - second) / ((third - first) * (third - second)),
        ];
        let mut placing = Placing {
            position: Point::default(),
            angle: 0.0,
        };
        for (weight, placings) in weights.iter().zip(&self.placings) {
            let noted = placings[body];
            placing.position.x += weight * noted.position.x;
            placing.position.y += weight * noted.position.y;
            placing.angle += weight * noted.angle;
        }
        placing
    }
}

/// What a change of state did to the bodies of a modelled instance.
struct Redrawn {
    /// Each body changed, with how far its centre of mass moved as drawn.
    moved: Vec<(usize, Point)>,
    /// Joints that cannot hold what is then drawn on them.
    overloaded: Vec<String>,
}

/// A body of a modelled instance as its drawing is placed.
struct Carrier {
    body: usize,
    drawing: Affine,
}

impl Carrier {
    /// Map of the drawing of the body as `history` places it at `time`.
    fn map(&self, history: &History, time: f64) -> Affine {
        carried(
            history.drawn[self.body],
            history.placing(self.body, time),
            self.drawing,
        )
    }
}

/// A slot of a modelled instance whose pose the bodies give while they move.
enum Live {
    /// The root of an instance placed by the inverse of `unplaced`, turning about `pivot`.
    Root {
        carrier: Carrier,
        unplaced: Affine,
        pivot: Point,
    },
    /// A part turning about `pivot` on its own body, drawn within the part `parent` carries.
    Part {
        carrier: Carrier,
        parent: Carrier,
        pivot: Point,
    },
}

impl Live {
    /// `posed` with the offset and turn `history` gives at `time`.
    fn pose(&self, history: &History, time: f64, posed: Pose) -> Pose {
        let (offset, rotate) = match self {
            Self::Root {
                carrier,
                unplaced,
                pivot,
            } => decomposed(carrier.map(history, time).then(unplaced), *pivot),
            Self::Part {
                carrier,
                parent,
                pivot,
            } => decomposed(
                parent
                    .map(history, time)
                    .inverse()
                    .unwrap_or_default()
                    .then(&carrier.map(history, time)),
                *pivot,
            ),
        };
        Pose {
            translate_x: offset.x,
            translate_y: offset.y,
            rotate,
            ..posed
        }
    }
}

/// The mechanics of `mechanics` that bear on part `part` drawn alone as `info`, the part's own
/// settings taking the place of the instance's and no hold keeping it.
fn part_mechanics(mechanics: &Mechanics, part: &str, info: &AssetInfo) -> Mechanics {
    let mut mechanics = mechanics.clone();
    let own = mechanics.parts.remove(part).unwrap_or_default();
    mechanics.parts.retain(|name, _| info.part(name).is_some());
    mechanics.fracture = own.fracture;
    mechanics.density = own.density.or(mechanics.density);
    mechanics.modulus = own.modulus.unwrap_or(mechanics.modulus);
    mechanics.yield_strain = own.yield_strain.unwrap_or(mechanics.yield_strain);
    mechanics.hardening = own.hardening.unwrap_or(mechanics.hardening);
    mechanics.hold = None;
    mechanics
}

/// Outlines of one shape of a drawing that bends with its spine.
pub(super) struct Bend {
    /// Place of the shape among the shapes of the drawing.
    pub(super) order: usize,
    pub(super) outlines: Vec<Outline>,
    pub(super) contours: Vec<Contour>,
}

/// Where the side from `start` to `end` meets the level `level`.
fn at_level(start: Point, end: Point, level: f64) -> Point {
    let fraction = (level - start.y) / (end.y - start.y);
    Point::new(start.x + (end.x - start.x) * fraction, level)
}

/// The part of `outline`, in asset units where up runs towards smaller `y`, at or below the level
/// of `mouth`, with the index of its side along that level nearest `mouth` through which things
/// enter, or of its side nearest `mouth` when the outline lies wholly below it.
fn below_mouth(outline: &[Point], mouth: Point) -> Option<(Vec<Point>, usize)> {
    let level = mouth.y;
    let mut corners: Vec<Point> = Vec::with_capacity(outline.len() + 2);
    let mut openings = Vec::new();
    let keep = |corners: &mut Vec<Point>, point: Point| {
        if corners
            .last()
            .is_none_or(|last| last.distance(point) > 1e-9)
        {
            corners.push(point);
        }
        corners.len() - 1
    };
    for (index, &start) in outline.iter().enumerate() {
        let end = outline[(index + 1) % outline.len()];
        let (start_below, end_below) = (start.y >= level, end.y >= level);
        if start_below {
            keep(&mut corners, start);
        }
        if start_below != end_below {
            let at = keep(&mut corners, at_level(start, end, level));
            if start_below {
                openings.push(at);
            }
        }
    }
    if corners.len() > 1 && corners[0].distance(corners[corners.len() - 1]) <= 1e-9 {
        corners.pop();
    }
    if corners.len() < 3 {
        return None;
    }
    let count = corners.len();
    let candidates: Vec<usize> = if openings.is_empty() {
        (0..count).collect()
    } else {
        openings.into_iter().map(|at| at % count).collect()
    };
    let opening = candidates
        .into_iter()
        .min_by(|&first, &second| {
            let side =
                |index: usize| distance_to(mouth, corners[index], corners[(index + 1) % count]);
            side(first).total_cmp(&side(second))
        })
        .unwrap_or(0);
    Some((corners, opening))
}

/// Element id of the path drawing shape `order` of instance `key` as it bends.
fn bend_id(key: &str, order: usize) -> String {
    format!("{key}--bend-{order}")
}

/// Replaces each shape of `drawing` that `bends` names with a path through its first outline,
/// painted as the shape was, its id the one [`import`](Compositor::import) turns into [`bend_id`].
pub(super) fn bend(drawing: &mut Element, bends: &[Bend]) {
    let by_order: BTreeMap<usize, &Bend> = bends.iter().map(|bend| (bend.order, bend)).collect();
    crate::asset::each_shape_mut(drawing, &mut |order, element| {
        let Some(bend) = by_order.get(&order) else {
            return;
        };
        let mut path = Element::new("path").with("id", format!("-bend-{order}"));
        for (name, value) in &element.attrs {
            if name == "transform" || !super::GEOMETRY.contains(&name.as_str()) {
                path.set(name.as_str(), value.as_str());
            }
        }
        let first = bend
            .outlines
            .first()
            .expect("every bend keeps the outline it starts from");
        path.set(
            "d",
            crate::timeline::path_data(&bend.contours, &first.corners),
        );
        *element = path;
    });
}

/// Groups that went into a container or out of one as the scene starts or at the end of a frame.
#[derive(Clone)]
struct Crossing {
    /// Seconds then.
    time: f64,
    /// Where every body was then.
    placings: Vec<Placing>,
    /// Each group that crossed, with the container it is in from then on, if any.
    moved: Vec<(usize, Option<usize>)>,
}

impl Crossing {
    /// The groups of `world` that went into a container or out of one at `time` since `inside`
    /// held them, which it updates, leaving out each group whose whole drawing broke in `broke`.
    fn since(
        world: &World,
        broke: &[Broke],
        inside: &mut BTreeMap<usize, usize>,
        time: f64,
    ) -> Option<Self> {
        let now: BTreeMap<usize, usize> = world
            .bodies
            .iter()
            .filter_map(|body| Some((body.group, body.contained?)))
            .collect();
        let gone: BTreeSet<usize> = broke
            .iter()
            .filter(|broke| broke.part.is_none())
            .map(|broke| broke.owner)
            .collect();
        let moved: Vec<(usize, Option<usize>)> = inside
            .keys()
            .filter(|group| !now.contains_key(group) && !gone.contains(group))
            .map(|&group| (group, None))
            .chain(
                now.iter()
                    .filter(|(group, container)| inside.get(group) != Some(container))
                    .map(|(&group, &container)| (group, Some(container))),
            )
            .collect();
        *inside = now;
        (!moved.is_empty()).then(|| Self {
            time,
            placings: world.bodies.iter().map(|body| body.placing).collect(),
            moved,
        })
    }
}

/// Pairs of groups, the lower first, whose bodies following their keys pass through each other in
/// `world`, `met` keeping what was found of each pair.
fn passing(world: &World, met: &mut BTreeMap<(usize, usize), Meeting>) -> BTreeSet<(usize, usize)> {
    world
        .passing_through(met)
        .into_iter()
        .map(|(first, second)| {
            let (one, other) = (world.bodies[first].group, world.bodies[second].group);
            (one.min(other), one.max(other))
        })
        .collect()
}

/// Groups whose bodies following their keys pass through each other, and when.
#[derive(Clone)]
struct Passes {
    /// Pairs drawn passing through each other, left out until they come apart.
    drawn: BTreeSet<(usize, usize)>,
    /// Pairs passing through each other now, with the first and the last seconds they did.
    open: BTreeMap<(usize, usize), (f64, f64)>,
    /// Pairs that passed through each other, with the first and the last seconds they did.
    spans: Vec<((usize, usize), (f64, f64))>,
    /// What was last found of each pair of bodies.
    met: BTreeMap<(usize, usize), Meeting>,
}

impl Passes {
    /// Leaves out the pairs passing through each other in `world` as the scene starts.
    fn new(world: &World) -> Self {
        let mut met = BTreeMap::new();
        Self {
            drawn: passing(world, &mut met),
            open: BTreeMap::new(),
            spans: Vec::new(),
            met,
        }
    }

    /// Notes the pairs passing through each other in `world` at `time`.
    fn note(&mut self, world: &World, time: f64) {
        let now = passing(world, &mut self.met);
        self.drawn.retain(|pair| now.contains(pair));
        let (going, ended): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.open)
            .into_iter()
            .partition(|(pair, _)| now.contains(pair));
        self.open = going;
        self.spans.extend(ended);
        for pair in now.difference(&self.drawn) {
            self.open
                .entry(*pair)
                .and_modify(|(_, last)| *last = time)
                .or_insert((time, time));
        }
    }

    /// Each pair that passed through each other with its seconds, in the order they began.
    fn finish(mut self) -> Vec<((usize, usize), (f64, f64))> {
        self.spans.extend(self.open);
        self.spans
            .sort_by(|(first, (start, _)), (second, (other, _))| {
                start.total_cmp(other).then(first.cmp(second))
            });
        self.spans
    }
}

/// How the model draws one instance.
#[derive(Debug, Clone)]
struct Shown {
    /// Instance whose rig holds its bodies.
    rig: usize,
    /// Region of that rig each region of the instance's own drawing is, by its own name.
    regions: BTreeMap<Option<String>, Option<String>>,
    /// Rig and body carrying the inside of the container it is drawn in.
    holder: Option<(usize, usize)>,
    /// Whether its keys move it, so its own channels stay.
    keyed: bool,
    /// Whether its root has left the keys.
    free: bool,
    /// Parts of its drawing cut free in this scene and shown from then on by another instance,
    /// with the time each is cut.
    cut: BTreeMap<String, f64>,
}

/// Whether `channel` joining `beside`, the channels of its slot, leaves the pose before it starts
/// as it was.
fn starts_unseen<'c>(channel: &Channel, beside: impl Iterator<Item = &'c Channel>) -> bool {
    channel.keys.first().is_none_or(|first| {
        let neutral = first.value.to_bits() == channel.prop.neutral().to_bits();
        if channel.basis == Basis::Relative {
            return neutral;
        }
        beside
            .filter(|other| other.prop == channel.prop && other.basis == Basis::Absolute)
            .filter_map(Channel::start)
            .min_by(f64::total_cmp)
            .map_or(neutral, |earliest| earliest <= first.time)
    })
}

/// Whether `prop` moves, turns, scales or skews.
pub(super) fn transforms(prop: Prop) -> bool {
    matches!(
        prop,
        Prop::TranslateX
            | Prop::TranslateY
            | Prop::Rotate
            | Prop::ScaleX
            | Prop::ScaleY
            | Prop::SkewX
    )
}

/// Offset and turn in degrees of `map` about `pivot`.
fn decomposed(map: Affine, pivot: Point) -> (Point, f64) {
    let [horizontal, vertical, ..] = map.matrix();
    let moved = map.apply(pivot);
    (
        Point::new(moved.x - pivot.x, moved.y - pivot.y),
        libm::atan2(vertical, horizontal).to_degrees(),
    )
}

/// `keys` without those the straight move between the keys kept around them reproduces within
/// [`KEY_TOLERANCE`], the first and the last kept.
fn thinned_keys(keys: Vec<Key>) -> Vec<Key> {
    thinned_by(keys, |from, to, between| {
        between.iter().all(|key| {
            let progress = (key.time - from.time) / (to.time - from.time);
            (from.value + (to.value - from.value) * progress - key.value).abs() <= KEY_TOLERANCE
        })
    })
}

/// Absolute channels through the offsets and turns of `poses` at `times`, turns unwound from
/// `start` degrees so no key jumps a full turn.
fn pose_channels(times: &[f64], poses: &[(Point, f64)], start: f64) -> Vec<Channel> {
    let mut turn = start;
    let unwound: Vec<f64> = poses
        .iter()
        .map(|&(_, rotate)| {
            turn = rotate - 360.0 * ((rotate - turn) / 360.0).round();
            turn
        })
        .collect();
    let channel = |prop, value: &dyn Fn(usize) -> f64| {
        let keys = times
            .iter()
            .enumerate()
            .map(|(index, &time)| Key::new(time, value(index)))
            .collect();
        Channel::new(prop, Basis::Absolute, thinned_keys(keys))
    };
    vec![
        channel(Prop::TranslateX, &|index| poses[index].0.x),
        channel(Prop::TranslateY, &|index| poses[index].0.y),
        channel(Prop::Rotate, &|index| unwound[index]),
    ]
}

impl<'a> Compositor<'a> {
    /// Whether instance `index` states mechanics and is no mass of grains.
    pub(super) fn modelled(&self, index: usize) -> bool {
        self.instances[index].spec.mechanics.is_some() && !self.mass(index)
    }

    /// The slots of each of `sources` whose pose its bodies, rigged as `rigs` says and freed of
    /// their keys as `drops` says, give while they move, which are its root unless keys move it
    /// all through and each part on a body of its own but its `liquid` part.
    fn live_slots(
        &self,
        sources: &[usize],
        rigs: &BTreeMap<usize, Rig>,
        drops: &[(usize, f64)],
    ) -> BTreeMap<Slot, Live> {
        let mut live = BTreeMap::new();
        for &source in sources {
            let (rig, placed) = (&rigs[&source], &self.instances[source]);
            let info = placed.asset.info();
            let carrier = |body: usize| Carrier {
                body,
                drawing: rig.drawing,
            };
            let root = rig.regions[&None].bodies[0];
            let free = drops.iter().any(|(target, _)| *target == source);
            let placement = placed.placement.affine();
            if (rig.anchor.is_some() || free)
                && let Some(unplaced) = placement.inverse()
            {
                live.insert(
                    Slot::Root(source),
                    Live::Root {
                        carrier: carrier(root),
                        unplaced,
                        pivot: placement.apply(info.pivot),
                    },
                );
            }
            for part in &info.parts {
                if part.name == LIQUID_PART
                    || placed
                        .spec
                        .released
                        .iter()
                        .any(|gone| nested(info, &part.name, gone))
                {
                    continue;
                }
                let body = rig.carriers[&part.name];
                let parent = part
                    .within
                    .as_ref()
                    .map_or(root, |within| rig.carriers[within]);
                if body != parent {
                    live.insert(
                        Slot::Part(source, part.name.clone()),
                        Live::Part {
                            carrier: carrier(body),
                            parent: carrier(parent),
                            pivot: part.pivot,
                        },
                    );
                }
            }
        }
        live
    }

    /// Adds to `tracks` the outline tracks of the shapes of instance `index`, drawn as `id`, that
    /// the model bends.
    pub(super) fn add_bend_tracks(
        &self,
        index: usize,
        id: &str,
        tracks: &mut BTreeMap<String, Track>,
    ) {
        for bent in self.model.bends.get(&index).into_iter().flatten() {
            let mut track = Track::new(Point::default());
            track.contours.clone_from(&bent.contours);
            track.outlines.clone_from(&bent.outlines);
            tracks.insert(bend_id(id, bent.order), track);
        }
    }

    pub(super) fn mechanics_error(&self, index: usize, error: MechanicsError) -> BuildError {
        BuildError::Mechanics {
            scene: self.scene.clone(),
            instance: self.instances[index].spec.id.clone(),
            error,
        }
    }

    /// An animation failure at one scene step.
    pub(super) fn step_error(&self, index: usize, animation: &str, message: String) -> BuildError {
        BuildError::Animation {
            scene: self.scene.clone(),
            step: index,
            animation: animation.to_owned(),
            message,
        }
    }

    /// Whether instance `index` starts the scene free of its keys, as the scene it continues left
    /// it.
    fn starts_free(&self, index: usize) -> bool {
        self.instances[index]
            .spec
            .bodies
            .as_ref()
            .is_some_and(|bodies| bodies.free)
    }

    /// Frees modelled instance `target` of its keys at `time`.
    pub(super) fn drop_bodies(&mut self, target: usize, time: f64) -> Result<(), BuildError> {
        if self
            .model
            .drops
            .iter()
            .any(|(dropped, _)| *dropped == target)
            || self.model.cuts.iter().any(|cut| cut.piece == target)
            || self.starts_free(target)
        {
            return Err(self.mechanics_error(target, MechanicsError::Dropped));
        }
        self.model.drops.push((target, time));
        Ok(())
    }

    /// Records that `part` of modelled instance `source` goes on as instance `piece` from `time`,
    /// with the mechanics of the source that bear on what it draws.
    pub(super) fn cut_bodies(&mut self, source: usize, part: &str, piece: usize, time: f64) {
        let mechanics = part_mechanics(
            self.instances[source]
                .spec
                .mechanics
                .as_ref()
                .expect("a cut source states mechanics"),
            part,
            self.instances[piece].asset.info(),
        );
        self.instances[piece].spec.mechanics = Some(mechanics);
        self.model.cuts.push(Cut {
            source,
            part: part.to_owned(),
            piece,
            time,
        });
    }

    /// Records the break of a `fragment` step.
    pub(super) fn fragment(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let fail = |message| self.step_error(index, FRAGMENT, message);
        let energy = match step.params.get("energy") {
            Some(ParamValue::Number(value)) if value.is_finite() && *value > 0.0 => *value,
            _ => return Err(fail("`energy` needs a positive number".to_owned())),
        };
        let at = match step.params.get("at") {
            None => None,
            Some(ParamValue::Pair([x, y])) if x.is_finite() && y.is_finite() => {
                Some(Point::new(*x, *y))
            }
            Some(_) => return Err(fail("`at` needs a point".to_owned())),
        };
        let part = match step.params.get("part") {
            None => None,
            Some(ParamValue::Text(part)) => Some(part.clone()),
            Some(_) => return Err(fail("`part` needs a name".to_owned())),
        };
        if step.targets.is_empty() {
            return Err(fail("it names no instance".to_owned()));
        }
        for name in &step.targets {
            let fail = |message| self.step_error(index, FRAGMENT, message);
            let target = self.find_instance(index, name)?;
            if !self.modelled(target) {
                return Err(fail(format!("`{name}` is not modelled as a rigid body")));
            }
            let breaks = self.instances[target]
                .spec
                .mechanics
                .as_ref()
                .and_then(|mechanics| mechanics.fracture_of(part.as_deref()));
            if breaks.is_none() {
                return Err(fail(match &part {
                    Some(part) => format!("part `{part}` of `{name}` states no fracture"),
                    None => format!("`{name}` states no fracture"),
                }));
            }
            self.model.cues.push(Cue {
                step: index,
                target,
                part: part.clone(),
                time: step.start,
                energy,
                at,
            });
        }
        Ok(())
    }

    /// Records the wind of a `wind` step.
    pub(super) fn wind(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let fail = |message| self.step_error(index, WIND, message);
        let number = |name: &str| match step.params.get(name) {
            None => Ok(None),
            Some(ParamValue::Number(value)) if value.is_finite() => Ok(Some(*value)),
            Some(_) => Err(fail(format!("`{name}` needs a number"))),
        };
        let strength =
            number("strength")?.ok_or_else(|| fail("`strength` needs a number".to_owned()))?;
        let heading = number("heading")?.unwrap_or(0.0);
        if step.targets.is_empty() {
            return Err(fail("it names no instance".to_owned()));
        }
        let mut instances = Vec::with_capacity(step.targets.len());
        for name in &step.targets {
            let target = self.find_instance(index, name)?;
            if !self.modelled(target) && !self.mass(target) {
                return Err(fail(format!("`{name}` states no mechanics")));
            }
            instances.push(target);
        }
        let (sin, cos) = libm::sincos(heading.to_radians());
        self.model.winds.push(Gust {
            instances,
            start: step.start,
            end: step.end,
            strength,
            heading: Point::new(cos, sin),
        });
        Ok(())
    }

    /// Records the pull of a `pull` step.
    pub(super) fn pull(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let target = self.sole_target(index, step)?;
        let name = &self.instances[target].spec.id;
        let fail = |error| BuildError::Pull {
            scene: self.scene.clone(),
            step: index,
            instance: name.clone(),
            error,
        };
        if !self.modelled(target) {
            return Err(fail(PullError::Unmodelled));
        }
        if self.model.cuts.iter().any(|cut| cut.piece == target) {
            return Err(fail(PullError::Piece));
        }
        if step.end - step.start <= 1e-9 {
            return Err(fail(PullError::Instant));
        }
        let Some(ParamValue::Text(point)) = step.params.get("point") else {
            return Err(fail(PullError::Param("point")));
        };
        let placed = &self.instances[target];
        let info = placed.asset.info();
        if !info.anchors.contains_key(point) {
            return Err(BuildError::MissingPart {
                scene: self.scene.clone(),
                animation: PULL.to_owned(),
                instance: name.clone(),
                kind: "anchor",
                name: point.clone(),
            });
        }
        if let Some(part) = info.parts.iter().find(|part| part.anchors.contains(point))
            && placed
                .spec
                .released
                .iter()
                .any(|gone| nested(info, &part.name, gone))
        {
            return Err(fail(PullError::CutOff {
                point: point.clone(),
                part: part.name.clone(),
            }));
        }
        let (place, easing, ring, damping) = pull_motion(&step.params).map_err(fail)?;
        if let Some(other) = self.model.pulls.iter().find(|other| {
            other.instance == target
                && other.point == *point
                && other.start < step.end - 1e-9
                && step.start < other.end - 1e-9
        }) {
            return Err(fail(PullError::Overlapping {
                start: other.start,
                end: other.end,
            }));
        }
        self.model.pulls.push(Pull {
            instance: target,
            point: point.clone(),
            start: step.start,
            end: step.end,
            place,
            easing,
            ring,
            damping,
        });
        Ok(())
    }

    /// Whether `part` of instance `index` is the liquid of a container, which the model never
    /// moves and whose pose states how much of it there is.
    fn liquid_part(&self, index: usize, part: &str) -> bool {
        part == LIQUID_PART && self.vessel(index).is_some()
    }

    /// Fails when a modelled instance of `sources` rides another, is scaled by its pose or a step,
    /// or has a part keyed other than its liquid.
    fn check_model(&self, sources: &[usize]) -> Result<(), BuildError> {
        let scaled =
            |pose_x: f64, pose_y: f64| (pose_x - 1.0).abs() > 1e-9 || (pose_y - 1.0).abs() > 1e-9;
        for &source in sources {
            let placed = &self.instances[source];
            if placed.mount.is_some() {
                return Err(self.mechanics_error(source, MechanicsError::Mounted));
            }
            if scaled(placed.spec.pose.scale_x, placed.spec.pose.scale_y) {
                return Err(self.mechanics_error(source, MechanicsError::Scaled));
            }
            if let Some((name, _)) = placed
                .spec
                .parts
                .iter()
                .find(|(name, pose)| !self.liquid_part(source, name) && pose.is_transformed())
            {
                return Err(self.mechanics_error(source, MechanicsError::KeyedPart(name.clone())));
            }
        }
        let tracks = self.slot_tracks();
        for (slot, channel) in &self.channels {
            if let Slot::Root(index) = slot
                && sources.contains(index)
                && matches!(channel.prop, Prop::ScaleX | Prop::ScaleY)
                && channel.keys.iter().any(|key| {
                    let pose = Self::slot_pose(&tracks, slot, key.time);
                    scaled(pose.scale_x, pose.scale_y)
                })
            {
                return Err(self.mechanics_error(*index, MechanicsError::Scaled));
            }
            if let Slot::Part(index, name) = slot
                && channel.step.is_some()
                && transforms(channel.prop)
                && self.modelled(*index)
                && !self.liquid_part(*index, name)
            {
                return Err(self.mechanics_error(*index, MechanicsError::KeyedPart(name.clone())));
            }
        }
        Ok(())
    }

    /// Steps the bodies of every modelled instance and the grains of every mass among the first
    /// `entry` with the liquids of the containers through the scene and writes how they move
    /// into the channels of their instances, the copies inside containers they lie in or fall
    /// into, the outlines of what bends and the elements of each grain.
    pub(super) fn simulate(&mut self, entry: usize) -> Result<(), BuildError> {
        if let Some(run) = self.stepped(entry, self.duration)? {
            self.write_run(run, entry);
        }
        self.kept.take();
        Ok(())
    }

    /// Drops the kept run unless it lies as it would with the channels about to be added, each
    /// with its slot, which start no earlier than it stops and change nothing before they start.
    /// What drives an overlay or an instance the model never meets moves no body and no liquid.
    /// Whirls and changes of state come with them unless they come `alone`, and drop the run.
    pub(super) fn keep_through(&self, added: &[(Slot, Channel)], alone: bool) {
        let mut kept = self.kept.borrow_mut();
        let Some(until) = kept.as_ref().map(|kept| kept.until) else {
            return;
        };
        let idle = |slot: &Slot, channel: &Channel| {
            let met = match slot {
                Slot::Root(index) | Slot::Part(index, _) => self.meets_model(*index),
                Slot::Overlay(_) => false,
            };
            if !met {
                return true;
            }
            let beside = self.channels.iter().filter(|(other, _)| other == slot);
            channel.start().is_none_or(|start| start >= until)
                && starts_unseen(channel, beside.map(|(_, channel)| channel))
        };
        if !alone || !added.iter().all(|(slot, channel)| idle(slot, channel)) {
            *kept = None;
        }
    }

    /// Whether the model of bodies may read the pose of instance `index`, which has mechanics,
    /// holds a liquid, rides an instance or carries one.
    fn meets_model(&self, index: usize) -> bool {
        let placed = &self.instances[index];
        placed.spec.mechanics.is_some()
            || placed.mount.is_some()
            || self.vessel(index).is_some()
            || self.instances.iter().any(|other| {
                other
                    .mount
                    .as_ref()
                    .is_some_and(|mount| mount.parent == index)
            })
    }

    /// Area the liquid of each container moved and the bodies lying in it take at `time`, in the
    /// units of its inside, as the steps applied so far move them, by instance. Empty when the
    /// steps so far leave the model of bodies unable to run, which the scene then reports.
    pub(super) fn occupied_at(&self, time: f64) -> BTreeMap<usize, f64> {
        self.stepped(self.model.entered, libm::fmaximum_num(time, 0.0))
            .ok()
            .flatten()
            .map_or_else(BTreeMap::new, |run| run.occupied)
    }

    /// Adds to `world` the bodies of modelled instance `source` as it is drawn in `state`, the
    /// liquid it holds poured as `tracks` pose it at the start, with the container it is, if any.
    fn rigged(
        &self,
        world: &mut World,
        source: usize,
        state: &str,
        tracks: &BTreeMap<Slot, Track>,
    ) -> Result<(Rig, Option<Mount>), BuildError> {
        let placed = &self.instances[source];
        let info = placed.asset.info();
        let mut mechanics: Mechanics = placed
            .spec
            .mechanics
            .clone()
            .expect("a source states mechanics");
        let absent = &placed.spec.released;
        let mut shapes = drawn_shapes(&placed.asset.render());
        shapes.retain(|shape| {
            shape.shows_in(state)
                && !shape
                    .part
                    .as_deref()
                    .is_some_and(|part| absent.iter().any(|gone| nested(info, part, gone)))
        });
        if let Some((vessel, part)) = &self.vessel(source) {
            let in_liquid = |shape: &DrawnShape| {
                shape
                    .part
                    .as_deref()
                    .is_some_and(|name| nested(info, name, LIQUID_PART))
            };
            let order = shapes
                .iter()
                .find(|shape| in_liquid(shape))
                .map_or(0, |shape| shape.order);
            shapes.retain(|shape| !in_liquid(shape));
            let slot = Slot::Part(source, LIQUID_PART.to_owned());
            let poured = vessel.within(&liquid_corners(part, &Self::slot_pose(tracks, &slot, 0.0)));
            shapes.push(DrawnShape {
                order,
                part: Some(LIQUID_PART.to_owned()),
                state: None,
                transform: Affine::default(),
                filled: true,
                stroke: 0.0,
                runs: vec![(poured, true)],
            });
            mechanics
                .parts
                .entry(LIQUID_PART.to_owned())
                .or_default()
                .density = Some(placed.spec.liquid.clone().unwrap_or_default().density);
        }
        let separate: BTreeSet<String> = self
            .model
            .cuts
            .iter()
            .filter(|cut| cut.source == source)
            .map(|cut| cut.part.clone())
            .collect();
        let piece: Option<Vec<Point>> = placed
            .spec
            .piece
            .as_ref()
            .map(|piece| piece.iter().map(|&[x, y]| Point::new(x, y)).collect());
        let rig = rig::rig(
            world,
            &Drawing {
                info,
                shapes: &shapes,
                mechanics: &mechanics,
                placement: placed.placement.affine(),
                separate: &separate,
                absent,
                instance: source,
                piece: piece.as_deref(),
            },
        )
        .map_err(|error| self.mechanics_error(source, error))?;
        let mount = self.wall(world, source, &rig);
        Ok((rig, mount))
    }

    /// Adds to `world` the container instance `source`, rigged as `rig`, is, its bodies the walls
    /// about its inside. Gives the mount of what it holds, `None` when it is no container.
    fn wall(&self, world: &mut World, source: usize, rig: &Rig) -> Option<Mount> {
        let info = self.instances[source].asset.info();
        let (inside, mouth) = (info.inside.as_ref()?, info.anchors.get("mouth")?);
        let mount = Mount::on(info, source, "inside", true)?;
        let outline = shape_outline(inside, info.view_box);
        let body = mount
            .part
            .as_ref()
            .map_or_else(|| rig.root(), |part| rig.carriers[part]);
        let drawn = world.bodies[body].drawn;
        let offset = |point: Point| {
            let placed = rig.drawing.apply(point);
            Point::new(placed.x - drawn.x, placed.y - drawn.y)
        };
        let (held, opening) = below_mouth(&outline, *mouth)?;
        let corners: Vec<Point> = held.iter().copied().map(offset).collect();
        for carrier in &mut world.bodies[rig.bodies.clone()] {
            let around: Vec<Point> = corners
                .iter()
                .map(|corner| {
                    Point::new(
                        corner.x + drawn.x - carrier.drawn.x,
                        corner.y + drawn.y - carrier.drawn.y,
                    )
                })
                .collect();
            carrier.hulls = carrier
                .hulls
                .iter()
                .flat_map(|hull| walls(hull, &around, opening))
                .collect();
        }
        let root = &mut world.bodies[rig.root()];
        if let Some(solid) = &mut root.solid {
            Rc::make_mut(solid).hollow(root.drawn, held);
        }
        world.containers.push(Container {
            body,
            corners,
            opening,
        });
        Some(mount)
    }

    /// Gives the bodies of modelled instance `source`, rigged as `rig`, that show the state
    /// `change` changes the masses, outlines and springs its drawing has in the new state.
    fn redraw(
        &self,
        world: &mut World,
        rig: &Rig,
        source: usize,
        change: &StateChange,
        tracks: &BTreeMap<Slot, Track>,
    ) -> Result<Redrawn, BuildError> {
        let mut drawn = World::default();
        let (restated, _) = self.rigged(&mut drawn, source, &change.state, tracks)?;
        // A part cut free as late as the change took the new state along.
        let changes = |body: &Body| {
            !body.retired
                && (body.instance == change.target
                    || self.model.cuts.iter().any(|cut| {
                        cut.piece == body.instance
                            && cut.source == change.target
                            && cut.time >= change.time - 1e-9
                    }))
        };
        let mut overloaded = restated.overloaded;
        overloaded.retain(|name| {
            let joint = &world.joints[rig.joints[name]];
            joint.active && changes(&world.bodies[joint.child])
        });
        for (index, joint) in rig.pins.clone().zip(&drawn.joints) {
            if changes(&world.bodies[world.joints[index].child]) {
                world.joints[index].respring(joint);
            }
        }
        let mut moved = Vec::new();
        for (index, body) in rig.bodies.clone().zip(drawn.bodies) {
            if changes(&world.bodies[index]) {
                moved.push((index, world.redraw(index, body)));
            }
        }
        Ok(Redrawn { moved, overloaded })
    }

    /// The poses of modelled instance `source` at the start and after each of `frames` frames,
    /// the turn of each in radians, `boundary` giving the time each frame starts.
    fn posed(
        &self,
        source: usize,
        tracks: &BTreeMap<Slot, Track>,
        (frames, boundary): (usize, &dyn Fn(usize) -> f64),
    ) -> Vec<(Affine, f64)> {
        let placed = &self.instances[source];
        let pivot = placed.placement.to_scene(placed.asset.info().pivot);
        (0..=frames)
            .map(|frame| {
                let pose = Self::slot_pose(tracks, &Slot::Root(source), boundary(frame));
                (pose.affine(pivot), pose.rotate.to_radians())
            })
            .collect()
    }

    /// The bodies of `sources` and the grains of `masses` as they lie at the start of the scene.
    fn starting(
        &self,
        (sources, masses): (&[usize], &[usize]),
        tracks: &BTreeMap<Slot, Track>,
        (frames, boundary): (usize, &dyn Fn(usize) -> f64),
    ) -> Result<Stepping<'a>, BuildError> {
        let mut world = World::default();
        let mut rigs: BTreeMap<usize, Rig> = BTreeMap::new();
        let mut containers: Vec<(usize, Mount)> = Vec::new();
        let mut pooled = Vec::new();
        let mut overloaded = Vec::new();
        for &source in sources {
            let placed = &self.instances[source];
            let (rig, mount) =
                self.rigged(&mut world, source, self.shown_state(source, 0.0), tracks)?;
            let posed = self.posed(source, tracks, (frames, boundary));
            let (affine, angle) = posed[0];
            for body in &mut world.bodies[rig.bodies.clone()] {
                body.placing = Placing {
                    position: affine.apply(body.drawn),
                    angle,
                };
            }
            key_bodies(&mut world, &rig, &posed);
            if let Some(bodies) = &placed.spec.bodies {
                pose_bodies(&mut world, &rig, bodies)
                    .map_err(|error| self.mechanics_error(source, error))?;
            }
            if let Some(mount) = mount {
                containers.push((source, mount));
                if self.vessel(source).is_some() {
                    pooled.push((
                        source,
                        world.containers.len() - 1,
                        rig.carriers[LIQUID_PART],
                    ));
                }
            }
            overloaded.extend(
                rig.overloaded
                    .iter()
                    .map(|joint| (source, joint.clone(), 0.0)),
            );
            rigs.insert(source, rig);
        }
        world.gusts.clone_from(&self.model.winds);
        let pulled: Vec<(usize, Point, usize)> = self
            .model
            .pulls
            .iter()
            .map(|pull| {
                let rig = &rigs[&pull.instance];
                let info = self.instances[pull.instance].asset.info();
                let drawn = info.anchors[&pull.point];
                let part = info
                    .parts
                    .iter()
                    .find(|part| part.anchors.contains(&pull.point))
                    .map(|part| part.name.clone());
                let body = rig.owner(&part, drawn);
                let (at, centre) = (rig.drawing.apply(drawn), world.bodies[body].drawn);
                let offset = Point::new(at.x - centre.x, at.y - centre.y);
                let spring = pull_spring(pull, rig, &world);
                (body, offset, world.add_pull(body, offset, spring, frames))
            })
            .collect();
        let seeded = self.seed_grains(&mut world, &containers, &rigs, masses)?;
        let mut shards = Shards::default();
        for (&owner, rig) in &rigs {
            let mechanics = self.instances[owner]
                .spec
                .mechanics
                .as_ref()
                .expect("a source states mechanics");
            for (key, region) in &rig.regions {
                if mechanics.fracture_of(key.as_deref()).is_some() {
                    for &body in &region.bodies {
                        shards.breakers.insert(body, (owner, key.clone()));
                    }
                }
            }
        }
        Ok(Stepping {
            frame: 0,
            containers,
            pooled,
            overloaded,
            destinations: vec![None; pulled.len()],
            pulled,
            seeded,
            snapshots: vec![(0.0, placings(&world))],
            grain_snapshots: vec![grain_places(&world)],
            shards,
            struck: 0,
            cut: 0,
            restated: 0,
            dropped: 0,
            showing: sources.iter().map(|&index| (index, index)).collect(),
            history: History::new(&world),
            crossings: Vec::new(),
            inside_before: BTreeMap::new(),
            passes: Passes::new(&world),
            flowing: None,
            world,
            rigs,
        })
    }

    /// The bodies of every modelled instance and the grains of every mass among the first
    /// `entry` with the liquids of the containers, as the steps applied so far move them,
    /// stepped together from the start, or from where the last run was kept, to `until`. Absent
    /// when the scene has none of them.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass from the steps' events to the stepped world"
    )]
    pub(super) fn stepped(&self, entry: usize, until: f64) -> Result<Option<Run<'a>>, BuildError> {
        let sources: Vec<usize> = (0..entry).filter(|&index| self.modelled(index)).collect();
        let masses: Vec<usize> = (0..entry).filter(|&index| self.mass(index)).collect();
        let vessels = (0..self.instances.len()).any(|index| self.container(index).is_some());
        if sources.is_empty() && masses.is_empty() && !vessels {
            return Ok(None);
        }
        self.check_model(&sources)?;
        self.check_masses(&masses)?;
        self.check_grinding(&sources, &masses)?;
        let mut drops = self.model.drops.clone();
        for &source in &sources {
            if self.starts_free(source)
                && !drops
                    .iter()
                    .any(|&(target, time)| target == source && time <= 0.0)
            {
                drops.push((source, 0.0));
            }
        }
        let tracks = self.slot_tracks();
        let duration = until;
        let mut frames = 0;
        while real(frames) * World::FRAME < duration - 1e-9 {
            frames += 1;
        }
        let boundary = |frame: usize| libm::fminimum_num(real(frame) * World::FRAME, duration);
        let mut fragments: Vec<&Cue> = self.model.cues.iter().collect();
        fragments.sort_by(|first, second| first.time.total_cmp(&second.time));
        let mut cuts: Vec<&Cut> = self.model.cuts.iter().collect();
        cuts.sort_by(|first, second| first.time.total_cmp(&second.time));
        drops.sort_by(|first, second| first.1.total_cmp(&second.1));
        // Each change of state after the start of an instance the world moves, with the source of
        // its bodies.
        let mut changes: Vec<(usize, &StateChange)> = self
            .states
            .iter()
            .filter_map(|change| {
                if sources.contains(&change.target) {
                    return (change.time > 1e-9).then_some((change.target, change));
                }
                let cut = cuts.iter().find(|cut| cut.piece == change.target)?;
                Some((cut.source, change))
            })
            .collect();
        changes.sort_by(|(_, first), (_, second)| first.time.total_cmp(&second.time));
        let track_pose = |slot: &Slot, time: f64| Self::slot_pose(&tracks, slot, time);
        let moving: Vec<super::Container<'_>> = self
            .moving_containers(&track_pose, &|index| {
                sources
                    .iter()
                    .any(|&source| self.carries(&Slot::Root(source), index))
            })
            .into_iter()
            .map(|(container, _)| container)
            .collect();
        let moved: Vec<usize> = moving.iter().map(|container| container.index).collect();
        // Neither a pull nor a change of state can be taken up midway, as both move the keys of
        // the bodies they act on.
        let whole = changes.is_empty() && self.model.pulls.is_empty();
        let keep_at = (whole && until < self.duration - 1e-9)
            .then(|| frames.checked_sub(KEPT_SHORT))
            .flatten()
            .filter(|&frame| frame > 0);
        let kept = self.kept.borrow_mut().take().filter(|kept| {
            kept.entry == entry
                && kept.moving == moved
                && kept.stepping.frame + KEPT_SHORT <= frames
        });
        let stepping = if let Some(Kept { mut stepping, .. }) = kept {
            for source in &sources {
                let posed = self.posed(*source, &tracks, (frames, &boundary));
                key_bodies(&mut stepping.world, &stepping.rigs[source], &posed);
            }
            stepping
        } else {
            self.starting((&sources, &masses), &tracks, (frames, &boundary))?
        };
        let Stepping {
            frame: from,
            mut world,
            mut rigs,
            containers,
            pooled,
            mut overloaded,
            mut pulled,
            mut destinations,
            mut seeded,
            mut snapshots,
            mut grain_snapshots,
            mut shards,
            mut struck,
            mut cut,
            mut restated,
            mut dropped,
            mut showing,
            history,
            mut crossings,
            mut inside_before,
            mut passes,
            flowing,
        } = stepping;
        let live = self.live_slots(&sources, &rigs, &drops);
        let history = RefCell::new(history);
        let pose = |slot: &Slot, time: f64| {
            let posed = Self::slot_pose(&tracks, slot, time);
            live.get(slot)
                .map_or(posed, |live| live.pose(&history.borrow(), time, posed))
        };
        let pooled_in = |index: usize| pooled.iter().any(|&(source, ..)| source == index);
        let vessels = self.vessels(&moving, &pose);
        let sloshed = self.sloshed(&moving, &vessels);
        let holders: Vec<Holder> = pooled
            .iter()
            .filter_map(|&(source, container, carrier)| {
                let liquid = moving.iter().position(|vessel| vessel.index == source)?;
                Some(Holder {
                    liquid,
                    container,
                    carrier,
                    masses: super::uptake_masses(&self.instances, source)
                        .expect("the scene checks the masses a liquid takes up"),
                })
            })
            .collect();
        let keys = self.sample_times(LIQUID_READS_PER_SECOND);
        let (mut flow, mut liquid_states) = flowing.unwrap_or_else(|| {
            let states = (0..sloshed.len())
                .map(|_| Vec::with_capacity(keys.len()))
                .collect();
            (Flow::new(&sloshed, 0.0, keys.len()), states)
        });
        let record = |flow: &mut Flow, liquid_states: &mut [Vec<Moment>], at: f64| {
            flow.record(&sloshed, at);
            for (index, states) in liquid_states.iter_mut().enumerate() {
                states.push(flow.state(&sloshed, index, at));
            }
        };
        let mut key = liquid_states.first().map_or(0, Vec::len);
        for frame in from..frames {
            if keep_at == Some(frame) {
                self.kept.replace(Some(Kept {
                    until,
                    entry,
                    moving: moved.clone(),
                    stepping: Stepping {
                        frame,
                        world: world.clone(),
                        rigs: rigs.clone(),
                        containers: containers.clone(),
                        pooled: pooled.clone(),
                        overloaded: overloaded.clone(),
                        pulled: pulled.clone(),
                        destinations: destinations.clone(),
                        seeded: seeded.clone(),
                        snapshots: snapshots.clone(),
                        grain_snapshots: grain_snapshots.clone(),
                        shards: shards.clone(),
                        struck,
                        cut,
                        restated,
                        dropped,
                        showing: showing.clone(),
                        history: history.borrow().clone(),
                        crossings: crossings.clone(),
                        inside_before: inside_before.clone(),
                        passes: passes.clone(),
                        flowing: Some((flow.clone(), liquid_states.clone())),
                    },
                }));
            }
            let time = boundary(frame);
            while let Some(next) = cuts.get(cut).filter(|next| next.time <= time + 1e-9) {
                let rig = &rigs[&next.source];
                let info = self.instances[next.source].asset.info();
                world.joints[rig.joints[&next.part]].active = false;
                for (key, region) in &rig.regions {
                    if key
                        .as_deref()
                        .is_some_and(|name| nested(info, name, &next.part))
                    {
                        for &body in &region.bodies {
                            if world.bodies[body].retired {
                                return Err(self.mechanics_error(
                                    next.source,
                                    MechanicsError::ReleasedBroken(next.part.clone()),
                                ));
                            }
                            world.bodies[body].group = next.piece;
                            world.bodies[body].instance = next.piece;
                            if let Some(breaker) = shards.breakers.get_mut(&body) {
                                *breaker =
                                    (next.piece, key.clone().filter(|name| *name != next.part));
                            }
                        }
                    }
                }
                showing.insert(next.piece, next.piece);
                world.exclude_overlapping(&[next.piece]);
                cut += 1;
            }
            while let Some(&(source, change)) = changes
                .get(restated)
                .filter(|(_, next)| next.time <= time + 1e-9)
            {
                let rig = &rigs[&source];
                let redrawn = self.redraw(&mut world, rig, source, change, &tracks)?;
                overloaded.extend(
                    redrawn
                        .overloaded
                        .into_iter()
                        .map(|joint| (change.target, joint, change.time)),
                );
                for (body, offset) in redrawn.moved {
                    for placings in snapshots
                        .iter_mut()
                        .map(|(_, placings)| placings)
                        .chain(crossings.iter_mut().map(|crossing| &mut crossing.placings))
                    {
                        placings[body] = placings[body].about(offset);
                    }
                    history.borrow_mut().recentre(body, offset);
                    for (_, held, _) in pulled.iter_mut().filter(|(on, _, _)| *on == body) {
                        *held = Point::new(held.x - offset.x, held.y - offset.y);
                    }
                }
                for (pull, &(_, _, joint)) in self.model.pulls.iter().zip(&pulled) {
                    if pull.instance == source {
                        let (stiffness, damping) = pull_spring(pull, rig, &world);
                        let joint = &mut world.joints[joint];
                        joint.linear_compliance = 1.0 / stiffness;
                        joint.linear_damping = damping;
                    }
                }
                restated += 1;
            }
            while let Some(&(target, _)) = drops.get(dropped).filter(|next| next.1 <= time + 1e-9) {
                let rig = &rigs[&target];
                match rig.anchor {
                    Some(anchor) => {
                        for joint in &mut world.joints {
                            if joint.parent == anchor {
                                joint.active = false;
                            }
                        }
                    }
                    None => world.bodies[rig.root()].keyed = None,
                }
                dropped += 1;
            }
            for (index, pull) in self.model.pulls.iter().enumerate() {
                let (body, offset, joint) = pulled[index];
                if destinations[index].is_none() && pull.start <= time + 1e-9 {
                    let carried = self.model.pulls[..index]
                        .iter()
                        .zip(&destinations)
                        .find(|(other, _)| {
                            other.instance == pull.instance
                                && other.point == pull.point
                                && (other.end - pull.start).abs() <= 1e-9
                        })
                        .and_then(|(_, place)| *place);
                    let from = carried.unwrap_or_else(|| world.bodies[body].placing.apply(offset));
                    let to = match pull.place {
                        Place::To(to) => to,
                        Place::By(by) => Point::new(from.x + by.x, from.y + by.y),
                    };
                    destinations[index] = Some(to);
                    let lapse = pull.end - pull.start;
                    let keyed: Vec<Placing> = (0..=frames)
                        .map(|frame| {
                            let progress = ((boundary(frame) - pull.start) / lapse).clamp(0.0, 1.0);
                            let eased = pull.easing.apply(progress);
                            Placing {
                                position: Point::new(
                                    from.x + (to.x - from.x) * eased,
                                    from.y + (to.y - from.y) * eased,
                                ),
                                angle: 0.0,
                            }
                        })
                        .collect();
                    let anchor = world.joints[joint].parent;
                    world.bodies[anchor].placing = keyed[frame];
                    world.bodies[anchor].keyed = Some(keyed.into());
                }
                world.joints[joint].active = destinations[index].is_some()
                    && time + 1e-9 < pull.end
                    && !world.bodies[body].retired;
            }
            let mut shot = None;
            while let Some(next) = fragments
                .get(struck)
                .filter(|next| next.time <= time + 1e-9)
            {
                let fail = |message: &str| {
                    self.step_error(
                        next.step,
                        FRAGMENT,
                        format!("`{}` {message}", self.instances[next.target].spec.id),
                    )
                };
                let (rigged, part) = self
                    .model
                    .cuts
                    .iter()
                    .find(|cut| cut.piece == next.target)
                    .map_or((next.target, next.part.clone()), |cut| {
                        (
                            cut.source,
                            next.part.clone().or_else(|| Some(cut.part.clone())),
                        )
                    });
                let rig = &rigs[&rigged];
                let body = rig
                    .regions
                    .get(&part)
                    .map(|region| region.bodies[0])
                    .filter(|body| shards.breakers.contains_key(body))
                    .ok_or_else(|| fail("has broken before the step"))?;
                let impact = next.at.map_or_else(Point::default, |at| {
                    let placed = rig.drawing.apply(at);
                    let drawn = world.bodies[body].drawn;
                    Point::new(placed.x - drawn.x, placed.y - drawn.y)
                });
                let blown = self
                    .struck(&world, &shards, &seeded, body, impact, next.energy)
                    .ok_or_else(|| fail("takes more energy to break"))?;
                let pieces = self.strike(
                    &mut world,
                    &mut rigs,
                    &mut shards,
                    &mut seeded,
                    (body, blown),
                    time,
                )?;
                backfill(&mut grain_snapshots, &world);
                showing.extend(pieces.into_iter().map(|piece| (piece, piece)));
                shot = Some((placings(&world), grain_places(&world)));
                struck += 1;
            }
            if frame == 0 {
                world.contain();
                crossings.extend(Crossing::since(
                    &world,
                    &shards.broke,
                    &mut inside_before,
                    time,
                ));
            }
            let (mut presses, mut stirred) = (Vec::new(), Vec::new());
            for &Holder {
                liquid: position,
                container,
                carrier,
                ..
            } in &holders
            {
                let hulls = world
                    .bodies
                    .iter()
                    .enumerate()
                    .filter(|(_, body)| body.contained == Some(container))
                    .flat_map(|(index, body)| {
                        body.placed_hulls()
                            .into_iter()
                            .map(move |hull| (index, hull))
                    });
                let grains = world
                    .granular
                    .grains
                    .iter()
                    .enumerate()
                    .filter(|(_, grain)| grain.contained == Some(container) && grain.present(time))
                    .map(|(index, grain)| (index, grain.position, grain.radius));
                if let Some((region, lift, along)) = flow.sink(&sloshed, position, hulls, grains) {
                    let placing = world.bodies[carrier].placing;
                    let local = |point: Point| {
                        turned(
                            Point::new(point.x - placing.position.x, point.y - placing.position.y),
                            -placing.angle,
                        )
                    };
                    presses.push(Press {
                        container,
                        carrier,
                        region: region.into_iter().map(local).collect(),
                        lift: turned(lift, -placing.angle),
                        drag: sloshed[position].liquid.drag,
                        along,
                        impulses: Vec::new(),
                    });
                    stirred.push(position);
                }
            }
            if frame == 0 {
                record(&mut flow, &mut liquid_states, keys[0]);
                key = 1;
            }
            let end = boundary(frame + 1);
            let mut saved = (!shards.breakers.is_empty()).then(|| world.clone());
            world.frame(time, end - time, frame, &mut presses);
            while let Some(before) = saved.take() {
                let mut settled: BTreeMap<(usize, usize), (usize, Blow, f64)> = BTreeMap::new();
                let mut breaks: Vec<(usize, Struck)> = Vec::new();
                for (&body, blow) in &world.blows {
                    let pair = (body.min(blow.other), body.max(blow.other));
                    let spent = settled.get(&pair).map_or(0.0, |(.., spent)| *spent);
                    let Some(blown) =
                        self.struck(&world, &shards, &seeded, body, blow.at, blow.energy - spent)
                    else {
                        continue;
                    };
                    settled.entry(pair).or_insert((body, *blow, 0.0)).2 += blown.consumed();
                    breaks.push((body, blown));
                }
                if breaks.is_empty() {
                    break;
                }
                world = before;
                for press in &mut presses {
                    press.impulses.clear();
                }
                for (body, blow, consumed) in settled.values() {
                    world.absorb(*body, blow, *consumed);
                }
                for broken in breaks {
                    let pieces = self.strike(
                        &mut world,
                        &mut rigs,
                        &mut shards,
                        &mut seeded,
                        broken,
                        time,
                    )?;
                    showing.extend(pieces.into_iter().map(|piece| (piece, piece)));
                }
                backfill(&mut grain_snapshots, &world);
                shot = Some((placings(&world), grain_places(&world)));
                saved = Some(world.clone());
                world.frame(time, end - time, frame, &mut presses);
            }
            if let Some((shot, grains)) = shot {
                match (snapshots.last_mut(), grain_snapshots.last_mut()) {
                    (Some(last), Some(last_grains)) if (last.0 - time).abs() < 1e-12 => {
                        last.1 = shot;
                        *last_grains = grains;
                    }
                    _ => {
                        snapshots.push((time, shot));
                        grain_snapshots.push(grains);
                    }
                }
            }
            crossings.extend(Crossing::since(
                &world,
                &shards.broke,
                &mut inside_before,
                end,
            ));
            passes.note(&world, end);
            history.borrow_mut().push(end, &world);
            let length = end - time;
            let stirs: Vec<(usize, Vec<Push>)> = stirred
                .into_iter()
                .zip(presses)
                .map(|(position, press)| {
                    let pushes = press
                        .impulses
                        .into_iter()
                        .map(|(at, impulse, width)| Push {
                            at,
                            force: Point::new(impulse.x / length, impulse.y / length),
                            width,
                            plunge: 0.0,
                            lasting: true,
                        })
                        .collect();
                    (position, pushes)
                })
                .collect();
            while flow.time() < end - 1e-9 {
                for (position, pushes) in &stirs {
                    flow.stir(*position, pushes.iter().copied());
                }
                let until = libm::fminimum_num(keys.get(key).copied().unwrap_or(end), end);
                let step = until - flow.time();
                flow.pour(&sloshed, step);
                flow.fall(&sloshed, step, self.view_box);
                if flow.time() >= end - 1e-9 && !world.granular.grains.is_empty() {
                    for holder in &holders {
                        if holder.masses.is_empty() {
                            continue;
                        }
                        let position = holder.liquid;
                        flow.sink(
                            &sloshed,
                            position,
                            world
                                .bodies
                                .iter()
                                .enumerate()
                                .filter(|(_, body)| body.contained == Some(holder.container))
                                .flat_map(|(index, body)| {
                                    body.placed_hulls()
                                        .into_iter()
                                        .map(move |hull| (index, hull))
                                }),
                            world
                                .granular
                                .grains
                                .iter()
                                .enumerate()
                                .filter(|(_, grain)| {
                                    grain.contained == Some(holder.container) && grain.present(end)
                                })
                                .map(|(index, grain)| (index, grain.position, grain.radius)),
                        );
                        for &(solid, mass) in &holder.masses {
                            let uptake = sloshed[position].liquid.carries[solid]
                                .takes_up
                                .as_ref()
                                .expect("a solid with an uptake mass states its uptake");
                            let moving = world.moving_in(holder.container, uptake.stirring);
                            let Some((covering, down)) =
                                flow.uptake(&sloshed, position, uptake, &moving)
                            else {
                                continue;
                            };
                            let absorption = Absorption {
                                container: holder.container,
                                mass,
                                seconds: uptake
                                    .seconds
                                    .expect("a checked uptake states its seconds"),
                                covering,
                                down,
                            };
                            world.take_up(end, length, &absorption, |area| {
                                flow.take_in(&sloshed, (position, solid), area)
                            });
                        }
                    }
                }
                while let Some(&at) = keys.get(key).filter(|&&at| at <= flow.time() + 1e-9) {
                    record(&mut flow, &mut liquid_states, at);
                    key += 1;
                }
            }
            for (landed, at, impulse) in flow.struck() {
                match landed {
                    Landing::Body(index) => {
                        let body = &mut world.bodies[index];
                        let offset = Point::new(
                            at.x - body.placing.position.x,
                            at.y - body.placing.position.y,
                        );
                        body.kick(offset, impulse);
                    }
                    Landing::Grain(index) => world.granular.grains[index].kick(impulse),
                }
            }
            if (frame + 1) % FRAMES_PER_KEY == 0 || frame + 1 == frames {
                snapshots.push((end, placings(&world)));
                grain_snapshots.push(grain_places(&world));
            }
        }
        for &at in &keys[key..] {
            record(&mut flow, &mut liquid_states, at);
        }
        let occupied = moving
            .iter()
            .enumerate()
            .map(|(position, vessel)| (vessel.index, flow.occupied(&sloshed, position)))
            .collect();
        let posed = live
            .iter()
            .map(|(slot, live)| {
                let keyed = track_pose(slot, duration);
                (slot.clone(), live.pose(&history.borrow(), duration, keyed))
            })
            .collect();
        let sloshings = flow.finish(&sloshed);
        let liquids = moving
            .iter()
            .zip(sloshings)
            .zip(liquid_states)
            .map(|((vessel, sloshing), states)| {
                let modelled = Modelled {
                    times: keys.clone(),
                    sloshing,
                    states,
                    held: pooled_in(vessel.index),
                };
                (vessel.index, modelled)
            })
            .collect();
        Ok(Some(Run {
            sources,
            world,
            rigs,
            containers,
            seeded,
            snapshots,
            grain_snapshots,
            shards,
            crossings,
            passes: passes.finish(),
            showing,
            overloaded,
            liquids,
            occupied,
            posed,
        }))
    }

    /// Writes how `run` moves the bodies of the first `entry` instances, grains and liquids into the channels of their
    /// instances, the copies inside containers bodies fall into, the outlines of what bends and
    /// the elements of each grain, and warns of the joints that cannot hold what is drawn on
    /// them and of the bodies still moving at the end.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass from the stepped world to the written keys"
    )]
    fn write_run(&mut self, run: Run<'a>, entry: usize) {
        let duration = self.duration;
        let Run {
            sources,
            world,
            rigs,
            containers,
            seeded,
            snapshots,
            grain_snapshots,
            shards,
            crossings,
            mut showing,
            overloaded,
            passes,
            liquids,
            ..
        } = run;
        for &source in &sources {
            if self.starts_free(source) {
                self.model.drops.push((source, 0.0));
            }
        }
        for (source, joint, time) in overloaded {
            let location = self.location(Some(&self.instances[source].spec.id), Some((time, time)));
            self.diagnose(
                DiagnosticCode::Overloaded,
                Severity::Warning,
                format!("joint `{joint}` cannot hold what is drawn on it and starts yielding"),
                location,
            );
        }
        for ((first, second), span) in passes {
            let location = self.location(Some(&self.instances[first].spec.id), Some(span));
            self.diagnose(
                DiagnosticCode::PassingThrough,
                Severity::Warning,
                format!(
                    "passes through `{}` as both follow their keys",
                    self.instances[second].spec.id
                ),
                location,
            );
        }
        self.model.liquids.extend(liquids);
        let tracks = self.slot_tracks();
        self.write_grains(&world, &rigs, seeded, &snapshots, &grain_snapshots);

        let mut shown: BTreeMap<usize, Shown> = BTreeMap::new();
        for &source in &sources {
            let rig = &rigs[&source];
            let free = self.model.drops.iter().any(|(target, _)| *target == source);
            shown.insert(
                source,
                Shown {
                    rig: source,
                    regions: rig
                        .regions
                        .keys()
                        .map(|key| (key.clone(), key.clone()))
                        .collect(),
                    holder: None,
                    keyed: rig.anchor.is_none() && !free,
                    free,
                    cut: self
                        .model
                        .cuts
                        .iter()
                        .filter(|cut| cut.source == source)
                        .map(|cut| (cut.part.clone(), cut.time))
                        .collect(),
                },
            );
        }
        for cut in &self.model.cuts {
            let info = self.instances[cut.source].asset.info();
            let regions = rigs[&cut.source]
                .regions
                .keys()
                .filter_map(|key| {
                    let name = key.as_deref()?;
                    nested(info, name, &cut.part)
                        .then(|| ((name != cut.part).then(|| name.to_owned()), key.clone()))
                })
                .collect();
            shown.insert(
                cut.piece,
                Shown {
                    rig: cut.source,
                    regions,
                    holder: None,
                    keyed: false,
                    free: true,
                    cut: BTreeMap::new(),
                },
            );
        }
        let base = self.instances.len();
        for (offset, made) in shards.made.into_iter().enumerate() {
            let index = base + offset;
            shown.insert(
                index,
                Shown {
                    rig: index,
                    regions: rigs[&index]
                        .regions
                        .keys()
                        .map(|key| (key.clone(), key.clone()))
                        .collect(),
                    holder: None,
                    keyed: false,
                    free: true,
                    cut: BTreeMap::new(),
                },
            );
            self.assets_used.insert(made.drawing.name.clone());
            self.instances.push(Placed {
                key: made.spec.id.clone(),
                spec: made.spec,
                drawing: made.drawing,
                asset: made.asset,
                placement: made.placement,
                mount: None,
                from: None,
            });
            self.swap(index, made.time, true);
        }
        let mut broken_at: BTreeMap<usize, f64> = BTreeMap::new();
        for broke in shards.broke {
            match broke.part {
                Some(part) => {
                    self.channels.push((
                        Slot::Part(broke.owner, part.clone()),
                        swap_channel(broke.time, false),
                    ));
                    self.released.push((broke.owner, part.clone(), broke.time));
                    shown
                        .get_mut(&broke.owner)
                        .expect("a part breaks off an instance shown")
                        .cut
                        .insert(part, broke.time);
                }
                None => {
                    broken_at.insert(broke.owner, broke.time);
                }
            }
        }
        let crossed = crossings.iter().flat_map(|crossing| {
            crossing
                .moved
                .iter()
                .map(|&(group, container)| (group, container, crossing.time, &crossing.placings))
        });
        for (group, container, time, placings) in crossed {
            let item = showing[&group];
            let item_shown = shown[&item].clone();
            let rig = &rigs[&item_shown.rig];
            let root = rig.regions[&item_shown.regions[&None]].bodies[0];
            let body = carried(world.bodies[root].drawn, placings[root], rig.drawing);
            let holder = container.map(|container| {
                let (owner, mount) = &containers[container];
                let holder_body = world.containers[container].body;
                let mount = Mount {
                    parent: *owner,
                    part: mount.part.clone(),
                    anchor: mount.anchor,
                    contained: true,
                };
                let frame = carried(
                    world.bodies[holder_body].drawn,
                    placings[holder_body],
                    rigs[owner].drawing,
                );
                (mount, (*owner, holder_body), frame)
            });
            let inverse = holder.as_ref().map_or(Affine::default(), |(_, _, frame)| {
                frame.inverse().unwrap_or_default()
            });
            let relative = Frame {
                affine: inverse.then(&body),
                ..Frame::SCENE
            };
            let (placement, root_pose) = free_pose(&relative, self.instances[item].asset.info());
            let anchor = holder
                .as_ref()
                .map_or(Point::default(), |(mount, _, _)| mount.anchor);
            let spec = InstanceSpec {
                at: [placement.at.x - anchor.x, placement.at.y - anchor.y].into(),
                scale: placement.scale,
                attach: None,
                inside: holder
                    .as_ref()
                    .map(|(mount, _, _)| self.instances[mount.parent].spec.id.clone()),
                ..self.instances[item].spec.clone()
            };
            let (mount, holder) = holder.map(|(mount, holder, _)| (mount, holder)).unzip();
            let copy = self.copy(item, spec, placement, mount, &root_pose, time);
            self.swap(item, time, false);
            self.swap(copy, time, true);
            self.copy_attachments(item, copy, &|part| Some(part.map(str::to_owned)), time);
            let copies = self.instances.iter().enumerate().skip(copy);
            for (index, source) in
                copies.filter_map(|(index, placed)| Some((index, placed.from?.0)))
            {
                for change in &mut self.states {
                    if change.target == source && change.time > time {
                        change.target = index;
                    }
                }
            }
            showing.insert(group, copy);
            shown.insert(
                copy,
                Shown {
                    holder,
                    keyed: false,
                    ..item_shown
                },
            );
        }
        for copy in 0..self.instances.len() {
            let Some((source, _)) = self.instances[copy].from else {
                continue;
            };
            if self.model.liquids.contains_key(&copy) {
                continue;
            }
            let Some(modelled) = self.model.liquids.get_mut(&source) else {
                continue;
            };
            let mut copied = modelled.clone();
            copied.sloshing.spilled = None;
            copied.sloshing.short = None;
            modelled.sloshing.end = None;
            modelled.sloshing.falling = false;
            self.model.liquids.insert(copy, copied);
        }
        for (group, time) in broken_at {
            self.swap(showing[&group], time, false);
        }

        for (&index, view) in &shown {
            let rig = &rigs[&view.rig];
            let map = |body: usize, placings: &[Placing]| {
                carried(world.bodies[body].drawn, placings[body], rig.drawing)
            };
            let holder = |placings: &[Placing]| {
                view.holder.map_or(Affine::default(), |(owner, body)| {
                    carried(
                        world.bodies[body].drawn,
                        placings[body],
                        rigs[&owner].drawing,
                    )
                })
            };
            let placed = &self.instances[index];
            let info = placed.asset.info();
            let placement = placed.placement.affine();
            let Some(unplaced) = placement.inverse() else {
                continue;
            };
            let root = rig.regions[&view.regions[&None]].bodies[0];
            let snapshots: Vec<&(f64, Vec<Placing>)> = snapshots
                .iter()
                .filter(|(_, placings)| placings.len() > root)
                .collect();
            let times: Vec<f64> = snapshots.iter().map(|(time, _)| *time).collect();
            let cut_at = |name: &str| {
                view.cut
                    .iter()
                    .filter(|(part, _)| nested(info, name, part))
                    .map(|(_, time)| *time)
                    .reduce(libm::fminimum_num)
            };
            let after_cut = |cut: Option<f64>, time: f64| cut.is_some_and(|cut| time > cut + 1e-9);
            let mut written: Vec<(Slot, Channel)> = Vec::new();
            if !view.keyed {
                let pivot = placement.apply(info.pivot);
                let poses: Vec<(Point, f64)> = snapshots
                    .iter()
                    .map(|(_, placings)| {
                        let parent = holder(placings).inverse().unwrap_or_default();
                        decomposed(parent.then(&map(root, placings)).then(&unplaced), pivot)
                    })
                    .collect();
                written.extend(
                    pose_channels(
                        &times,
                        &poses,
                        Self::slot_pose(&tracks, &Slot::Root(index), 0.0).rotate,
                    )
                    .into_iter()
                    .map(|channel| (Slot::Root(index), channel)),
                );
            }
            for part in &info.parts {
                if placed
                    .spec
                    .released
                    .iter()
                    .any(|gone| nested(info, &part.name, gone))
                {
                    continue;
                }
                let Some(&carrier) = rig.carriers.get(&part.name) else {
                    continue;
                };
                let parent = part
                    .within
                    .as_ref()
                    .map_or(root, |within| rig.carriers[within]);
                if carrier == parent {
                    continue;
                }
                let cut = cut_at(&part.name);
                let poses: Vec<(Point, f64)> = snapshots
                    .iter()
                    .map(|(time, placings)| {
                        if after_cut(cut, *time) {
                            return (Point::default(), 0.0);
                        }
                        let parent = map(parent, placings).inverse().unwrap_or_default();
                        decomposed(parent.then(&map(carrier, placings)), part.pivot)
                    })
                    .collect();
                let still = poses.iter().all(|(offset, rotate)| {
                    offset.x.abs() < KEY_TOLERANCE
                        && offset.y.abs() < KEY_TOLERANCE
                        && rotate.abs() < KEY_TOLERANCE
                });
                if !still {
                    let (_, placings) = &snapshots[0];
                    let start = (placings[carrier].angle - placings[parent].angle).to_degrees();
                    written.extend(
                        pose_channels(&times, &poses, start)
                            .into_iter()
                            .map(|channel| (Slot::Part(index, part.name.clone()), channel)),
                    );
                }
            }
            let keyed = view.keyed;
            let poured = self.vessel(index).is_some();
            self.channels.retain(|(slot, channel)| {
                let ours = match slot {
                    Slot::Root(owner) => *owner == index && !keyed,
                    Slot::Part(owner, name) => *owner == index && !(poured && name == LIQUID_PART),
                    Slot::Overlay(_) => false,
                };
                !(ours && transforms(channel.prop))
            });
            self.channels.extend(written);

            let mut bends = Vec::new();
            let shapes = if view.regions.values().any(|key| {
                let region = &rig.regions[key];
                region.spine.is_some() && region.bodies.len() >= 2
            }) {
                drawn_shapes(&placed.asset.render())
            } else {
                Vec::new()
            };
            for shape in shapes {
                if !self
                    .states_through(index)
                    .any(|(_, state)| shape.shows_in(state))
                {
                    continue;
                }
                let Some(region) = view.regions.get(&shape.part).map(|key| &rig.regions[key])
                else {
                    continue;
                };
                let (Some(spine), Some(unshaped)) = (&region.spine, shape.transform.inverse())
                else {
                    continue;
                };
                if region.bodies.len() < 2 {
                    continue;
                }
                let longest =
                    spine.step() / 4.0 / libm::fmaximum_num(shape.transform.stretch(), 1e-9);
                let runs: Vec<(Vec<Point>, bool)> = shape
                    .runs
                    .iter()
                    .map(|(run, closed)| (densified(run, *closed, longest), *closed))
                    .collect();
                let holder = region.base.map(|joint| world.joints[joint].parent);
                let drawn = spine.bent(|_| rig.drawing, holder.map(|_| rig.drawing));
                let corners: Vec<_> = runs
                    .iter()
                    .flat_map(|(run, _)| run.iter())
                    .map(|corner| {
                        let point = shape.transform.apply(*corner);
                        let arc = spine.arc(point);
                        let (centre, heading) = drawn.frame(arc);
                        let placed = rig.drawing.apply(point);
                        let offset = turned(
                            Point::new(placed.x - centre.x, placed.y - centre.y),
                            -heading,
                        );
                        (*corner, arc, offset)
                    })
                    .collect();
                let cut = shape.part.as_deref().and_then(cut_at);
                let outlines = snapshots.iter().map(|(time, placings)| {
                    if after_cut(cut, *time) {
                        return Outline {
                            time: *time,
                            corners: corners.iter().map(|(drawn, ..)| *drawn).collect(),
                        };
                    }
                    let bent = spine.bent(
                        |segment| map(region.bodies[segment], placings),
                        holder.map(|body| map(body, placings)),
                    );
                    let local = map(region.bodies[0], placings)
                        .inverse()
                        .unwrap_or_default();
                    Outline {
                        time: *time,
                        corners: corners
                            .iter()
                            .map(|(_, arc, offset)| {
                                let (centre, heading) = bent.frame(*arc);
                                let across = turned(*offset, heading);
                                let scene = Point::new(centre.x + across.x, centre.y + across.y);
                                unshaped.apply(local.apply(scene))
                            })
                            .collect(),
                    }
                });
                bends.push(Bend {
                    order: shape.order,
                    outlines: thinned(outlines, OUTLINE_TOLERANCE),
                    contours: runs
                        .iter()
                        .map(|(run, closed)| Contour {
                            corners: run.len(),
                            closed: *closed,
                        })
                        .collect(),
                });
            }
            if !bends.is_empty() {
                self.model.bends.insert(index, bends);
            }

            let mut joints = BTreeMap::new();
            for (own, key) in &view.regions {
                if own.as_deref().and_then(cut_at).is_some() {
                    continue;
                }
                let region = &rig.regions[key];
                let state = |joint: usize| {
                    let joint = &world.joints[joint];
                    JointState {
                        angle: joint.angle(&world.bodies).to_degrees(),
                        speed: joint.speed(&world.bodies).to_degrees(),
                        set: joint.set.to_degrees(),
                    }
                };
                if let (Some(name), Some(base)) = (own, region.base) {
                    joints.insert(name.clone(), state(base));
                }
                for segment in 1..region.bodies.len() {
                    let rig_name = format!("{}:{segment}", key.as_deref().unwrap_or_default());
                    let joint = rig.joints[&rig_name];
                    joints.insert(
                        format!("{}:{segment}", own.as_deref().unwrap_or_default()),
                        state(joint),
                    );
                }
            }
            let root_body = &world.bodies[root];
            let hold = rig
                .anchor
                .filter(|_| index == view.rig && !view.free)
                .and_then(|anchor| {
                    world
                        .joints
                        .iter()
                        .find(|joint| joint.parent == anchor && joint.active)
                });
            let (offset, turn) = hold.map_or(([0.0; 2], 0.0), |joint| {
                let pin = world.bodies[joint.child].placing.apply(joint.child_anchor);
                let keyed = world.bodies[joint.parent]
                    .placing
                    .apply(joint.parent_anchor);
                (
                    [pin.x - keyed.x, pin.y - keyed.y],
                    joint.angle(&world.bodies).to_degrees(),
                )
            });
            let moving = !view.keyed;
            let end = Bodies {
                joints,
                velocity: if moving {
                    [root_body.velocity.x, root_body.velocity.y]
                } else {
                    [0.0; 2]
                },
                spin: if moving {
                    root_body.spin.to_degrees()
                } else {
                    0.0
                },
                offset,
                turn,
                free: view.free,
            };
            let start = placed
                .spec
                .bodies
                .clone()
                .filter(|_| index < entry)
                .map(|mut bodies| {
                    if view.keyed {
                        bodies.velocity = [0.0; 2];
                        bodies.spin = 0.0;
                    }
                    bodies
                });
            self.model.states.insert(index, (start, Some(end)));
            let settling = match &snapshots[snapshots.len().saturating_sub(2)..] {
                [(before, earlier), (after, later)] if after > before => {
                    let lapse = after - before;
                    view.regions
                        .iter()
                        .filter(|(own, _)| own.as_deref().and_then(cut_at).is_none())
                        .any(|(_, key)| {
                            rig.regions[key].bodies.iter().any(|&body| {
                                let (from, to) = (earlier[body], later[body]);
                                world.bodies[body].keyed.is_none()
                                    && (from.position.distance(to.position) / lapse > AT_REST
                                        || (to.angle - from.angle).to_degrees().abs() / lapse
                                            > AT_REST)
                            })
                        })
                }
                _ => false,
            };
            if settling && self.instances[index].key == self.instances[index].spec.id {
                let location = self.location(
                    Some(&self.instances[index].spec.id),
                    Some((duration, duration)),
                );
                self.diagnose(
                    DiagnosticCode::Settling,
                    Severity::Warning,
                    "its bodies still move when the scene ends".to_owned(),
                    location,
                );
            }
        }
    }
}

impl<'a> Compositor<'a> {
    /// The fracture of body `body` with the name seeding the draws that break it, absent when it
    /// cannot break.
    fn fracture_of_body<'s>(
        &'s self,
        shards: &'s Shards<'a>,
        body: usize,
    ) -> Option<(&'s Fracture, String)> {
        let (owner, part) = shards.breakers.get(&body)?;
        let spec = match owner.checked_sub(self.instances.len()) {
            Some(made) => &shards.made[made].spec,
            None => &self.instances[*owner].spec,
        };
        let fracture = spec.mechanics.as_ref()?.fracture_of(part.as_deref())?;
        let name = part
            .as_ref()
            .map_or_else(|| spec.id.clone(), |part| format!("{}-{part}", spec.id));
        Some((fracture, name))
    }

    /// What a blow of `energy` struck at `impact`, an offset from the centre of mass of body
    /// `body` as drawn, does to it, the masses of grains `seeded` taking the grains a body too
    /// small to halve turns into, absent when it neither breaks nor turns. A body that grinds
    /// breaks into no piece whose fills paint nearer no grain than one.
    fn struck(
        &self,
        world: &World,
        shards: &Shards<'a>,
        seeded: &[Seeded],
        body: usize,
        impact: Point,
        energy: f64,
    ) -> Option<Struck> {
        let (fracture, name) = self.fracture_of_body(shards, body)?;
        let (toughness, smallest) = fracture
            .settled()
            .expect("a checked fracture states its settings");
        let (hulls, fills) = (&world.bodies[body].hulls, &world.bodies[body].fills);
        let seed = fracture::seed(&name);
        let mass = fracture.grains.as_ref().map(|id| {
            seeded
                .iter()
                .position(|mass| self.instances[mass.mass].spec.id == *id)
                .expect("a fracture grinds into a mass of the scene")
        });
        if let Some(mut broken) = fracture::split(hulls, impact, energy, fracture, seed) {
            if let Some(mass) = mass {
                broken.cells.retain(|cell| {
                    !seeded[mass]
                        .painting(fracture::painted_within(fills, cell))
                        .is_empty()
                });
            }
            return Some(Struck::Broke(broken));
        }
        let mass = mass?;
        let orders = seeded[mass].painting(fracture::painted(fills));
        let consumed = fracture::ground(fills, seeded[mass].radii(orders.clone()), toughness);
        let halvable = || {
            fracture::painted(hulls) >= 2.0 * smallest * smallest
                && fracture::split(hulls, impact, f64::INFINITY, fracture, seed).is_some()
        };
        (consumed <= energy && !halvable()).then_some(Struck::Ground {
            mass,
            count: orders.len(),
            consumed,
        })
    }

    /// Breaks or grinds the body `broken` names as it says at `time`, giving the pieces it breaks
    /// into.
    fn strike(
        &self,
        world: &mut World,
        rigs: &mut BTreeMap<usize, Rig>,
        shards: &mut Shards<'a>,
        seeded: &mut [Seeded],
        (body, struck): (usize, Struck),
        time: f64,
    ) -> Result<Vec<usize>, BuildError> {
        match struck {
            Struck::Broke(broken) => self.shatter(world, rigs, shards, body, &broken.cells, time),
            Struck::Ground { mass, count, .. } => {
                let (owner, part) = shards
                    .breakers
                    .remove(&body)
                    .expect("only a breakable body turns into grains");
                seeded[mass].grind(world, body, count, time);
                world.retire(body);
                shards.broke.push(Broke { owner, part, time });
                Ok(Vec::new())
            }
        }
    }

    /// What every piece of the body of instance `owner` drawing `part`, or what it draws outside
    /// parts when absent, has in common when it breaks at `time`.
    fn template(
        &self,
        shards: &Shards<'a>,
        owner: usize,
        part: Option<&str>,
        time: f64,
    ) -> Result<Template<'a>, BuildError> {
        let base = self.instances.len();
        let (spec, drawing, asset, placement) = if let Some(made) = owner.checked_sub(base) {
            let made = &shards.made[made];
            (&made.spec, &made.drawing, made.asset, made.placement)
        } else {
            let rigged = self
                .model
                .cuts
                .iter()
                .find(|cut| cut.piece == owner)
                .map_or(owner, |cut| cut.source);
            let placed = &self.instances[owner];
            (
                &placed.spec,
                &placed.drawing,
                placed.asset,
                self.instances[rigged].placement,
            )
        };
        let mechanics = spec
            .mechanics
            .as_ref()
            .expect("only a modelled instance breaks");
        let mut piece = InstanceSpec {
            attach: None,
            inside: None,
            bodies: None,
            liquid: None,
            swing: None,
            parts: BTreeMap::new(),
            enters: false,
            exits: false,
            mechanics: Some(Mechanics {
                hold: None,
                ..mechanics.clone()
            }),
            ..spec.clone()
        };
        if owner < base {
            piece.state = Some(self.shown_state(owner, time))
                .filter(|state| !state.is_empty())
                .map(str::to_owned);
        }
        let (drawing, asset, prefix) = match part {
            None => (drawing.clone(), asset, spec.id.clone()),
            Some(part) => {
                let (shown, cut) = self.part_asset(drawing, part)?;
                let info = cut.info();
                piece.mechanics = Some(part_mechanics(mechanics, part, info));
                piece.released.retain(|gone| info.part(gone).is_some());
                piece.role = self.part_role(owner, part).map(str::to_owned);
                piece
                    .part_roles
                    .retain(|name, _| name != part && info.part(name).is_some());
                piece.drawn = spec.drawn.piece(part, &shown.name);
                (shown, cut, format!("{}-{part}", spec.id))
            }
        };
        let origin = asset.info().origin;
        let placement = Placement {
            at: placement.affine().apply(origin),
            scale: placement.scale,
            origin,
        };
        piece.at = [placement.at.x, placement.at.y].into();
        Ok(Template {
            spec: piece,
            drawing,
            asset,
            placement,
            prefix,
        })
    }

    /// Breaks body `body` into the pieces whose outlines `cells` gives as offsets from its centre
    /// of mass as drawn, each a free body moving as that point of the broken body moved, of an
    /// instance after the last the scene holds, and leaves the body standing for nothing.
    fn shatter(
        &self,
        world: &mut World,
        rigs: &mut BTreeMap<usize, Rig>,
        shards: &mut Shards<'a>,
        body: usize,
        cells: &[Vec<Point>],
        time: f64,
    ) -> Result<Vec<usize>, BuildError> {
        let scene = || self.scene.clone();
        let (owner, part) = shards
            .breakers
            .remove(&body)
            .expect("only a breakable body breaks");
        let base = self.instances.len();
        let Template {
            spec: mut piece_spec,
            drawing,
            asset,
            placement,
            prefix,
        } = self.template(shards, owner, part.as_deref(), time)?;
        let info = asset.info();
        let affine = placement.affine();
        let unplaced = affine.inverse().unwrap_or_default();
        let released = piece_spec.released.clone();
        let state = piece_spec.state.as_deref().unwrap_or_default();
        let mut shapes = drawn_shapes(&asset.render());
        shapes.retain(|shape| {
            shape.shows_in(state)
                && !shape
                    .part
                    .as_deref()
                    .is_some_and(|part| released.iter().any(|gone| nested(info, part, gone)))
        });
        let breaking = Breaking::of(&world.bodies[body]);
        world.retire(body);
        let mechanics = piece_spec
            .mechanics
            .take()
            .expect("a piece states mechanics");
        let mut pieces = Vec::with_capacity(cells.len());
        for (number, cell) in cells.iter().enumerate() {
            let index = base + shards.made.len();
            let id = format!("{prefix}-{}", number + 1);
            if !super::usable_id(&id)
                || self.instances.iter().any(|placed| placed.spec.id == id)
                || shards.made.iter().any(|made| made.spec.id == id)
            {
                return Err(BuildError::PieceId {
                    scene: scene(),
                    instance: prefix,
                    id,
                });
            }
            let outline: Vec<Point> = cell
                .iter()
                .map(|offset| {
                    unplaced.apply(Point::new(
                        breaking.drawn.x + offset.x,
                        breaking.drawn.y + offset.y,
                    ))
                })
                .collect();
            let rig = rig::rig(
                world,
                &Drawing {
                    info,
                    shapes: &shapes,
                    mechanics: &mechanics,
                    placement: affine,
                    separate: &BTreeSet::new(),
                    absent: &released,
                    instance: index,
                    piece: Some(&outline),
                },
            )
            .expect("a piece rigs as the body it broke from did");
            let root = rig.root();
            breaking.carry(&mut world.bodies[root]);
            shards.breakers.insert(root, (index, None));
            for gust in &mut world.gusts {
                if gust.instances.contains(&owner) {
                    gust.instances.push(index);
                }
            }
            rigs.insert(index, rig);
            shards.made.push(Made {
                spec: InstanceSpec {
                    id,
                    mechanics: Some(mechanics.clone()),
                    piece: Some(outline.iter().map(|point| [point.x, point.y]).collect()),
                    ..piece_spec.clone()
                },
                drawing: drawing.clone(),
                asset,
                placement,
                time,
            });
            pieces.push(index);
        }
        pieces.push(breaking.group);
        world.exclude_among(&pieces);
        pieces.pop();
        shards.broke.push(Broke { owner, part, time });
        Ok(pieces)
    }
}

/// How a body moved as it broke, which each of its pieces carries on, and the group the pieces
/// start out of contact with where they overlap it.
#[derive(Clone, Copy)]
struct Breaking {
    drawn: Point,
    placing: Placing,
    velocity: Point,
    spin: f64,
    contained: Option<usize>,
    group: usize,
}

impl Breaking {
    fn of(body: &Body) -> Self {
        Self {
            drawn: body.drawn,
            placing: body.placing,
            velocity: body.velocity,
            spin: body.spin,
            contained: body.contained,
            group: body.group,
        }
    }

    /// Frees `piece` and sets it where and moving as the point of the broken body at its centre
    /// of mass was and moved.
    fn carry(self, piece: &mut Body) {
        let arm = turned(
            Point::new(piece.drawn.x - self.drawn.x, piece.drawn.y - self.drawn.y),
            self.placing.angle,
        );
        piece.keyed = None;
        piece.placing = Placing {
            position: Point::new(
                self.placing.position.x + arm.x,
                self.placing.position.y + arm.y,
            ),
            angle: self.placing.angle,
        };
        piece.velocity = Point::new(
            self.velocity.x - self.spin * arm.y,
            self.velocity.y + self.spin * arm.x,
        );
        piece.spin = self.spin;
        piece.contained = self.contained;
    }
}

/// Turns the joints of `rig` to the angles, speeds and sets `bodies` gives, from its root out,
/// and sets the root moving as it says when it starts free of its keys or held by its hold.
fn pose_bodies(world: &mut World, rig: &Rig, bodies: &Bodies) -> Result<(), MechanicsError> {
    for name in bodies.joints.keys() {
        if !rig.joints.contains_key(name) {
            return Err(MechanicsError::UnknownJoint(name.clone()));
        }
    }
    let root = rig.root();
    if bodies.free || rig.anchor.is_some() {
        let body = &mut world.bodies[root];
        body.velocity = Point::new(bodies.velocity[0], bodies.velocity[1]);
        body.spin = bodies.spin.to_radians();
    }
    if let Some(anchor) = rig.anchor {
        let pin = world.bodies[anchor].placing.position;
        let turn = bodies.turn.to_radians();
        let body = &mut world.bodies[root];
        let arm = turned(
            Point::new(
                body.placing.position.x - pin.x,
                body.placing.position.y - pin.y,
            ),
            turn,
        );
        body.placing = Placing {
            position: Point::new(
                pin.x + arm.x + bodies.offset[0],
                pin.y + arm.y + bodies.offset[1],
            ),
            angle: body.placing.angle + turn,
        };
    }
    let named: BTreeMap<usize, &JointState> = bodies
        .joints
        .iter()
        .map(|(name, state)| (rig.joints[name], state))
        .collect();
    let joints: Vec<usize> = rig.joints.values().copied().collect();
    let mut reached = vec![root];
    let mut next = 0;
    while let Some(&parent) = reached.get(next) {
        for &index in &joints {
            let joint = &world.joints[index];
            if joint.parent != parent {
                continue;
            }
            let state = named.get(&index).copied().copied().unwrap_or_default();
            let (child, parent_anchor, child_anchor, offset) = (
                joint.child,
                joint.parent_anchor,
                joint.child_anchor,
                joint.offset,
            );
            if named.contains_key(&index) {
                world.joints[index].set = state.set.to_radians();
            }
            let from = world.bodies[parent].clone();
            let angle = from.placing.angle + state.angle.to_radians();
            let pin = from.placing.apply(parent_anchor);
            let pin = Point::new(pin.x + offset.x, pin.y + offset.y);
            let reach = turned(child_anchor, angle);
            let position = Point::new(pin.x - reach.x, pin.y - reach.y);
            let spin = from.spin + state.speed.to_radians();
            let lever = Point::new(
                pin.x - from.placing.position.x,
                pin.y - from.placing.position.y,
            );
            let arm = Point::new(position.x - pin.x, position.y - pin.y);
            let body = &mut world.bodies[child];
            body.placing = Placing { position, angle };
            body.spin = spin;
            body.velocity = Point::new(
                from.velocity.x - from.spin * lever.y - spin * arm.y,
                from.velocity.y + from.spin * lever.x + spin * arm.x,
            );
            reached.push(child);
        }
        next += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Fitted, RELEASE, stated};
    use crate::{Cast, Registry, SceneBuilder, SvgAsset, Theme};

    #[test]
    fn an_inside_drawn_back_to_its_start_below_the_mouth_holds_no_empty_side() {
        let open =
            [(0.0, 10.0), (10.0, 10.0), (10.0, -5.0), (0.0, -5.0)].map(|(x, y)| Point::new(x, y));
        let mut closed = open.to_vec();
        closed.push(open[0]);
        let mouth = Point::new(5.0, 0.0);
        let expected = below_mouth(&open, mouth).expect("The inside reaches below the mouth.");
        assert_eq!(expected.0.len(), 4, "{expected:?}");
        assert_eq!(below_mouth(&closed, mouth), Some(expected));
    }

    #[test]
    fn a_channel_starting_unseen_leaves_the_pose_before_it() {
        let channel = |basis, start: f64, value: f64| {
            let keys = vec![Key::new(start, value), Key::new(start + 1.0, 9.0)];
            Channel::new(Prop::ScaleX, basis, keys)
        };
        let mut unseen = 0;
        for basis in [Basis::Relative, Basis::Absolute] {
            for value in [1.0, 2.0] {
                let added = channel(basis, 3.0, value);
                for other in [Basis::Relative, Basis::Absolute] {
                    for start in [None, Some(1.0), Some(3.0), Some(5.0)] {
                        let mut track = crate::timeline::Track::new(Point::default());
                        track
                            .channels
                            .extend(start.map(|start| channel(other, start, 4.0)));
                        let told = starts_unseen(&added, track.channels.iter());
                        let pose = |track: &crate::timeline::Track| {
                            [0.0, 1.5, 2.9].map(|time| track.pose_at(time))
                        };
                        let before = pose(&track);
                        track.channels.push(added.clone());
                        assert_eq!(told, before == pose(&track), "{added:?} {start:?}");
                        unseen += usize::from(told);
                    }
                }
            }
        }
        assert!(unseen > 0);
    }

    /// Where the bodies of a scene, in which a disc sinks in a beaker, are and what they and the
    /// liquid take after a second, as written out, with whether the run read after half a second
    /// was still kept then. `step` is applied after that reading, or without one.
    fn sunk(step: &StepSpec, reads: bool) -> (String, bool) {
        let mut registry = Registry::standard();
        let disc = SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="12"/><circle id="anchor-origin" cx="12" cy="12" r="1"/><circle id="anchor-top" cx="12" cy="0" r="1"/></svg>"#,
        )
        .expect("The disc parses.");
        registry.register_asset("disc", disc);
        let theme = Theme::new(
            serde_json::from_str(r##"{"roles":{"ink":{"color":"#000000"},"paper":{"color":"#ffffff"}},"min_delta_e":0}"##)
                .expect("The theme parses."),
        )
        .expect("The theme holds.");
        let full = crate::state::PartState {
            scale_y: 0.6,
            ..Default::default()
        };
        let builder = SceneBuilder::new(
            "sink",
            crate::geom::Rect::new(0.0, 0.0, 400.0, 300.0),
            core::time::Duration::from_secs(2),
            &registry,
            &theme,
        )
        .instance_spec(
            InstanceSpec::scene("beaker", "beaker", [200.0, 280.0])
                .scale(2.0)
                .slot("liquid", "ink")
                .part("liquid", full)
                .mechanics(Mechanics::default()),
        )
        .instance_spec(
            InstanceSpec::scene("disc", "disc", [197.0, 180.0])
                .mechanics(Mechanics::default().density(20.0)),
        )
        .instance_spec(InstanceSpec::scene("arrow", "arrow", [40.0, 40.0]))
        .instance_spec(InstanceSpec::scene("stand", "disc", [340.0, 80.0]))
        .instance_spec(InstanceSpec::scene("rider", "arrow", [0.0, 0.0]).attach("stand", "top"));
        let spec = builder.spec.clone();
        let cast = Cast::new();
        let reader = stated::Reader {
            scene: &spec.id,
            cast: &cast,
            registry: &registry,
            theme: &theme,
        };
        let drawings = ["beaker", "disc", "arrow", "disc", "arrow"].map(|name| Fitted {
            name: name.to_owned(),
            ratio: 1.0,
            registry: &registry,
        });
        let mut compositor =
            Compositor::new(&spec, &drawings, reader, None).expect("The scene is set out.");
        let release = StepSpec {
            animation: RELEASE.to_owned(),
            targets: vec!["disc".to_owned()],
            params: Params::new(),
            start: 0.0,
            end: 0.0,
            aesthetic: false,
            characters: None,
        };
        compositor
            .apply_step(0, 0, &release)
            .expect("The disc is let go.");
        if reads {
            assert!(!compositor.occupied_at(0.5).is_empty());
        }
        compositor
            .apply_step(1, 1, step)
            .expect("The step applies.");
        let kept = compositor.kept.borrow().is_some();
        let run = compositor
            .stepped(compositor.model.entered, 1.0)
            .expect("The model runs.")
            .expect("The scene has bodies.");
        let found = format!("{:?} {:?} {:?}", run.occupied, run.posed, run.snapshots);
        (found, kept)
    }

    #[test]
    fn a_run_gone_on_with_ends_as_one_from_the_start() {
        let step = |animation: &str, target: &str, start: f64, params: Params| StepSpec {
            animation: animation.to_owned(),
            targets: vec![target.to_owned()],
            params,
            start,
            end: start + 0.4,
            aesthetic: false,
            characters: None,
        };
        let by = || Params::new().with("by", [30.0, 0.0]);
        let still = sunk(&step("pop", "arrow", 0.1, Params::new()), false).0;
        for (step, keeps, moves) in [
            (step("move", "beaker", 0.6, by()), true, true),
            (step("move", "beaker", 0.2, by()), false, true),
            (step("pop", "arrow", 0.1, Params::new()), true, false),
            (step("move", "stand", 0.6, by()), true, false),
            (step("move", "stand", 0.2, by()), false, false),
        ] {
            let (fresh, _) = sunk(&step, false);
            let (read, kept) = sunk(&step, true);
            let told = format!("{} {} from {}", step.animation, step.targets[0], step.start);
            assert_eq!(kept, keeps, "{told}");
            assert!(read == fresh, "{told}");
            assert_eq!(read != still, moves, "{told}");
        }
    }
}
