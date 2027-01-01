//! Bodies and joints of a drawing, worked out from what it paints and from its [`Mechanics`].

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::ops::Range;
use std::rc::Rc;

use super::Mechanics;
use super::solid::{Paint, Share, Solid};
use super::world::{Body, Joint, Placing, World, intersection};
use crate::asset::{AssetInfo, DrawnShape, shape_outline};
use crate::diagnostic::MechanicsError;
use crate::geom::{Affine, Point, convex_hull, within};

/// Scene units of spine a segment spans when the spine is long enough to share them evenly.
const SEGMENT_LENGTH: f64 = 10.0;

/// Segments a spine is cut into at most.
const MOST_SEGMENTS: usize = 12;

/// Grid cells across the narrower side of a shape when sampling what it paints.
const CELLS_ACROSS: f64 = 12.0;

/// Grid cells a shape is sampled by at most.
const MOST_CELLS: f64 = 40_000.0;

/// Share of a cell's width a sample of what a body paints keeps off its outline, so a body it
/// only touches paints none of its samples.
const SAMPLE_DEPTH: f64 = 0.25;

/// `count` as a real number.
pub(crate) fn real(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// The centre line of a drawing that bends, in asset units, cut into equal segments.
#[derive(Debug, Clone)]
pub(crate) struct Spine {
    points: Vec<Point>,
    /// Length along the line at each point.
    arcs: Vec<f64>,
    segments: usize,
}

impl Spine {
    /// `points` cut into segments of about [`SEGMENT_LENGTH`] scene units at scale `scale`.
    fn new(points: Vec<Point>, scale: f64) -> Self {
        let mut arcs = Vec::with_capacity(points.len());
        let mut total = 0.0;
        arcs.push(total);
        for pair in points.windows(2) {
            total += pair[0].distance(pair[1]);
            arcs.push(total);
        }
        let wanted = total * scale / SEGMENT_LENGTH;
        let mut segments = 1;
        while segments < MOST_SEGMENTS && real(segments) + 0.5 <= wanted {
            segments += 1;
        }
        Self {
            points,
            arcs,
            segments,
        }
    }

    fn length(&self) -> f64 {
        self.arcs.last().copied().unwrap_or(0.0)
    }

    /// Length of each segment in asset units.
    pub(crate) fn step(&self) -> f64 {
        self.length() / real(self.segments)
    }

    /// Length along the line of the point of it nearest `point`.
    pub(crate) fn arc(&self, point: Point) -> f64 {
        let mut best = (f64::INFINITY, 0.0);
        for (index, pair) in self.points.windows(2).enumerate() {
            let (start, end) = (pair[0], pair[1]);
            let (along_x, along_y) = (end.x - start.x, end.y - start.y);
            let span = along_x * along_x + along_y * along_y;
            let fraction = if span > 0.0 {
                (((point.x - start.x) * along_x + (point.y - start.y) * along_y) / span)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            let nearest = Point::new(start.x + along_x * fraction, start.y + along_y * fraction);
            let distance = nearest.distance(point);
            if distance < best.0 {
                best = (distance, self.arcs[index] + fraction * span.sqrt());
            }
        }
        best.1
    }

    /// The point of the line `arc` along it, on its last segment when `arc` passes its end.
    fn at(&self, arc: f64) -> Point {
        let last = self.points.len() - 2;
        let index = (0..last)
            .find(|&index| arc <= self.arcs[index + 1])
            .unwrap_or(last);
        let (from, to) = (self.arcs[index], self.arcs[index + 1]);
        let fraction = if to > from {
            ((arc - from) / (to - from)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (start, end) = (self.points[index], self.points[index + 1]);
        Point::new(
            start.x + (end.x - start.x) * fraction,
            start.y + (end.y - start.y) * fraction,
        )
    }

    /// Segment holding the place `arc` along the line.
    pub(crate) fn segment(&self, arc: f64) -> usize {
        let step = self.step();
        (1..self.segments)
            .take_while(|&boundary| real(boundary) * step <= arc)
            .count()
    }

    /// The line as `place` maps each segment from asset units to the scene, bent smoothly, and
    /// leaving its start along the heading `holder` maps it to when a body holds it there.
    pub(crate) fn bent(&self, place: impl Fn(usize) -> Affine, holder: Option<Affine>) -> Bent {
        let step = self.step();
        let mut middles = Vec::with_capacity(self.segments);
        let mut headings: Vec<f64> = Vec::with_capacity(self.segments);
        let mut stretches = Vec::with_capacity(self.segments);
        for segment in 0..self.segments {
            let map = place(segment);
            let start = map.apply(self.at(real(segment) * step));
            let end = map.apply(self.at(real(segment + 1) * step));
            middles.push(map.apply(self.at((real(segment) + 0.5) * step)));
            let heading = libm::atan2(end.y - start.y, end.x - start.x);
            headings.push(headings.last().map_or(heading, |&previous| {
                previous + (heading - previous + std::f64::consts::PI).rem_euclid(TAU)
                    - std::f64::consts::PI
            }));
            stretches.push(start.distance(end) / libm::fmaximum_num(step, 1e-12));
        }
        let foot = holder.map(|map| {
            let (start, end) = (map.apply(self.at(0.0)), map.apply(self.at(step)));
            let heading = libm::atan2(end.y - start.y, end.x - start.x);
            (
                place(0).apply(self.at(0.0)),
                headings[0] + (heading - headings[0] + std::f64::consts::PI).rem_euclid(TAU)
                    - std::f64::consts::PI,
            )
        });
        Bent {
            middles,
            headings,
            stretches,
            step,
            foot,
        }
    }
}

/// The centre line of a spine bent through the middles of its segments as they lie, its heading
/// turning evenly from the middle of each segment to the middle of the next, from its held start
/// to the middle of the first segment, and keeping the heading of an end segment past its middle
/// where nothing holds that end.
#[derive(Debug, Clone)]
pub(crate) struct Bent {
    middles: Vec<Point>,
    /// Radians from the scene's x axis of each segment, from its start to its end.
    headings: Vec<f64>,
    /// Scene units each segment spans per asset unit of spine.
    stretches: Vec<f64>,
    /// Asset units of spine per segment.
    step: f64,
    /// Where the line starts and the heading the body holding it there gives it, when one does.
    foot: Option<(Point, f64)>,
}

impl Bent {
    /// Where the line lies `arc` asset units along it, and its heading there in radians.
    pub(crate) fn frame(&self, arc: f64) -> (Point, f64) {
        let place = arc / self.step - 0.5;
        let last = self.middles.len() - 1;
        let straight = |segment: usize| {
            let heading = self.headings[segment];
            let reach = (place - real(segment)) * self.step * self.stretches[segment];
            let middle = self.middles[segment];
            (
                Point::new(
                    middle.x + reach * libm::cos(heading),
                    middle.y + reach * libm::sin(heading),
                ),
                heading,
            )
        };
        if place <= 0.0 {
            return match self.foot {
                Some((foot, heading)) => Self::turning(
                    (foot, heading),
                    (self.middles[0], self.headings[0]),
                    1.0 + 2.0 * place,
                ),
                None => straight(0),
            };
        }
        if place >= real(last) {
            return straight(last);
        }
        let index = (1..last)
            .take_while(|&boundary| real(boundary) <= place)
            .count();
        Self::turning(
            (self.middles[index], self.headings[index]),
            (self.middles[index + 1], self.headings[index + 1]),
            place - real(index),
        )
    }

    /// Where a line from `from` to `to`, each a point and a heading, lies `within` of the way
    /// along, turning evenly from one heading to the other, and its heading there.
    fn turning(from: (Point, f64), to: (Point, f64), within: f64) -> (Point, f64) {
        let ((from, start), (to, end)) = (from, to);
        let turn = end - start;
        let span = from.distance(to);
        // The arc turning evenly from `start` by `turn` over `span`, `within` of the way along.
        let swept = |within: f64| {
            if turn.abs() < 1e-9 {
                Point::new(
                    span * within * libm::cos(start),
                    span * within * libm::sin(start),
                )
            } else {
                let heading = start + turn * within;
                Point::new(
                    span / turn * (libm::sin(heading) - libm::sin(start)),
                    span / turn * (libm::cos(start) - libm::cos(heading)),
                )
            }
        };
        let (along, whole) = (swept(within), swept(1.0));
        (
            Point::new(
                from.x + along.x + within * (to.x - from.x - whole.x),
                from.y + along.y + within * (to.y - from.y - whole.y),
            ),
            start + turn * within,
        )
    }
}

/// A part of a drawing that moves as bodies of its own, or the drawing outside parts.
#[derive(Debug, Clone)]
pub(crate) struct Region {
    /// Line it bends along, absent when it moves as one body.
    pub(crate) spine: Option<Spine>,
    /// Its bodies, one for each segment of its spine.
    pub(crate) bodies: Vec<usize>,
    /// Joint holding its first body to the body it is drawn in, absent outside parts.
    pub(crate) base: Option<usize>,
}

/// Bodies and joints the model gives one drawing.
#[derive(Debug, Clone)]
pub(crate) struct Rig {
    /// Asset units to scene units as the drawing is placed, before any motion.
    pub(crate) drawing: Affine,
    /// Regions by part, the drawing outside parts under `None`.
    pub(crate) regions: BTreeMap<Option<String>, Region>,
    /// Body carrying what each part draws outside its own parts.
    pub(crate) carriers: BTreeMap<String, usize>,
    /// Keyed body the drawing hangs from by its hold, absent when its first body follows the keys.
    pub(crate) anchor: Option<usize>,
    /// Joints by the names [`super::Bodies`] gives them.
    pub(crate) joints: BTreeMap<String, usize>,
    /// Bodies it added to its world.
    pub(crate) bodies: Range<usize>,
    /// Joints it added to its world.
    pub(crate) pins: Range<usize>,
    /// Joints whose drawn load passes their yield limit, by name.
    pub(crate) overloaded: Vec<String>,
}

impl Region {
    /// Body drawing the point `point` in asset units.
    pub(crate) fn body_at(&self, point: Point) -> usize {
        self.spine.as_ref().map_or(self.bodies[0], |spine| {
            self.bodies[spine.segment(spine.arc(point))]
        })
    }
}

impl Rig {
    /// The body the drawing outside parts follows, which the keys or the hold move.
    pub(crate) fn root(&self) -> usize {
        self.regions[&None].bodies[0]
    }

    /// Body drawing the point `point` in asset units, which `part` draws outside its own parts,
    /// or the drawing outside parts when `None`.
    #[expect(
        clippy::ref_option,
        reason = "regions are keyed by owned part names, looked up here without a copy"
    )]
    pub(crate) fn owner(&self, part: &Option<String>, point: Point) -> usize {
        match part {
            Some(name) if !self.regions.contains_key(part) => self.carriers[name],
            _ => self.regions[part].body_at(point),
        }
    }
}

/// Map from asset units to the scene of what a body drawn with its centre of mass at `drawn`
/// carries when it lies at `placing`, the drawing placed by `drawing`.
pub(crate) fn carried(drawn: Point, placing: Placing, drawing: Affine) -> Affine {
    Affine::translate(placing.position.x, placing.position.y)
        .then(&Affine::rotate(placing.angle.to_degrees()))
        .then(&Affine::translate(-drawn.x, -drawn.y))
        .then(&drawing)
}

/// How a joint is sprung against turning.
enum Spring {
    /// As a beam of drawn width `width` and segment length `step` in scene units.
    Beam {
        width: f64,
        step: f64,
        modulus: f64,
        strain: f64,
        hardening: f64,
    },
    /// As a hinge swinging what it carries `ring` times a second.
    Ring { ring: f64, yield_angle: f64 },
    /// Not at all.
    Rigid,
}

/// What the rig of one drawing is worked out from.
pub(crate) struct Drawing<'a> {
    pub(crate) info: &'a AssetInfo,
    pub(crate) shapes: &'a [DrawnShape],
    pub(crate) mechanics: &'a Mechanics,
    /// Asset units to scene units as the drawing is placed.
    pub(crate) placement: Affine,
    /// Parts some step cuts free, each made a body of its own.
    pub(crate) separate: &'a BTreeSet<String>,
    /// Parts cut free in an earlier scene, which the drawing no longer bears.
    pub(crate) absent: &'a BTreeSet<String>,
    /// Instance the drawing is of, for wind and contacts.
    pub(crate) instance: usize,
    /// Convex outline in asset units of the piece of the drawing a broken body left, the whole
    /// drawing when absent.
    pub(crate) piece: Option<&'a [Point]>,
}

/// Sums over the painted samples of one body.
#[derive(Debug, Clone, Copy, Default)]
struct Samples {
    mass: f64,
    /// Mass times position.
    moment: Point,
    /// Mass times squared distance from the scene origin, own spread of each sample included.
    spread: f64,
    area: f64,
}

/// Checks that `value` passes `valid`, naming it `name` otherwise.
pub(crate) fn checked(
    value: f64,
    name: &'static str,
    valid: fn(f64) -> bool,
) -> Result<(), MechanicsError> {
    if value.is_finite() && valid(value) {
        Ok(())
    } else {
        Err(MechanicsError::OutOfRange(name))
    }
}

/// Fails on a setting of `mechanics` out of range or naming a part `info` lacks.
fn validate(mechanics: &Mechanics, info: &AssetInfo) -> Result<(), MechanicsError> {
    let positive = |value: f64| value > 0.0;
    let unsigned = |value: f64| value >= 0.0;
    let fraction = |value: f64| (0.0..1.0).contains(&value);
    checked(mechanics.gravity, "gravity", |_| true)?;
    checked(mechanics.damping, "damping", unsigned)?;
    checked(mechanics.density_of(None), "density", positive)?;
    checked(mechanics.modulus, "modulus", positive)?;
    checked(mechanics.yield_strain, "yield_strain", positive)?;
    checked(mechanics.hardening, "hardening", fraction)?;
    checked(mechanics.friction, "friction", unsigned)?;
    checked(mechanics.restitution, "restitution", |value| {
        (0.0..=1.0).contains(&value)
    })?;
    if let Some(hold) = mechanics.hold {
        checked(hold.ring, "hold.ring", positive)?;
        checked(hold.damping, "hold.damping", unsigned)?;
    }
    let fracture = |fracture: Option<&super::Fracture>| {
        fracture.map_or(Ok(()), |fracture| {
            let (toughness, smallest) = fracture.settled()?;
            checked(toughness, "fracture.toughness", positive)?;
            checked(smallest, "fracture.smallest", positive)
        })
    };
    fracture(mechanics.fracture.as_ref())?;
    for (name, part) in &mechanics.parts {
        if info.part(name).is_none() {
            return Err(MechanicsError::UnknownPart(name.clone()));
        }
        for (value, label) in [
            (part.density, "density"),
            (part.modulus, "modulus"),
            (part.yield_strain, "yield_strain"),
        ] {
            if let Some(value) = value {
                checked(value, label, positive)?;
            }
        }
        if let Some(hardening) = part.hardening {
            checked(hardening, "hardening", fraction)?;
        }
        if let Some(hinge) = part.hinge {
            checked(hinge.ring, "hinge.ring", positive)?;
            if let Some(angle) = hinge.yield_angle {
                checked(angle, "hinge.yield_angle", positive)?;
            }
        }
        fracture(part.fracture.as_ref())?;
    }
    Ok(())
}

/// Fails on a fracture of `drawing` whose body no crack can cut alone: the drawing outside parts
/// breaking while it moves as more than one body or holds an inside, or a part breaking while it
/// bends, swings on a hinge, holds a part moving on its own, lies within the drawing's inside or
/// holds it.
fn check_fractures(
    drawing: &Drawing<'_>,
    regions: &BTreeMap<Option<String>, Region>,
) -> Result<(), MechanicsError> {
    let (info, mechanics) = (drawing.info, drawing.mechanics);
    if mechanics.fracture.is_some() {
        if regions.len() > 1 || regions[&None].bodies.len() > 1 {
            return Err(MechanicsError::FractureJointed);
        }
        if info.inside.is_some() && drawing.piece.is_none() {
            return Err(MechanicsError::FractureContainer);
        }
    }
    let outline = info
        .inside
        .as_ref()
        .map(|inside| shape_outline(inside, info.view_box));
    for part in &info.parts {
        if mechanics.fracture_of(Some(&part.name)).is_none()
            || drawing
                .absent
                .iter()
                .any(|gone| nested(info, &part.name, gone))
        {
            continue;
        }
        let moving = regions
            .keys()
            .flatten()
            .any(|other| *other != part.name && nested(info, other, &part.name));
        if part.spine.is_some() || mechanics.hinge_of(&part.name).is_some() || moving {
            return Err(MechanicsError::PartFractureJointed(part.name.clone()));
        }
        let Some(outline) = &outline else {
            continue;
        };
        if part
            .bounds
            .corners()
            .into_iter()
            .chain([part.bounds.center()])
            .any(|corner| inside([outline.as_slice()], corner))
        {
            return Err(MechanicsError::PartFractureInside(part.name.clone()));
        }
        let bounds = part.bounds;
        if outline.iter().all(|point| {
            (bounds.x..=bounds.x + bounds.width).contains(&point.x)
                && (bounds.y..=bounds.y + bounds.height).contains(&point.y)
        }) {
            return Err(MechanicsError::PartFractureContainer(part.name.clone()));
        }
    }
    Ok(())
}

/// Whether `point` lies inside the runs `runs` by the even-odd rule, each closed.
pub(crate) fn inside<'a>(runs: impl IntoIterator<Item = &'a [Point]>, point: Point) -> bool {
    let mut crossings = false;
    for run in runs {
        for (index, start) in run.iter().enumerate() {
            let end = run[(index + 1) % run.len()];
            if (start.y > point.y) != (end.y > point.y)
                && point.x < start.x + (point.y - start.y) / (end.y - start.y) * (end.x - start.x)
            {
                crossings = !crossings;
            }
        }
    }
    crossings
}

