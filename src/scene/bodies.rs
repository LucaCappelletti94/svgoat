//! The model of bodies of the instances that state [`Mechanics`], worked out once every step is
//! applied and written as the channels and outlines that draw it.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use super::grains::Masses;
use super::{
    Compositor, Frame, InstanceSpec, Mount, OUTLINE_TOLERANCE, Slot, StepSpec, free_pose, thinned,
    thinned_by,
};
use crate::animation::parse_easing;
use crate::asset::{DrawnShape, drawn_shapes, shape_outline, transform_scale};
use crate::diagnostic::{BuildError, DiagnosticCode, MechanicsError, PullError, Severity};
use crate::geom::{Affine, Point};
use crate::liquid::{Instant, LIQUID_PART, Sediment, Sloshing, Swing};
use crate::mechanics::rig::{self, Drawing, Rig, carried, densified, distance_to, nested, real};
use crate::mechanics::world::{Container, Gust, Holder, Placing, Pool, World, turned, walls};
use crate::mechanics::{Bodies, JointState, Mechanics};
use crate::params::{ParamValue, Params};
use crate::time::Easing;
use crate::timeline::{Basis, Channel, Contour, Key, Outline, Prop, Track};
use crate::xml::Element;

/// Step that blows wind on the bodies of its targets.
pub(super) const WIND: &str = "wind";

/// Step that pulls a point of its target to a place and lets go.
pub(super) const PULL: &str = "pull";

/// World frames between two keys written.
const FRAMES_PER_KEY: usize = 10;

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

/// What the steps of a scene ask of the model, and what it gives back for drawing.
#[derive(Default)]
pub(super) struct Model {
    cuts: Vec<Cut>,
    /// Instances freed of their keys, each with when.
    drops: Vec<(usize, f64)>,
    winds: Vec<Gust>,
    /// Pulls in the order they start.
    pulls: Vec<Pull>,
    /// Outlines each bent shape of an instance takes, by instance.
    pub(super) bends: BTreeMap<usize, Vec<Bend>>,
    /// How the bodies of each modelled instance move at the start and at the end.
    pub(super) states: BTreeMap<usize, (Option<Bodies>, Option<Bodies>)>,
    /// What the steps ask of the masses of grains and what the model gives back for them.
    pub(super) masses: Masses,
    /// The liquid of each modelled container, by instance.
    pub(super) liquids: BTreeMap<usize, Modelled>,
}

/// The liquid of a modelled container at the keys of the model.
#[derive(Clone)]
pub(super) struct Modelled {
    /// Times of the keys.
    pub(super) times: Vec<f64>,
    /// Its surfaces and where what it carries lies at them, with how it moves at the end.
    pub(super) sloshing: Sloshing,
    /// How it moves and where what it carries lies at each key.
    pub(super) states: Vec<(Option<Swing>, Option<Sediment>)>,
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

/// Groups that went into a container or out of one at the end of a frame.
struct Crossing {
    /// Seconds at the end of that frame.
    time: f64,
    /// Where every body was then.
    placings: Vec<Placing>,
    /// Each group that crossed, with the container it is in from then on, if any.
    moved: Vec<(usize, Option<usize>)>,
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
        vertical.atan2(horizontal).to_degrees(),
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

impl Compositor<'_> {
    /// Whether instance `index` states mechanics and is no mass of grains.
    pub(super) fn modelled(&self, index: usize) -> bool {
        self.instances[index].spec.mechanics.is_some() && !self.mass(index)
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
        let mut mechanics = self.instances[source]
            .spec
            .mechanics
            .clone()
            .expect("a cut source states mechanics");
        let own = mechanics.parts.remove(part);
        let info = self.instances[piece].asset.info();
        mechanics.parts.retain(|name, _| info.part(name).is_some());
        if let Some(own) = own {
            mechanics.density = own.density.unwrap_or(mechanics.density);
            mechanics.modulus = own.modulus.unwrap_or(mechanics.modulus);
            mechanics.yield_strain = own.yield_strain.unwrap_or(mechanics.yield_strain);
            mechanics.hardening = own.hardening.unwrap_or(mechanics.hardening);
        }
        mechanics.hold = None;
        self.instances[piece].spec.mechanics = Some(mechanics);
        self.model.cuts.push(Cut {
            source,
            part: part.to_owned(),
            piece,
            time,
        });
    }