/// The point of the segment from `start` to `end` nearest `point`.
fn nearest_to(point: Point, start: Point, end: Point) -> Point {
    let (along_x, along_y) = (end.x - start.x, end.y - start.y);
    let span = along_x * along_x + along_y * along_y;
    let fraction = if span > 0.0 {
        (((point.x - start.x) * along_x + (point.y - start.y) * along_y) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    Point::new(start.x + along_x * fraction, start.y + along_y * fraction)
}

/// Distance from `point` to the segment from `start` to `end`.
pub(crate) fn distance_to(point: Point, start: Point, end: Point) -> f64 {
    point.distance(nearest_to(point, start, end))
}

/// Whether `point` lies within `reach` of the outline `runs`, each closing when it says so.
pub(crate) fn near(runs: &[(Vec<Point>, bool)], point: Point, reach: f64) -> bool {
    runs.iter().any(|(run, closed)| {
        let closing = (*closed && run.len() > 2).then(|| (run[run.len() - 1], run[0]));
        run.windows(2)
            .map(|pair| (pair[0], pair[1]))
            .chain(closing)
            .any(|(start, end)| within(point, nearest_to(point, start, end), reach))
    })
}

/// `run` with corners added so no side is longer than `longest`.
pub(crate) fn densified(run: &[Point], closed: bool, longest: f64) -> Vec<Point> {
    let mut points = Vec::with_capacity(run.len());
    let closing = closed.then(|| (run[run.len() - 1], run[0]));
    for (start, end) in run.windows(2).map(|pair| (pair[0], pair[1])).chain(closing) {
        let pieces = (start.distance(end) / longest).ceil().clamp(1.0, 64.0);
        let mut piece = 0.0;
        while piece < pieces {
            let fraction = piece / pieces;
            points.push(Point::new(
                start.x + (end.x - start.x) * fraction,
                start.y + (end.y - start.y) * fraction,
            ));
            piece += 1.0;
        }
    }
    if !closed && let Some(last) = run.last() {
        points.push(*last);
    }
    points
}

/// Whether part `name` of `info` is drawn in part `ancestor`, or is it.
pub(crate) fn nested(info: &AssetInfo, name: &str, ancestor: &str) -> bool {
    let mut current = Some(name);
    while let Some(part) = current {
        if part == ancestor {
            return true;
        }
        current = info.part(part).and_then(|part| part.within.as_deref());
    }
    false
}

/// Builds the bodies and joints of `drawing` into `world`.
///
/// Each part with a spine becomes a chain of segments, each hinged part or part some step cuts
/// free a body on its pivot, and the drawing outside parts the root, its own spine cut alike. Every
/// other part is welded to the body it is drawn in.
#[expect(
    clippy::too_many_lines,
    reason = "one pass from painted samples to set joints"
)]
pub(crate) fn rig(world: &mut World, drawing: &Drawing<'_>) -> Result<Rig, MechanicsError> {
    let Drawing {
        info,
        shapes,
        mechanics,
        placement,
        separate,
        absent,
        instance,
        piece,
    } = *drawing;
    validate(mechanics, info)?;
    let scale = placement.stretch();
    let (base, first_joint) = (world.bodies.len(), world.joints.len());
    let mut regions: BTreeMap<Option<String>, Region> = BTreeMap::new();
    let mut next = base;
    let mut region = |spine: Option<Vec<Point>>| {
        let spine = spine.map(|points| Spine::new(points, scale));
        let count = spine.as_ref().map_or(1, |spine| spine.segments);
        let bodies = (next..next + count).collect();
        next += count;
        Region {
            spine,
            bodies,
            base: None,
        }
    };
    regions.insert(None, region(info.spine.clone()));
    for part in &info.parts {
        if (part.spine.is_some()
            || mechanics.hinge_of(&part.name).is_some()
            || separate.contains(&part.name)
            || mechanics.fracture_of(Some(&part.name)).is_some())
            && !absent.iter().any(|gone| nested(info, &part.name, gone))
        {
            regions.insert(Some(part.name.clone()), region(part.spine.clone()));
        }
    }
    check_fractures(drawing, &regions)?;
    let count = next - base;
    let mut rig = Rig {
        drawing: placement,
        regions,
        carriers: BTreeMap::new(),
        anchor: None,
        joints: BTreeMap::new(),
        bodies: base..next,
        pins: first_joint..first_joint,
        overloaded: Vec::new(),
    };
    // Body each part is drawn in, at its pivot.
    let holder = |rig: &Rig, carriers: &BTreeMap<String, usize>, part: &str| {
        let pivot = info.part(part).map_or(info.pivot, |part| part.pivot);
        match info.part(part).and_then(|part| part.within.clone()) {
            Some(within) if rig.regions.contains_key(&Some(within.clone())) => {
                rig.regions[&Some(within)].body_at(pivot)
            }
            Some(within) => carriers[&within],
            None => rig.regions[&None].body_at(pivot),
        }
    };
    let mut carriers = BTreeMap::new();
    for part in &info.parts {
        let carrier = match rig.regions.get(&Some(part.name.clone())) {
            Some(region) => region.bodies[0],
            None => holder(&rig, &carriers, &part.name),
        };
        carriers.insert(part.name.clone(), carrier);
    }
    rig.carriers = carriers;

    let mut masses = vec![Samples::default(); count];
    let mut widths: BTreeMap<Option<String>, Vec<(f64, f64)>> = BTreeMap::new();
    let mut hulls: Vec<Vec<Vec<Point>>> = vec![Vec::new(); count];
    let mut fills: Vec<Vec<Vec<Point>>> = vec![Vec::new(); count];
    let placed_piece: Option<Vec<Point>> =
        piece.map(|piece| piece.iter().map(|point| placement.apply(*point)).collect());
    let piece_bounds =
        piece.and_then(|piece| crate::geom::Rect::from_points(piece.iter().copied()));
    // Local index of the body following the keys, with the shapes it paints some of and the
    // samples of what it paints.
    let keyed = mechanics.hold.is_none().then(|| rig.root() - base);
    let root_spine = keyed
        .and_then(|_| rig.regions[&None].spine.clone())
        .map(Rc::new);
    let mut shares: Vec<(Rc<Paint>, Share)> = Vec::new();
    let mut samples: Vec<Point> = Vec::new();
    for shape in shapes {
        let runs: Vec<(Vec<Point>, bool)> = shape
            .runs
            .iter()
            .map(|(run, closed)| {
                (
                    run.iter()
                        .map(|point| shape.transform.apply(*point))
                        .collect(),
                    *closed,
                )
            })
            .collect();
        let half = shape.stroke * shape.transform.stretch() / 2.0;
        let painted = Rc::new(Paint::new(runs, shape.filled, half));
        let Some(bounds) = crate::geom::Rect::from_points(
            painted
                .runs()
                .iter()
                .flat_map(|(run, _)| run.iter().copied()),
        ) else {
            continue;
        };
        let (mut left, mut top) = (bounds.x - half, bounds.y - half);
        let (mut right, mut bottom) = (bounds.right() + half, bounds.bottom() + half);
        if let Some(within) = piece_bounds {
            (left, top) = (
                libm::fmaximum_num(left, within.x),
                libm::fmaximum_num(top, within.y),
            );
            (right, bottom) = (
                libm::fminimum_num(right, within.right()),
                libm::fminimum_num(bottom, within.bottom()),
            );
        }
        let (width, height) = (right - left, bottom - top);
        let mut spacing = libm::fmaximum_num(
            libm::fminimum_num(width, height) / CELLS_ACROSS,
            libm::fmaximum_num(width, height) / 400.0,
        );
        if spacing <= 0.0 {
            continue;
        }
        spacing = libm::fmaximum_num(spacing, (width * height / MOST_CELLS).sqrt());
        let density = mechanics.density_of(shape.part.as_deref());
        let own_region = rig.regions.contains_key(&shape.part);
        let share = keyed.and_then(|root| match &shape.part {
            Some(name) if !own_region => (rig.carriers[name] - base == root).then_some(Share::All),
            Some(_) => None,
            None => Some(
                root_spine
                    .clone()
                    .map_or(Share::All, |spine| Share::Segment(spine, 0)),
            ),
        });
        let cell = spacing * spacing;
        let offsets = |extent: f64| {
            (0..)
                .map(move |index| (real(index) + 0.5) * spacing)
                .take_while(move |offset| *offset < extent)
        };
        for y in offsets(height).map(|offset| top + offset) {
            for x in offsets(width).map(|offset| left + offset) {
                let point = Point::new(x, y);
                if painted.covers(point) && piece.is_none_or(|piece| inside([piece], point)) {
                    let body = rig.owner(&shape.part, point) - base;
                    if keyed == Some(body) && painted.covers_deep(point, SAMPLE_DEPTH * spacing) {
                        samples.push(placement.apply(point));
                    }
                    let area = cell * scale * scale;
                    let mass = density * area;
                    let placed = placement.apply(point);
                    let entry = &mut masses[body];
                    entry.mass += mass;
                    entry.moment = Point::new(
                        entry.moment.x + mass * placed.x,
                        entry.moment.y + mass * placed.y,
                    );
                    entry.spread += mass * (placed.x * placed.x + placed.y * placed.y + area / 6.0);
                    entry.area += area;
                    if own_region && let Some(spine) = &rig.regions[&shape.part].spine {
                        widths
                            .entry(shape.part.clone())
                            .or_default()
                            .push((spine.arc(point), cell));
                    }
                }
            }
        }
        if let Some(share) = share {
            shares.push((Rc::clone(&painted), share));
        }
        let longest = rig.regions[&shape.part.clone().filter(|_| own_region)]
            .spine
            .as_ref()
            .map_or(f64::INFINITY, |spine| spine.step() / 4.0);
        // Convex outline of `points`, cut to the piece when the body is one, absent when it
        // encloses nothing.
        let outline = |mut points: Vec<Point>| {
            convex_hull(&mut points);
            if let Some(within) = &placed_piece {
                points = intersection(&points, within);
            }
            (points.len() >= 3).then_some(points)
        };
        for (run, closed) in painted.runs() {
            let mut grouped: BTreeMap<usize, Vec<Point>> = BTreeMap::new();
            let mut filled: BTreeMap<usize, Vec<Point>> = BTreeMap::new();
            for point in densified(run, *closed, longest) {
                let body = rig.owner(&shape.part, point) - base;
                if shape.filled {
                    filled.entry(body).or_default().push(placement.apply(point));
                }
                let points = grouped.entry(body).or_default();
                if half > 0.0 {
                    points.extend((0..8).map(|step| {
                        let angle = real(step) * TAU / 8.0;
                        placement.apply(Point::new(
                            point.x + half * libm::cos(angle),
                            point.y + half * libm::sin(angle),
                        ))
                    }));
                } else {
                    points.push(placement.apply(point));
                }
            }
            for (body, points) in grouped {
                hulls[body].extend(outline(points));
            }
            for (body, points) in filled {
                fills[body].extend(outline(points));
            }
        }
    }
    for (part, region) in &rig.regions {
        if mechanics.fracture_of(part.as_deref()).is_some()
            && super::fracture::painted(&hulls[region.bodies[0] - base]) <= 0.0
        {
            return Err(part.clone().map_or(
                MechanicsError::FractureEmpty,
                MechanicsError::PartFractureEmpty,
            ));
        }
    }

    // Where each body sits when nothing is painted on it.
    let mut fallback = vec![placement.apply(info.pivot); count];
    for (key, region) in &rig.regions {
        let pivot = key
            .as_deref()
            .and_then(|name| info.part(name))
            .map_or(info.pivot, |part| part.pivot);
        for (segment, body) in region.bodies.iter().enumerate() {
            fallback[body - base] = placement.apply(region.spine.as_ref().map_or(pivot, |spine| {
                spine.at((real(segment) + 0.5) * spine.step())
            }));
        }
    }
    let floor = mechanics.density_of(None) * scale * scale * 1e-3;
    for (local, mass) in masses.iter().enumerate() {
        let (total, centre, inertia) = if mass.mass > floor {
            let centre = Point::new(mass.moment.x / mass.mass, mass.moment.y / mass.mass);
            let inertia = mass.spread - mass.mass * (centre.x * centre.x + centre.y * centre.y);
            (
                mass.mass,
                centre,
                libm::fmaximum_num(inertia, mass.mass * 1e-6),
            )
        } else {
            (floor, fallback[local], floor)
        };
        let centred = |outlines: Vec<Vec<Point>>| -> Vec<Vec<Point>> {
            outlines
                .into_iter()
                .map(|outline| {
                    outline
                        .into_iter()
                        .map(|point| Point::new(point.x - centre.x, point.y - centre.y))
                        .collect()
                })
                .collect()
        };
        let hulls = centred(std::mem::take(&mut hulls[local]));
        let mut body = Body::new(
            total,
            inertia,
            centre,
            Placing {
                position: centre,
                angle: 0.0,
            },
            hulls,
        );
        body.group = instance;
        body.instance = instance;
        body.gravity = mechanics.gravity;
        body.friction = mechanics.friction;
        body.restitution = mechanics.restitution;
        body.area = mass.area;
        body.fills = centred(std::mem::take(&mut fills[local]));
        if keyed == Some(local) && !shares.is_empty() {
            body.solid = Solid::new(
                placement,
                centre,
                std::mem::take(&mut shares),
                piece.map(Rc::from),
                std::mem::take(&mut samples),
            )
            .map(Rc::new);
        }
        world.bodies.push(body);
    }
    for (key, region) in &rig.regions {
        if mechanics.fracture_of(key.as_deref()).is_some() {
            for &body in &region.bodies {
                world.bodies[body].breakable = true;
            }
        }
    }

    // Mean width in scene units of what region `key` paints around `arc` along its spine of
    // length `length`, cut into segments of `step`.
    let width_at = |key: &Option<String>, arc: f64, step: f64, length: f64| {
        let band = libm::fmaximum_num(step / 2.0, 1e-9);
        let samples = widths.get(key).map_or(&[][..], Vec::as_slice);
        let area: f64 = samples
            .iter()
            .filter(|(at, _)| (at - arc).abs() <= band)
            .map(|(_, area)| area)
            .sum();
        let span = libm::fminimum_num(arc + band, length) - libm::fmaximum_num(arc - band, 0.0);
        let width = if area > 0.0 && span > 0.0 {
            area / span
        } else {
            let total: f64 = samples.iter().map(|(_, area)| area).sum();
            if total > 0.0 && length > 0.0 {
                total / length
            } else {
                1.0
            }
        };
        width * scale
    };

    let pinned = |parent: usize, child: usize, at: Point, bodies: &[Body]| {
        Joint::pin(
            parent,
            child,
            Point::new(at.x - bodies[parent].drawn.x, at.y - bodies[parent].drawn.y),
            Point::new(at.x - bodies[child].drawn.x, at.y - bodies[child].drawn.y),
        )
    };
    let mut springs: Vec<(usize, Point, Spring)> = Vec::new();
    // Joints along each spine that bends, from its foot.
    let mut spines: Vec<Vec<usize>> = Vec::new();
    let keys: Vec<Option<String>> = rig.regions.keys().cloned().collect();
    for key in keys {
        let part = key.as_deref();
        let spine_step = rig.regions[&key].spine.as_ref().map(Spine::step);
        let length = rig.regions[&key].spine.as_ref().map_or(0.0, Spine::length);
        let modulus = mechanics.modulus_of(part);
        let strain = mechanics.yield_strain_of(part);
        let hardening = mechanics.hardening_of(part);
        let bodies = rig.regions[&key].bodies.clone();
        let mut along = Vec::new();
        if let Some(name) = part {
            let pivot = info.part(name).map_or(info.pivot, |part| part.pivot);
            let parent = holder(&rig, &rig.carriers, name);
            let at = placement.apply(pivot);
            let spring = match (mechanics.hinge_of(name), spine_step) {
                (Some(hinge), _) => Spring::Ring {
                    ring: hinge.ring,
                    yield_angle: hinge.yield_angle.map_or(f64::INFINITY, f64::to_radians),
                },
                (None, Some(step)) => Spring::Beam {
                    width: width_at(&key, 0.0, step, length),
                    step: step * scale,
                    modulus,
                    strain,
                    hardening,
                },
                (None, None) => Spring::Rigid,
            };
            let joint = world.joints.len();
            world
                .joints
                .push(pinned(parent, bodies[0], at, &world.bodies));
            if matches!(spring, Spring::Beam { .. }) {
                along.push(joint);
            }
            springs.push((joint, at, spring));
            rig.joints.insert(name.to_owned(), joint);
            rig.regions
                .get_mut(&key)
                .expect("each key names a region")
                .base = Some(joint);
        }
        if let (Some(step), Some(spine)) = (spine_step, rig.regions[&key].spine.clone()) {
            for (segment, pair) in bodies.windows(2).enumerate() {
                let arc = real(segment + 1) * step;
                let at = placement.apply(spine.at(arc));
                let joint = world.joints.len();
                world
                    .joints
                    .push(pinned(pair[0], pair[1], at, &world.bodies));
                springs.push((
                    joint,
                    at,
                    Spring::Beam {
                        width: width_at(&key, arc, step, length),
                        step: step * scale,
                        modulus,
                        strain,
                        hardening,
                    },
                ));
                along.push(joint);
                rig.joints.insert(
                    format!("{}:{}", part.unwrap_or_default(), segment + 1),
                    joint,
                );
            }
        }
        if !along.is_empty() {
            spines.push(along);
        }
    }

    let parents: Vec<(usize, usize)> = springs
        .iter()
        .map(|(joint, _, _)| (world.joints[*joint].parent, world.joints[*joint].child))
        .collect();
    // Bodies each body carries through the joints below it, itself first.
    let below: Vec<Vec<usize>> = (base..base + count)
        .map(|body| {
            let mut found = vec![body];
            let mut next = 0;
            while let Some(&current) = found.get(next) {
                found.extend(
                    parents
                        .iter()
                        .filter(|(parent, _)| *parent == current)
                        .map(|(_, child)| *child),
                );
                next += 1;
            }
            found
        })
        .collect();
    let gravity = mechanics.gravity;
    // Torque gravity turns the bodies `carried` by about `at`, clockwise on screen, and their
    // moment of inertia about it.
    let load = |carried: &[usize], at: Point, bodies: &[Body]| {
        carried.iter().fold((0.0, 0.0), |(torque, inertia), &body| {
            let body = &bodies[body];
            let (across, down) = (body.drawn.x - at.x, body.drawn.y - at.y);
            (
                torque + body.mass * gravity * across,
                inertia + body.inertia + body.mass * (across * across + down * down),
            )
        })
    };
    let names: BTreeMap<usize, String> = rig
        .joints
        .iter()
        .map(|(name, joint)| (*joint, name.clone()))
        .collect();
    if mechanics.hold.is_none() {
        let root = rig.root();
        world.bodies[root].keyed = Some(Rc::default());
    }
    // Where each sprung joint sits and how stiff it is.
    let mut sprung: BTreeMap<usize, (Point, f64)> = BTreeMap::new();
    for (joint, at, spring) in springs {
        let child = world.joints[joint].child;
        let (torque, inertia) = load(&below[child - base], at, &world.bodies);
        let hinged = matches!(spring, Spring::Ring { .. });
        let (stiffness, yield_angle, hardening) = match spring {
            Spring::Beam {
                width,
                step,
                modulus,
                strain,
                hardening,
            } => (
                modulus * (width * width * width) / 12.0 / libm::fmaximum_num(step, 1e-9),
                2.0 * strain * step / libm::fmaximum_num(width, 1e-9),
                hardening / (1.0 - hardening),
            ),
            Spring::Ring { ring, yield_angle } => {
                let turn = TAU * ring;
                (inertia * (turn * turn), yield_angle, 0.0)
            }
            Spring::Rigid => continue,
        };
        sprung.insert(joint, (at, stiffness));
        let entry = &mut world.joints[joint];
        entry.compliance = 1.0 / stiffness;
        if hinged {
            entry.damping = 2.0 * mechanics.damping * (stiffness * inertia).sqrt();
        }
        entry.yield_angle = yield_angle;
        entry.hardening = hardening;
        let elastic = torque / stiffness;
        entry.set = if elastic.abs() > yield_angle {
            rig.overloaded.push(names[&joint].clone());
            -elastic.signum() * yield_angle
        } else {
            -elastic
        };
        entry.rest = entry.set;
    }
    // A spine's joints share the damping of its lowest swing in proportion to their stiffness.
    for joints in &spines {
        let rate = swing(joints, &sprung, &below, base, world);
        for joint in joints {
            world.joints[*joint].damping = 2.0 * mechanics.damping * sprung[joint].1 / rate;
        }
    }

    let pivot = placement.apply(info.pivot);
    if let Some(hold) = mechanics.hold {
        let everything: Vec<usize> = (base..base + count).collect();
        let total: f64 = everything.iter().map(|&body| world.bodies[body].mass).sum();
        let (torque, inertia) = load(&everything, pivot, &world.bodies);
        let anchor = world.bodies.len();
        let mut body = Body::new(
            1.0,
            1.0,
            pivot,
            Placing {
                position: pivot,
                angle: 0.0,
            },
            Vec::new(),
        );
        body.group = instance;
        body.instance = instance;
        body.keyed = Some(Rc::default());
        world.bodies.push(body);
        let root = rig.root();
        let mut joint = pinned(anchor, root, pivot, &world.bodies);
        let turn = TAU * hold.ring;
        let rate = turn * turn;
        let (linear, angular) = (total * rate, inertia * rate);
        joint.linear_compliance = 1.0 / linear;
        joint.linear_damping = 2.0 * hold.damping * (linear * total).sqrt();
        joint.offset = Point::new(0.0, -total * gravity / linear);
        joint.compliance = 1.0 / angular;
        joint.damping = 2.0 * hold.damping * (angular * inertia).sqrt();
        joint.set = -torque / angular;
        joint.rest = joint.set;
        world.joints.push(joint);
        rig.anchor = Some(anchor);
    }
    rig.bodies.end = world.bodies.len();
    rig.pins.end = world.joints.len();
    Ok(rig)
}