    /// Records the wind of a `wind` step.
    pub(super) fn wind(&mut self, index: usize, step: &StepSpec) -> Result<(), BuildError> {
        let fail = |message: String| BuildError::Animation {
            scene: self.scene.clone(),
            step: index,
            animation: WIND.to_owned(),
            message,
        };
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
        let (sin, cos) = heading.to_radians().sin_cos();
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
        let [name] = step.targets.as_slice() else {
            return Err(BuildError::TargetCount {
                scene: self.scene.clone(),
                animation: PULL.to_owned(),
                got: step.targets.len(),
                expected: "1".to_owned(),
            });
        };
        let target = self.find_instance(index, name)?;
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
            if let Some((name, _)) = placed.spec.parts.iter().find(|(name, pose)| {
                !self.liquid_part(source, name)
                    && [
                        pose.translate_x,
                        pose.translate_y,
                        pose.rotate,
                        pose.skew_x,
                        pose.scale_x - 1.0,
                        pose.scale_y - 1.0,
                    ]
                    .iter()
                    .any(|value| value.abs() > 1e-9)
            }) {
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
    /// `entry` through the scene and writes how they move into the channels of their instances,
    /// the copies inside containers they fall into, the outlines of what bends and the elements
    /// of each grain.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass from the steps' events to the written keys"
    )]
    pub(super) fn simulate(&mut self, entry: usize) -> Result<(), BuildError> {
        let sources: Vec<usize> = (0..entry).filter(|&index| self.modelled(index)).collect();
        let masses: Vec<usize> = (0..entry).filter(|&index| self.mass(index)).collect();
        if sources.is_empty() && masses.is_empty() {
            return Ok(());
        }
        self.check_model(&sources)?;
        self.check_masses(&masses)?;
        for &source in &sources {
            if self.starts_free(source) {
                self.model.drops.push((source, 0.0));
            }
        }
        let tracks = self.slot_tracks();
        let duration = self.duration;
        let mut frames = 0;
        while real(frames) * World::FRAME < duration - 1e-9 {
            frames += 1;
        }
        let boundary = |frame: usize| (real(frame) * World::FRAME).min(duration);
        let mut world = World::default();
        let mut rigs: BTreeMap<usize, Rig> = BTreeMap::new();
        let mut containers: Vec<(usize, Mount)> = Vec::new();
        let mut pools: Vec<usize> = Vec::new();
        let mut overloaded = Vec::new();
        for &source in &sources {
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
                !shape
                    .part
                    .as_deref()
                    .is_some_and(|part| absent.iter().any(|gone| nested(info, part, gone)))
            });
            let liquid = placed.spec.liquid.clone().unwrap_or_default();
            let vessel = self.vessel(source);
            if let Some((vessel, part)) = &vessel {
                rig::validate_liquid(&liquid)
                    .map_err(|error| self.mechanics_error(source, error))?;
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
                let poured = vessel.within(&Self::liquid_bounds(&tracks, &slot, part, 0.0));
                shapes.push(DrawnShape {
                    order,
                    part: Some(LIQUID_PART.to_owned()),
                    transform: Affine::default(),
                    filled: true,
                    stroke: 0.0,
                    runs: vec![(poured, true)],
                });
                mechanics
                    .parts
                    .entry(LIQUID_PART.to_owned())
                    .or_default()
                    .density = Some(liquid.density);
            }
            let separate: BTreeSet<String> = self
                .model
                .cuts
                .iter()
                .filter(|cut| cut.source == source)
                .map(|cut| cut.part.clone())
                .collect();
            let first = world.bodies.len();
            let rig = rig::rig(
                &mut world,
                &Drawing {
                    info,
                    shapes: &shapes,
                    mechanics: &mechanics,
                    placement: placed.placement.affine(),
                    separate: &separate,
                    absent,
                    instance: source,
                },
            )
            .map_err(|error| self.mechanics_error(source, error))?;
            let pivot = placed.placement.to_scene(info.pivot);
            let posed: Vec<(Affine, f64)> = (0..=frames)
                .map(|frame| {
                    let pose = Self::slot_pose(&tracks, &Slot::Root(source), boundary(frame));
                    (pose.affine(pivot), pose.rotate.to_radians())
                })
                .collect();
            for body in &mut world.bodies[first..] {
                let (affine, angle) = posed[0];
                body.placing = Placing {
                    position: affine.apply(body.drawn),
                    angle,
                };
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
            if let Some(bodies) = &placed.spec.bodies {
                pose_bodies(&mut world, &rig, bodies)
                    .map_err(|error| self.mechanics_error(source, error))?;
            }
            if let (Some(inside), Some(mouth), Some(mount)) = (
                &info.inside,
                info.anchors.get("mouth"),
                Mount::on(info, source, "inside", true),
            ) {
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
                if let Some((held, opening)) = below_mouth(&outline, *mouth) {
                    let corners: Vec<Point> = held.into_iter().map(offset).collect();
                    for carrier in &mut world.bodies[first..] {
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
                    world.containers.push(Container {
                        body,
                        corners,
                        opening,
                    });
                    containers.push((source, mount));
                    if let Some((vessel, part)) = vessel {
                        let slot = Slot::Part(source, LIQUID_PART.to_owned());
                        let pose = |slot: &Slot, time: f64| Self::slot_pose(&tracks, slot, time);
                        let boundaries = (0..=frames)
                            .map(|frame| {
                                let time = boundary(frame);
                                let at = self.holder_frame(source, time, &pose).apply(info.pivot);
                                (
                                    vessel.area_within(&Self::liquid_bounds(
                                        &tracks, &slot, part, time,
                                    )),
                                    self.whirled(source, time, at, &pose),
                                )
                            })
                            .collect();
                        let full = vessel.area_within(&part.bounds.corners());
                        world.pools.push(Pool::new(
                            liquid,
                            vessel,
                            Holder {
                                container: world.containers.len() - 1,
                                body: rig.carriers[LIQUID_PART],
                                drawing: rig.drawing,
                                pivot: info.pivot,
                            },
                            boundaries,
                            full,
                            (placed.spec.swing.as_ref(), placed.spec.sediment.as_ref()),
                        ));
                        pools.push(source);
                    }
                }
            }
            overloaded.extend(rig.overloaded.iter().map(|joint| (source, joint.clone())));
            rigs.insert(source, rig);
        }
        for (source, joint) in overloaded {
            let location = self.location(Some(&self.instances[source].spec.id), Some((0.0, 0.0)));
            self.diagnose(
                DiagnosticCode::Overloaded,
                Severity::Warning,
                format!("joint `{joint}` cannot hold what is drawn on it and starts yielding"),
                location,
            );
        }
        world.gusts.clone_from(&self.model.winds);
        // Body each pull holds, the point as an offset from its centre of mass as drawn, and the
        // joint pulling it.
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
                let spring = pull.ring.map_or((f64::INFINITY, 0.0), |ring| {
                    let mass: f64 = rig
                        .regions
                        .values()
                        .flat_map(|region| &region.bodies)
                        .map(|&body| world.bodies[body].mass)
                        .sum();
                    let stiffness = mass * (TAU * ring).powi(2);
                    (stiffness, 2.0 * pull.damping * (stiffness * mass).sqrt())
                });
                (body, offset, world.add_pull(body, offset, spring, frames))
            })
            .collect();
        // Place each pull draws its point to, once it has started.
        let mut destinations: Vec<Option<Point>> = vec![None; pulled.len()];
        let seeded = self.seed_grains(&mut world, &containers, &rigs, &masses)?;
        let grain_places = |world: &World| -> Vec<(Point, Option<usize>)> {
            world
                .granular
                .grains
                .iter()
                .map(|grain| (grain.position, grain.contained))
                .collect()
        };
        let mut grain_snapshots = vec![grain_places(&world)];

        let mut cuts: Vec<&Cut> = self.model.cuts.iter().collect();
        cuts.sort_by(|first, second| first.time.total_cmp(&second.time));
        let mut drops = self.model.drops.clone();
        drops.sort_by(|first, second| first.1.total_cmp(&second.1));
        let (mut cut, mut dropped) = (0, 0);
        let mut showing: BTreeMap<usize, usize> =
            sources.iter().map(|&index| (index, index)).collect();
        let placings = |world: &World| -> Vec<Placing> {
            world.bodies.iter().map(|body| body.placing).collect()
        };
        let mut snapshots: Vec<(f64, Vec<Placing>)> = vec![(0.0, placings(&world))];
        world.ready_pools(0);
        let mut poured: Vec<Vec<Option<Instant>>> = world
            .pools
            .iter()
            .map(|pool| vec![pool.instant()])
            .collect();
        let mut liquid_states: Vec<Vec<(Option<Swing>, Option<Sediment>)>> =
            world.pools.iter().map(|pool| vec![pool.state()]).collect();
        let mut crossings: Vec<Crossing> = Vec::new();
        let mut inside_before: BTreeMap<usize, usize> = BTreeMap::new();
        for frame in 0..frames {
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
                            world.bodies[body].group = next.piece;
                            world.bodies[body].instance = next.piece;
                        }
                    }
                }
                showing.insert(next.piece, next.piece);
                world.exclude_overlapping(&[next.piece]);
                cut += 1;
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
                    let keyed = (0..=frames)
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
                    world.bodies[anchor].keyed = Some(keyed);
                }
                world.joints[joint].active =
                    destinations[index].is_some() && time + 1e-9 < pull.end;
            }
            let end = boundary(frame + 1);
            world.frame(time, end - time, frame);
            let inside_now: BTreeMap<usize, usize> = world
                .bodies
                .iter()
                .filter_map(|body| Some((body.group, body.contained?)))
                .collect();
            let moved: Vec<(usize, Option<usize>)> = inside_before
                .keys()
                .filter(|group| !inside_now.contains_key(group))
                .map(|&group| (group, None))
                .chain(
                    inside_now
                        .iter()
                        .filter(|(group, container)| inside_before.get(group) != Some(container))
                        .map(|(&group, &container)| (group, Some(container))),
                )
                .collect();
            if !moved.is_empty() {
                crossings.push(Crossing {
                    time: end,
                    placings: placings(&world),
                    moved,
                });
            }
            inside_before = inside_now;
            if (frame + 1) % FRAMES_PER_KEY == 0 || frame + 1 == frames {
                snapshots.push((end, placings(&world)));
                grain_snapshots.push(grain_places(&world));
                for ((instants, states), pool) in
                    poured.iter_mut().zip(&mut liquid_states).zip(&world.pools)
                {
                    instants.push(pool.instant());
                    states.push(pool.state());
                }
            }
        }
        let times: Vec<f64> = snapshots.iter().map(|(time, _)| *time).collect();
        for (((&source, instants), states), pool) in pools
            .iter()
            .zip(poured)
            .zip(liquid_states)
            .zip(&world.pools)
        {
            self.model.liquids.insert(
                source,
                Modelled {
                    times: times.clone(),
                    sloshing: pool.sloshing(instants),
                    states,
                },
            );
        }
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
                at: [placement.at.x - anchor.x, placement.at.y - anchor.y],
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
            let cut_at = |name: &str| {
                view.cut
                    .iter()
                    .filter(|(part, _)| nested(info, name, part))
                    .map(|(_, time)| *time)
                    .reduce(f64::min)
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
            for shape in drawn_shapes(&placed.asset.render()) {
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
                let longest = spine.step() / 4.0 / transform_scale(shape.transform).max(1e-9);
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
        Ok(())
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
}