/// Radians per second of the lowest swing of the spine bending at `joints`, from its foot, by
/// Rayleigh's quotient on the shape it bends to under the loads of what it carries turning about
/// its foot. `sprung` gives where each joint sits and how stiff it is, and `below` the bodies each
/// body of the drawing carries, from body `base`.
fn swing(
    joints: &[usize],
    sprung: &BTreeMap<usize, (Point, f64)>,
    below: &[Vec<usize>],
    base: usize,
    world: &World,
) -> f64 {
    let foot = sprung[&joints[0]].0;
    let carried = |joint: usize| &below[world.joints[joint].child - base];
    let bends: Vec<f64> = joints
        .iter()
        .map(|&joint| {
            let (at, stiffness) = sprung[&joint];
            let moment: f64 = carried(joint)
                .iter()
                .map(|&body| {
                    let body = &world.bodies[body];
                    body.inertia
                        + body.mass
                            * ((body.drawn.x - at.x) * (body.drawn.x - foot.x)
                                + (body.drawn.y - at.y) * (body.drawn.y - foot.y))
                })
                .sum();
            moment / stiffness
        })
        .collect();
    let potential: f64 = joints
        .iter()
        .zip(&bends)
        .map(|(joint, bend)| sprung[joint].1 * bend * bend)
        .sum();
    let kinetic: f64 = carried(joints[0])
        .iter()
        .map(|&index| {
            let body = &world.bodies[index];
            let (mut across, mut down, mut turn) = (0.0, 0.0, 0.0);
            for (&joint, bend) in joints.iter().zip(&bends) {
                if carried(joint).contains(&index) {
                    let at = sprung[&joint].0;
                    across -= bend * (body.drawn.y - at.y);
                    down += bend * (body.drawn.x - at.x);
                    turn += bend;
                }
            }
            body.mass * (across * across + down * down) + body.inertia * turn * turn
        })
        .sum();
    (potential / kinetic).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_shape_rigging_terminates() {
        use crate::asset::{Asset, SvgAsset, drawn_shapes};

        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let asset = SvgAsset::parse(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<rect x="1e17" y="0" width="12" height="12" fill="role:ink"/>
<rect x="0" y="1e17" width="12" height="12" fill="role:ink"/></svg>"#,
            )
            .expect("The drawing parses.");
            let mut world = World::default();
            let rigged = rig(
                &mut world,
                &Drawing {
                    info: asset.info(),
                    shapes: &drawn_shapes(&asset.render()),
                    mechanics: &Mechanics::default(),
                    placement: Affine::default(),
                    separate: &BTreeSet::new(),
                    absent: &BTreeSet::new(),
                    instance: 0,
                    piece: None,
                },
            )
            .is_ok();
            sender.send(rigged).ok();
        });
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(10))
                .is_ok(),
            "rigging never ends"
        );
    }

    #[test]
    fn a_spine_bent_at_one_joint_turns_evenly_between_the_middles_of_the_segments_it_joins() {
        let spine = Spine::new(vec![Point::new(0.0, 0.0), Point::new(40.0, 0.0)], 1.0);
        assert_eq!(spine.segments, 4);
        assert_eq!(spine.segment(39.0), 3);
        assert!((spine.arc(Point::new(25.0, 3.0)) - 25.0).abs() < 1e-9);
        let turned = Affine::translate(20.0, 0.0)
            .then(&Affine::rotate(30.0))
            .then(&Affine::translate(-20.0, 0.0));
        let place = |segment: usize| {
            if segment < 2 {
                Affine::default()
            } else {
                turned
            }
        };
        let bent = spine.bent(place, None);
        let heading = |arc: f64| bent.frame(arc).1.to_degrees();
        for (arc, expected) in [
            (5.0, 0.0),
            (15.0, 0.0),
            (20.0, 15.0),
            (22.5, 22.5),
            (25.0, 30.0),
            (40.0, 30.0),
        ] {
            assert!(
                (heading(arc) - expected).abs() < 1e-9,
                "{arc} heads {}",
                heading(arc)
            );
        }
        let middle = turned.apply(Point::new(25.0, 0.0));
        assert!(bent.frame(25.0).0.distance(middle) < 1e-9);
        assert!(bent.frame(15.0).0.distance(Point::new(15.0, 0.0)) < 1e-9);
        assert!(bent.frame(0.0).0.distance(Point::new(0.0, 0.0)) < 1e-9);
        assert!(
            bent.frame(40.0)
                .0
                .distance(turned.apply(Point::new(40.0, 0.0)))
                < 1e-9
        );
        let radius = 10.0 / 30.0_f64.to_radians();
        let cut = radius * (1.0 / libm::cos(15.0_f64.to_radians()) - 1.0);
        let near_joint = bent.frame(20.0).0.distance(Point::new(20.0, 0.0));
        assert!(
            (near_joint - cut).abs() < 0.05,
            "{near_joint} from the joint, not {cut}"
        );
    }

    #[test]
    fn a_spine_held_at_its_start_leaves_it_along_its_holder_and_turns_by_the_middle_of_its_first_segment()
     {
        let spine = Spine::new(vec![Point::new(0.0, 0.0), Point::new(40.0, 0.0)], 1.0);
        let turned = Affine::rotate(20.0);
        let bent = spine.bent(|_| turned, Some(Affine::default()));
        let heading = |arc: f64| bent.frame(arc).1.to_degrees();
        for (arc, expected) in [(0.0, 0.0), (2.5, 10.0), (5.0, 20.0), (30.0, 20.0)] {
            assert!(
                (heading(arc) - expected).abs() < 1e-9,
                "{arc} heads {}",
                heading(arc)
            );
        }
        assert!(bent.frame(0.0).0.distance(Point::new(0.0, 0.0)) < 1e-9);
        assert!(
            bent.frame(5.0)
                .0
                .distance(turned.apply(Point::new(5.0, 0.0)))
                < 1e-9
        );
        let free = spine.bent(|_| turned, None);
        assert!((free.frame(0.0).1.to_degrees() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn a_spine_drawn_with_a_repeated_corner_measures_and_places_along_its_drawn_line() {
        let spine = Spine::new(
            vec![
                Point::new(0.0, 0.0),
                Point::new(0.0, 0.0),
                Point::new(20.0, 0.0),
                Point::new(20.0, 20.0),
            ],
            1.0,
        );
        assert!(spine.arc(Point::new(-3.0, 4.0)).abs() < 1e-9);
        assert!((spine.arc(Point::new(5.0, -1.0)) - 5.0).abs() < 1e-9);
        assert!((spine.arc(Point::new(21.0, 15.0)) - 35.0).abs() < 1e-9);
        assert_eq!(spine.at(0.0), Point::new(0.0, 0.0));
        assert_eq!(spine.at(10.0), Point::new(10.0, 0.0));
        assert_eq!(spine.at(30.0), Point::new(20.0, 10.0));
        assert_eq!(spine.at(50.0), Point::new(20.0, 20.0));
    }

    #[test]
    fn the_distance_to_a_side_collapsed_to_a_point_is_the_distance_to_that_point() {
        let corner = Point::new(1.0, 1.0);
        assert!((distance_to(Point::new(4.0, 5.0), corner, corner) - 5.0).abs() < 1e-12);
    }

    /// The stiffness of the base joint of a drawing whose part `stem` holds `stem` and bends along a
    /// spine from 120,220 up to 120,80, placed as drawn, with that spine's segment length.
    fn stem_joint(stem: &str) -> (f64, f64) {
        use crate::asset::{Asset, SvgAsset, drawn_shapes};
        let asset = SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<rect x="100" y="220" width="40" height="10" fill="role:ink"/>
<g id="part-stem">{stem}<path id="spine-stem" d="M120 220L120 80" fill="none"/></g>
</svg>"#
        ))
        .expect("The drawing parses.");
        let mut world = World::default();
        let rig = rig(
            &mut world,
            &Drawing {
                info: asset.info(),
                shapes: &drawn_shapes(&asset.render()),
                mechanics: &Mechanics::default(),
                placement: Affine::default(),
                separate: &BTreeSet::new(),
                absent: &BTreeSet::new(),
                instance: 0,
                piece: None,
            },
        )
        .expect("The drawing rigs.");
        let segment = rig.regions[&Some("stem".to_owned())]
            .spine
            .as_ref()
            .expect("The stem bends.")
            .step();
        (1.0 / world.joints[rig.joints["stem"]].compliance, segment)
    }

    /// Width of a beam of the default material of segment length `step` and stiffness `stiffness`.
    fn beam_width(stiffness: f64, step: f64) -> f64 {
        libm::cbrt(stiffness * 12.0 * step / Mechanics::default().modulus)
    }

    #[test]
    fn a_bending_part_drawn_short_of_its_base_is_as_stiff_there_as_it_is_wide_on_average() {
        let (stiffness, step) =
            stem_joint(r#"<rect x="117" y="80" width="6" height="120" fill="role:ink"/>"#);
        let width = beam_width(stiffness, step);
        let average = 6.0 * 120.0 / 140.0;
        assert!(
            (width / average - 1.0).abs() < 0.1,
            "the base bends as a beam {width} wide"
        );
    }

    #[test]
    fn a_bending_part_that_draws_nothing_still_bends_as_a_beam_of_some_width() {
        let (stiffness, step) = stem_joint("");
        let width = beam_width(stiffness, step);
        assert!(
            width.is_finite() && width > 0.0,
            "the base bends as a beam {width} wide"
        );
    }

    #[test]
    fn a_body_drawn_over_a_halo_grinds_for_its_fill_whole_or_in_pieces() {
        use crate::asset::{Asset, SvgAsset, drawn_shapes};
        let asset = SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-13 -13 26 26">
<circle id="anchor-origin" cx="0" cy="0" r="1"/>
<path d="M-10 -10H10V10H-10Z" fill="role:ink" stroke="role:paper" stroke-width="5" paint-order="stroke fill"/>
</svg>"#,
        )
        .expect("The drawing parses.");
        let shapes = drawn_shapes(&asset.render());
        let filled = |piece: Option<&[Point]>| {
            let mut world = World::default();
            rig(
                &mut world,
                &Drawing {
                    info: asset.info(),
                    shapes: &shapes,
                    mechanics: &Mechanics::default(),
                    placement: Affine::default(),
                    separate: &BTreeSet::new(),
                    absent: &BTreeSet::new(),
                    instance: 0,
                    piece,
                },
            )
            .expect("The drawing rigs.");
            super::super::fracture::painted(&world.bodies[0].fills)
        };
        let left = [
            Point::new(-13.0, -13.0),
            Point::new(4.0, -13.0),
            Point::new(-2.0, 13.0),
            Point::new(-13.0, 13.0),
        ];
        let right = [
            Point::new(4.0, -13.0),
            Point::new(13.0, -13.0),
            Point::new(13.0, 13.0),
            Point::new(-2.0, 13.0),
        ];
        let (whole, left, right) = (filled(None), filled(Some(&left)), filled(Some(&right)));
        assert!((whole - 400.0).abs() < 1e-9, "the whole fills {whole}");
        assert!((left - 220.0).abs() < 1e-9, "the left piece fills {left}");
        assert!(
            (right - 180.0).abs() < 1e-9,
            "the right piece fills {right}"
        );
    }
}
