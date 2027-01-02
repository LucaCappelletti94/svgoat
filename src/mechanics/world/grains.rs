//! Grains among the bodies of the world, spinning discs pushed apart where they touch, held by
//! the inside of their container, pushing back on the bodies they meet and asleep once still.

use core::f64::consts::PI;

use super::{
    Body, Container, Placing, World, cross, dot, inward_side, length, minus, nearest_on, normals,
    plus, scaled, signed_area, turned, wind,
};
use crate::geom::{Point, nearest, within};
use crate::mechanics::rig::inside;

/// What a stirred liquid that takes up a mass of grains offers them as a frame ends.
pub(crate) struct Absorption {
    /// Container holding the liquid among the world's.
    pub(crate) container: usize,
    /// Instance of the mass of grains it takes up.
    pub(crate) mass: usize,
    /// Seconds a grain of the mean area of the mass moves under the liquid before it goes in.
    pub(crate) seconds: f64,
    /// Corners in the scene of a polygon whose overlap with the inside is the liquid.
    pub(crate) covering: Vec<Point>,
    /// Unit vector in the scene from the straight surface of the liquid into it.
    pub(crate) down: Point,
}

/// Share of the sum of their radii two grains of a mass under a liquid may lie apart for one to
/// lie over the other, keeping the liquid from it.
const OVER_REACH: f64 = 1.25;

/// Least share of the distance between two grains that one rises over the other, against the
/// liquid's pull, for it to lie over the other.
const OVER_SLOPE: f64 = 0.5;

/// Least share of its gravity along which a grain touches a body for the grain to lie under the
/// body.
const UNDER_SLOPE: f64 = 0.3;

/// Scene units per second by which a grain is pushed out of what it overlaps at most.
const GRAIN_PUSH_OUT: f64 = 1000.0;

/// Share of its radius within which a grain stays to count as still.
const STILL_SHARE: f64 = 0.05;

/// Seconds a grain stays still before it falls asleep.
const SECONDS_STILL_BEFORE_SLEEP: f64 = 0.1;

/// Speed in scene units per second of a grain or wall meeting a sleeping grain that wakes it.
const WAKING_SPEED: f64 = 10.0;

/// Degrees the pull on the grains of a container turns in its frame that wake them.
const WAKING_TURN_DEGREES: f64 = 1.0;

/// Share of the pull on the grains of a container by which it changes in its frame, or of the
/// gravity on a grain by which a wind pushes it, that wakes them.
const WAKING_PULL_SHARE: f64 = 0.1;

/// Share of the radius of a sleeping grain by which something overlapping it wakes it.
const WAKING_DEPTH_SHARE: f64 = 0.1;

/// Scene units per second a touch may give a grain at most as a substep starts, from what it bore
/// in the last one. A grain pinched between two bodies would otherwise be thrown by what built up
/// on one side as the other lets go.
const MOST_KEPT: f64 = 100.0;

/// Share of its inverse mass with which the lower of two overlapping grains gives way.
const LOWER_SHARE: f64 = 0.2;

/// Share of the friction between a grain and what it rolls on that resists its rolling, as a
/// share of how hard it presses.
const ROLLING_SHARE: f64 = 0.1;

/// Share of the sum of two radii by which grains further apart are still looked at as maybe
/// touching, beside how far they move over a frame.
const PAIR_MARGIN: f64 = 0.25;

/// Factor by which the square of a distance to a line has to pass that of a reach for rounding not
/// to matter.
const LINE_SLACK: f64 = 1.0 + 1e-6;

const ROOM_IN_RADII: f64 = 0.25;

const ROOM_IN_FRAMES: f64 = 2.0;

/// One grain.
#[derive(Debug, Clone)]
pub(crate) struct Grain {
    pub(crate) position: Point,
    previous: Point,
    /// Where it lay, in the frame it falls asleep in, when it last moved off.
    anchor: Point,
    /// Scene units per second.
    pub(crate) velocity: Point,
    /// Radians per second it turns at, not drawn.
    spin: f64,
    pub(crate) radius: f64,
    pub(crate) mass: f64,
    pub(crate) gravity: f64,
    pub(crate) friction: f64,
    /// Area wind pushes on, in square scene units.
    pub(crate) area: f64,
    /// Instance of the mass it belongs to, for wind.
    pub(crate) instance: usize,
    /// Seconds from which it is in the world.
    pub(crate) from: f64,
    /// Seconds at which a liquid took it up, from which it is out of the world, absent while no
    /// liquid has.
    pub(crate) taken: Option<f64>,
    /// Seconds it moved while a liquid that takes it up covered it.
    stirred: f64,
    /// Container whose inside holds it.
    pub(crate) contained: Option<usize>,
    /// Whether it is in the world, its container decided.
    arrived: bool,
    /// Seconds it stayed near where it lay.
    still: f64,
    /// Scene units per second it moved at since it last moved off where it lay, or at the end of the
    /// last frame as it moves off, in the frame of its container, which unlike its velocity
    /// leaves out how it shakes in place.
    pace: f64,
    /// Where it lies while asleep, as an offset from the centre of mass as drawn of its
    /// container's body, or in the scene when it lies loose.
    asleep: Option<Point>,
}

impl Grain {
    /// A grain at rest at `position`.
    pub(crate) fn new(position: Point, radius: f64, mass: f64) -> Self {
        Self {
            position,
            previous: position,
            anchor: position,
            velocity: Point::default(),
            spin: 0.0,
            radius,
            mass,
            gravity: 0.0,
            friction: 0.0,
            area: 0.0,
            instance: 0,
            from: 0.0,
            taken: None,
            stirred: 0.0,
            contained: None,
            arrived: false,
            still: 0.0,
            pace: 0.0,
            asleep: None,
        }
    }

    /// Whether it lies asleep.
    pub(crate) fn sleeping(&self) -> bool {
        self.asleep.is_some()
    }

    /// Whether it is in the world at `time`, come in and not yet taken up.
    pub(crate) fn present(&self, time: f64) -> bool {
        self.from <= time + 1e-9 && self.taken.is_none_or(|taken| time < taken - 1e-9)
    }

    /// Lays it asleep where it lies, carried by `carrier` when it lies in a container.
    pub(crate) fn lay_asleep(&mut self, carrier: Option<Placing>) {
        self.asleep = Some(carrier.map_or(self.position, |placing| {
            turned(minus(self.position, placing.position), -placing.angle)
        }));
    }

    fn inverse_mass(&self) -> f64 {
        if self.asleep.is_some() {
            0.0
        } else {
            1.0 / self.mass
        }
    }

    fn wake(&mut self) {
        self.asleep = None;
        self.still = 0.0;
    }

    /// Adds `impulse` to its momentum, waking it when asleep and the impulse moves it faster than
    /// it counts as at rest.
    pub(crate) fn kick(&mut self, impulse: Point) {
        let change = scaled(impulse, 1.0 / self.mass);
        if self.sleeping() && super::length(change) > self.still_speed() {
            self.wake();
        }
        self.velocity = plus(self.velocity, change);
    }

    /// Scene units per second under which it counts as at rest.
    fn still_speed(&self) -> f64 {
        STILL_SHARE * self.radius / SECONDS_STILL_BEFORE_SLEEP
    }
}

/// The placed inside holding `position` below its opening.
fn holding(insides: &[Inside], position: Point) -> Option<usize> {
    insides.iter().position(|(corners, (start, _, inward))| {
        dot(minus(position, *start), *inward) > 0.0 && inside([corners.as_slice()], position)
    })
}

/// What the container of some grains did over the last frame, to wake them when it turns or
/// shakes.
#[derive(Debug, Clone, Default)]
struct Holder {
    velocity: Point,
    /// Pull its grains felt, in its own frame, when they were last woken.
    settled: Option<Point>,
    /// Gravity on the grains it holds, the strongest when they differ.
    gravity: f64,
    /// Whether it holds a grain.
    holds: bool,
}

/// Corners of the inside of a container placed in the scene, with the ends of its opening and its
/// normal pointing inside.
type Inside = (Vec<Point>, (Point, Point, Point));

/// Corners of a wall placed in the scene, with the outward normals of its sides.
type Outline = (Vec<Point>, Vec<Point>);

/// A convex hull of a body a grain may meet over a frame.
#[derive(Debug, Clone)]
struct Wall {
    body: usize,
    hull: usize,
}

/// What a grain bore at a place it touched in the last substep.
#[derive(Debug, Clone, Copy, Default)]
struct Bearing {
    /// Impulse along the normal.
    push: f64,
    /// Impulse across the normal.
    grip: f64,
}

impl Bearing {
    /// What is kept of it for the next substep between things of generalised inverse mass
    /// `weight`.
    fn kept(self, weight: f64) -> Self {
        let most = MOST_KEPT / weight;
        if self.push <= most {
            return self;
        }
        Self {
            push: most,
            grip: self.grip * most / self.push,
        }
    }
}

/// How a grain lies to what it may touch as a substep starts.
#[derive(Debug, Clone, Copy, Default)]
struct Touch {
    /// Unit direction pushing it away, or pushing the second of two grains away.
    normal: Point,
    /// Gap along the normal, negative as they overlap.
    gap: f64,
    /// Where the body is touched, as an offset from its centre of mass.
    offset: Point,
}

/// A part of a body a grain may touch over a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Hull(usize),
    /// A side of the inside of a container.
    Inside(usize, usize),
}

/// A grain and a part of a body it may touch over a frame.
#[derive(Debug, Clone, Copy)]
struct Meeting {
    body: usize,
    side: Side,
    grain: usize,
    /// Place of its hull in `walls`.
    wall: usize,
    bearing: Bearing,
    /// Absent while the two are far apart or the grain is out of the world.
    touch: Option<Touch>,
}

impl Meeting {
    fn new(grain: usize, body: usize, side: Side, wall: usize) -> Self {
        Self {
            body,
            side,
            grain,
            wall,
            bearing: Bearing::default(),
            touch: None,
        }
    }

    fn key(&self) -> (usize, Side, usize) {
        (self.body, self.side, self.grain)
    }

    /// How its grain lies to its wall when it may reach it within `step` seconds, `placed`
    /// holding the walls and the insides, with the normals of their sides, as they lie now.
    fn touch_over(
        &self,
        grain: &Grain,
        body: &Body,
        step: f64,
        (placed, insides, inwards): (&[Outline], &[Inside], &[Vec<Point>]),
    ) -> Option<Touch> {
        let margin =
            grain.radius * PAIR_MARGIN + super::length(grain.velocity) * step + swept(body, step);
        let (normal, gap) = match self.side {
            Side::Hull(_) => {
                let (corners, outward) = &placed[self.wall];
                disc_in_hull(corners, outward, grain.position, grain.radius + margin)
                    .map(|(normal, depth)| (normal, margin - depth))
            }
            Side::Inside(..) if grain.sleeping() => None,
            Side::Inside(container, side) => {
                let (corners, (mouth, _, inward)) = &insides[container];
                let below = dot(minus(grain.position, *mouth), *inward) > 0.0;
                below
                    .then(|| off_side(corners, side, inwards[container][side], grain.position))
                    .flatten()
                    .map(|(normal, distance)| (normal, distance - grain.radius))
                    .filter(|&(_, gap)| gap <= margin)
            }
        }?;
        let at = minus(grain.position, scaled(normal, grain.radius + gap));
        Some(Touch {
            normal,
            gap,
            offset: minus(at, body.placing.position),
        })
    }
}

/// How a grain orders and bounds the pairs it is in over a frame.
#[derive(Debug, Clone, Copy, Default)]
struct Rank {
    /// Its place among the heights grains lie at, the lowest first.
    height: usize,
    reach: f64,
}

/// Where a grain lay as its neighbours were gathered.
#[derive(Debug, Clone, Copy)]
struct Gathered {
    grain: usize,
    position: Point,
    /// Distance it may move, this frame included, before they are gathered again.
    room: f64,
}

/// The grains of a world, with what stepping them keeps from frame to frame.
#[derive(Debug, Clone, Default)]
pub(crate) struct Granular {
    pub(crate) grains: Vec<Grain>,
    /// Pairs of grains that may touch over this frame, the lowest first.
    pairs: Vec<(usize, usize)>,
    /// Pairs of grains that may touch while none has used up its room, in order.
    near: Vec<(usize, usize)>,
    /// What each pair of `near` bore in the last frame.
    near_bearings: Vec<Bearing>,
    /// Pairs of `near` that may touch over this frame, each as the height of its lower grain and
    /// its place in `near`.
    levelled: Vec<(usize, usize)>,
    /// Place in `near` of each of `pairs`.
    sources: Vec<usize>,
    bearings: Vec<Bearing>,
    touches: Vec<Option<Touch>>,
    /// Where the pairs of each height go in `pairs`.
    places: Vec<usize>,
    gathered: Vec<Gathered>,
    /// Rank of each grain taking part over this frame, by grain.
    ranks: Vec<Rank>,
    /// Grains in the world over this frame, the lowest first.
    ranked: Vec<usize>,
    walls: Vec<Wall>,
    /// Grains and the parts of bodies they may touch over this frame.
    meetings: Vec<Meeting>,
    holders: Vec<Holder>,
    /// Each wall placed as this substep starts.
    placed: Vec<Outline>,
    /// The inside of each container placed as this substep starts.
    insides: Vec<Inside>,
    /// Unit normal pointing inside of each side of `insides`.
    inwards: Vec<Vec<Point>>,
    /// Grains in the world over this frame.
    taking_part: Vec<usize>,
    /// Cell of the pairing grid each grain taking part lies in, sorted by cell.
    cells: Vec<((i64, i64), usize)>,
}

/// Unit normal pushing a disc at `centre` of `radius` out of the convex `hull`, and how deep it
/// lies in, when they overlap.
fn disc_in_hull(
    hull: &[Point],
    outward: &[Point],
    centre: Point,
    radius: f64,
) -> Option<(Point, f64)> {
    let (separation, side) = (0..hull.len())
        .map(|side| (dot(minus(centre, hull[side]), outward[side]), side))
        .fold((f64::NEG_INFINITY, 0), |best, next| {
            if next.0 > best.0 { next } else { best }
        });
    if separation > radius {
        return None;
    }
    if separation <= 0.0 {
        return Some((outward[side], radius - separation));
    }
    let on = |side: usize| nearest_on(centre, hull[side], hull[(side + 1) % hull.len()]);
    let along = minus(hull[(side + 1) % hull.len()], hull[side]);
    let share = dot(minus(centre, hull[side]), along);
    // The side whose line lies furthest off is the nearest one where the centre lies over it.
    let (touched, distance) = if (0.0..=dot(along, along)).contains(&share) {
        let touched = on(side);
        (touched, touched.distance(centre))
    } else {
        nearest(centre, (0..hull.len()).map(on))?
    };
    (distance < radius && distance > 1e-12).then(|| {
        (
            scaled(minus(centre, touched), 1.0 / distance),
            radius - distance,
        )
    })
}

/// Whether the line through `start` and `end` surely lies further than `reach` from `point`.
fn line_beyond(point: Point, (start, end): (Point, Point), reach: f64) -> bool {
    let along = minus(end, start);
    let off = cross(along, minus(point, start));
    off * off > reach * reach * dot(along, along) * LINE_SLACK
}

/// Unit normal pushing the centre `centre` of a grain off side `side` of the inside `corners`, and
/// how far it lies from it, negative past it, when that side is what bounds the grain there.
/// `inward` is the normal of the side.
fn off_side(corners: &[Point], side: usize, inward: Point, centre: Point) -> Option<(Point, f64)> {
    let (start, end) = (corners[side], corners[(side + 1) % corners.len()]);
    let (along, past) = (minus(end, start), minus(centre, start));
    let depth = dot(past, inward);
    let share = dot(past, along);
    if (0.0..=dot(along, along)).contains(&share) {
        return Some((inward, depth));
    }
    if depth > 0.0 {
        let corner = minus(centre, if share < 0.0 { start } else { end });
        let distance = length(corner);
        return (distance > 1e-12).then(|| (scaled(corner, 1.0 / distance), distance));
    }
    (!inside([corners], centre)).then_some((inward, depth))
}

/// Cell of the square grid of side `cell` holding `point`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "flooring is intended, saturating far outside any scene"
)]
fn cell_of(point: Point, cell: f64) -> (i64, i64) {
    (
        (point.x / cell).floor() as i64,
        (point.y / cell).floor() as i64,
    )
}

/// Distance from its centre within which `grain` may meet something over `length` seconds.
fn reach(grain: &Grain, length: f64) -> f64 {
    grain.radius * (1.0 + PAIR_MARGIN) + super::length(grain.velocity) * length
}

/// How far any point of `body` may move over `length` seconds.
fn swept(body: &Body, length: f64) -> f64 {
    (super::length(body.velocity) + body.spin.abs() * body.reach) * length
}

/// Places the inside of each of `containers` on `bodies` into `insides`, reusing its buffers.
fn place_insides(containers: &[Container], bodies: &[Body], insides: &mut Vec<Inside>) {
    insides.resize_with(containers.len(), Default::default);
    for (container, (corners, opening)) in containers.iter().zip(insides.iter_mut()) {
        *opening = container.place(bodies, corners);
    }
}

/// Grain indices in grid cells intersecting the expanded hull bounds.
fn wall_candidates(
    cells: &[((i64, i64), usize)],
    cell: f64,
    bounds: crate::geom::Rect,
    around: f64,
) -> impl Iterator<Item = usize> + '_ {
    let (left, top) = cell_of(Point::new(bounds.x - around, bounds.y - around), cell);
    let (right, bottom) = cell_of(
        Point::new(bounds.right() + around, bounds.bottom() + around),
        cell,
    );
    let start = cells.partition_point(|((column, _), _)| *column < left);
    let end = cells.partition_point(|((column, _), _)| *column <= right);
    cells[start..end]
        .iter()
        .filter(move |((_, row), _)| *row >= top && *row <= bottom)
        .map(|(_, index)| *index)
}

impl Granular {
    /// Wakes every grain, as what they lie on may have changed.
    pub(super) fn wake_all(&mut self) {
        for grain in &mut self.grains {
            grain.wake();
        }
    }

    /// Builds the grid and returns its cell size and greatest grain reach.
    fn grid(&mut self, length: f64) -> (f64, f64) {
        let widest = self
            .taking_part
            .iter()
            .map(|&index| self.grains[index].radius)
            .fold(0.0, libm::fmaximum_num);
        let fastest = self
            .taking_part
            .iter()
            .map(|&index| super::length(self.grains[index].velocity))
            .fold(0.0, libm::fmaximum_num);
        let cell = 2.0 * widest * (1.0 + PAIR_MARGIN) + 2.0 * fastest * length;
        self.cells.clear();
        self.cells.extend(
            self.taking_part
                .iter()
                .map(|&index| (cell_of(self.grains[index].position, cell), index)),
        );
        self.cells.sort_unstable();
        let farthest = self
            .taking_part
            .iter()
            .map(|&index| reach(&self.grains[index], length))
            .fold(0.0, libm::fmaximum_num);
        (cell, farthest)
    }

    /// Whether every pair of the grains taking part that may meet over `length` seconds is still
    /// in `near`.
    fn still_near(&self, length: f64) -> bool {
        self.gathered.len() == self.taking_part.len()
            && self
                .gathered
                .iter()
                .zip(&self.taking_part)
                .all(|(gathered, &index)| {
                    let grain = &self.grains[index];
                    gathered.grain == index
                        && gathered.position.distance(grain.position)
                            + super::length(grain.velocity) * length
                            <= gathered.room
                })
    }

    /// Gathers in `near` the pairs of the grains taking part that may meet before one of them
    /// uses up its room, for frames of `length` seconds.
    fn gather(&mut self, length: f64) {
        let Self {
            grains,
            near,
            near_bearings,
            gathered,
            taking_part,
            ..
        } = self;
        let borne: Vec<((usize, usize), Bearing)> = near
            .iter()
            .copied()
            .zip(near_bearings.iter().copied())
            .filter(|(_, bearing)| bearing.push > 0.0)
            .collect();
        gathered.clear();
        gathered.extend(taking_part.iter().map(|&index| {
            let grain = &grains[index];
            Gathered {
                grain: index,
                position: grain.position,
                room: ROOM_IN_RADII * grain.radius
                    + ROOM_IN_FRAMES * super::length(grain.velocity) * length,
            }
        }));
        let mut across: Vec<(f64, f64, Point, usize)> = gathered
            .iter()
            .map(|gathered| {
                let around = reach(&grains[gathered.grain], 0.0) + gathered.room;
                let position = gathered.position;
                (position.x - around, around, position, gathered.grain)
            })
            .collect();
        across.sort_unstable_by(|one, other| one.0.total_cmp(&other.0));
        near.clear();
        for (place, &(_, around, position, index)) in across.iter().enumerate() {
            let right = position.x + around;
            for &(_, other_around, other_position, other) in across[place + 1..]
                .iter()
                .take_while(|(left, ..)| *left <= right)
            {
                if within(position, other_position, around + other_around) {
                    near.push((index.min(other), index.max(other)));
                }
            }
        }
        near.sort_unstable();
        near_bearings.clear();
        near_bearings.extend(near.iter().map(|pair| {
            borne
                .binary_search_by_key(pair, |&(pair, _)| pair)
                .map_or_else(|_| Bearing::default(), |place| borne[place].1)
        }));
    }

    /// Ranks the grains taking part by height, the lowest first and those level with each other
    /// alike.
    fn rank(&mut self, length: f64) {
        let Self {
            grains,
            taking_part,
            ranks,
            ranked,
            ..
        } = self;
        ranks.resize(grains.len(), Rank::default());
        ranked.clear();
        ranked.extend_from_slice(taking_part);
        ranked.sort_unstable_by(|&one, &other| {
            grains[other].position.y.total_cmp(&grains[one].position.y)
        });
        for (height, level) in ranked
            .chunk_by(|&one, &other| {
                grains[one]
                    .position
                    .y
                    .total_cmp(&grains[other].position.y)
                    .is_eq()
            })
            .enumerate()
        {
            for &index in level {
                ranks[index] = Rank {
                    height,
                    reach: reach(&grains[index], length),
                };
            }
        }
    }

    /// Gathers the pairs of the grains taking part that may meet over `length` seconds, the
    /// lowest first, then by their grains.
    fn pair(&mut self, length: f64) {
        self.near_bearings.fill(Bearing::default());
        for (&source, &bearing) in self.sources.iter().zip(&self.bearings) {
            self.near_bearings[source] = bearing;
        }
        if !self.still_near(length) {
            self.gather(length);
        }
        self.rank(length);
        let Self {
            grains,
            pairs,
            near,
            near_bearings,
            levelled,
            sources,
            bearings,
            touches,
            places,
            ranks,
            ranked,
            ..
        } = self;
        levelled.clear();
        places.clear();
        places.resize(ranked.len() + 1, 0);
        for (source, &(first, second)) in near.iter().enumerate() {
            let (one, other) = (&grains[first], &grains[second]);
            if within(
                one.position,
                other.position,
                ranks[first].reach + ranks[second].reach,
            ) && (!(one.sleeping() && other.sleeping())
                || one.radius + other.radius - one.position.distance(other.position)
                    > libm::fminimum_num(one.radius, other.radius) * WAKING_DEPTH_SHARE)
            {
                let lowest = ranks[first].height.min(ranks[second].height);
                levelled.push((lowest, source));
                places[lowest + 1] += 1;
            }
        }
        for height in 1..places.len() {
            places[height] += places[height - 1];
        }
        sources.clear();
        sources.resize(levelled.len(), 0);
        for &(lowest, source) in levelled.iter() {
            sources[places[lowest]] = source;
            places[lowest] += 1;
        }
        pairs.clear();
        pairs.extend(sources.iter().map(|&source| near[source]));
        bearings.clear();
        bearings.extend(sources.iter().map(|&source| near_bearings[source]));
        touches.clear();
        touches.resize(pairs.len(), None);
    }

    /// Gathers the walls of its container each grain may meet over a frame of `length` seconds, the
    /// nearest when it lies outside and meets none.
    fn meet_insides(&mut self, bodies: &[Body], containers: &[Container], length: f64) {
        let Self {
            grains,
            meetings,
            insides,
            taking_part,
            ..
        } = self;
        place_insides(containers, bodies, insides);
        for &index in taking_part.iter() {
            let grain = &grains[index];
            let Some(container) = grain.contained else {
                continue;
            };
            let (corners, _) = &insides[container];
            let Container { body, opening, .. } = containers[container];
            let around = reach(grain, length) + swept(&bodies[body], length);
            let meets = |side| Meeting::new(index, body, Side::Inside(container, side), 0);
            let walls = (0..corners.len()).filter(|&side| side != opening);
            let ends = |side: usize| (corners[side], corners[(side + 1) % corners.len()]);
            let on = |side: usize| {
                let (start, end) = ends(side);
                nearest_on(grain.position, start, end)
            };
            let first = meetings.len();
            meetings.extend(
                walls
                    .clone()
                    .filter(|&side| {
                        !line_beyond(grain.position, ends(side), around)
                            && within(grain.position, on(side), around)
                    })
                    .map(meets),
            );
            if meetings.len() == first && !inside([corners.as_slice()], grain.position) {
                let nearest = walls
                    .map(|side| (side, grain.position.distance(on(side))))
                    .min_by(|one, other| one.1.total_cmp(&other.1));
                meetings.extend(nearest.map(|(side, _)| meets(side)));
            }
        }
    }
}

impl World {
    /// Gathers, as a frame of `length` seconds from `time` starts, the pairs of grains, the walls
    /// and the insides each grain may meet over it, and wakes the grains of a container that
    /// turned or shook since they were woken and those a body near them moves under.
    pub(super) fn prepare_grains(&mut self, time: f64, length: f64) {
        let end = time + length;
        self.wake_shaken(length);
        let bodies = &self.bodies;
        let containers = &self.containers;
        let granular = &mut self.granular;
        granular.taking_part.clear();
        granular.taking_part.extend(
            (0..granular.grains.len()).filter(|&index| granular.grains[index].present(end)),
        );
        let (cell, farthest) = granular.grid(length);
        let mut nearby = Vec::new();

        let Granular {
            grains,
            walls,
            meetings,
            taking_part,
            cells,
            ..
        } = granular;
        walls.clear();
        let mut borne = std::mem::take(meetings);
        borne.retain(|meeting| meeting.bearing.push > 0.0);
        borne.sort_unstable_by_key(Meeting::key);
        let carrier = |grain: &Grain| {
            grain
                .contained
                .map(|container| &bodies[containers[container].body])
        };
        for (index, body) in bodies.iter().enumerate() {
            let rides = |grain: &Grain| carrier(grain).is_some_and(|it| it.group == body.group);
            if taking_part.iter().all(|&grain| rides(&grains[grain])) {
                continue;
            }
            let speed = swept(body, length);
            let placed = body.placing.mapping();
            for (hull, points) in body.hulls.iter().enumerate() {
                let bounds = crate::geom::Rect::from_points(points.iter().copied().map(&placed))
                    .expect("a hull has corners");
                let slot = walls.len();
                nearby.clear();
                nearby.extend(
                    wall_candidates(cells, cell, bounds, farthest + speed).filter(|&grain| {
                        let grain = &grains[grain];
                        let around = reach(grain, length) + speed;
                        grain.position.x >= bounds.x - around
                            && grain.position.x <= bounds.right() + around
                            && grain.position.y >= bounds.y - around
                            && grain.position.y <= bounds.bottom() + around
                            && !rides(grain)
                    }),
                );
                if nearby.is_empty() {
                    continue;
                }
                nearby.sort_unstable();
                for &grain_index in &nearby {
                    let grain = &mut grains[grain_index];
                    if grain.sleeping() {
                        let borne = carrier(grain).map_or(Point::default(), |carrier| {
                            carrier.velocity_at(minus(grain.position, carrier.placing.position))
                        });
                        let moving = minus(
                            body.velocity_at(minus(grain.position, body.placing.position)),
                            borne,
                        );
                        if super::length(moving) > grain.still_speed() {
                            grain.wake();
                        }
                    }
                    meetings.push(Meeting::new(grain_index, index, Side::Hull(hull), slot));
                }
                walls.push(Wall { body: index, hull });
            }
        }

        granular.meet_insides(bodies, containers, length);
        for meeting in &mut granular.meetings {
            if let Ok(place) = borne.binary_search_by_key(&meeting.key(), Meeting::key) {
                meeting.bearing = borne[place].bearing;
            }
        }
        granular.pair(length);
    }

    /// Wakes the grains of each container that turned or shook, over a frame of `length` seconds,
    /// past a share of the pull they felt when last woken, no shake counted on the frame its
    /// grains are first looked at.
    fn wake_shaken(&mut self, length: f64) {
        let bodies = &self.bodies;
        let granular = &mut self.granular;
        granular
            .holders
            .resize(self.containers.len(), Holder::default());
        for holder in &mut granular.holders {
            holder.gravity = 0.0;
            holder.holds = false;
        }
        for grain in &granular.grains {
            if let Some(container) = grain.contained.filter(|_| grain.taken.is_none()) {
                let holder = &mut granular.holders[container];
                if !holder.holds || grain.gravity.abs() > holder.gravity.abs() {
                    holder.gravity = grain.gravity;
                }
                holder.holds = true;
            }
        }
        for (index, container) in self.containers.iter().enumerate() {
            let body = &bodies[container.body];
            let holder = &mut granular.holders[index];
            let shaken = if holder.settled.is_some() {
                minus(body.velocity, holder.velocity)
            } else {
                Point::default()
            };
            holder.velocity = body.velocity;
            if !holder.holds {
                holder.settled = None;
                continue;
            }
            let pull = turned(
                minus(
                    Point::new(0.0, holder.gravity),
                    scaled(shaken, 1.0 / length),
                ),
                -body.placing.angle,
            );
            let Some(settled) = holder.settled else {
                holder.settled = Some(pull);
                continue;
            };
            let turn = libm::atan2(settled.x * pull.y - settled.y * pull.x, dot(settled, pull))
                .to_degrees();
            if turn.abs() > WAKING_TURN_DEGREES
                || super::length(minus(pull, settled)) > WAKING_PULL_SHARE * super::length(settled)
            {
                holder.settled = Some(pull);
                for grain in &mut granular.grains {
                    if grain.contained == Some(index) {
                        grain.wake();
                    }
                }
            }
        }
    }

    /// Has the grains in the world at `time` gain over `step` seconds the speed gravity and wind
    /// give them, those asleep moving with their container and weighing on it, deciding the
    /// container of each as it arrives.
    pub(super) fn gain_grains(&mut self, time: f64, step: f64) {
        let Granular {
            grains,
            insides,
            inwards,
            ..
        } = &mut self.granular;
        place_insides(&self.containers, &self.bodies, insides);
        inwards.resize_with(insides.len(), Vec::new);
        for ((corners, _), inwards) in insides.iter().zip(inwards) {
            let turn = signed_area(corners).signum();
            inwards.clear();
            inwards.extend((0..corners.len()).map(|side| inward_side(corners, side, turn).2));
        }
        for grain in grains {
            if !grain.present(time) {
                continue;
            }
            if !grain.arrived {
                grain.contained = holding(insides, grain.position);
                grain.arrived = true;
            }
            let wind = wind(
                &self.gusts,
                grain.instance,
                time,
                grain.area,
                Point::default(),
            );
            if grain.sleeping()
                && length(wind) > WAKING_PULL_SHARE * grain.gravity.abs() * grain.mass
            {
                grain.wake();
            }
            if grain.sleeping() {
                grain.spin = 0.0;
                grain.velocity = grain.contained.map_or(Point::default(), |container| {
                    let body = &mut self.bodies[self.containers[container].body];
                    let offset = minus(grain.position, body.placing.position);
                    body.kick(offset, Point::new(0.0, grain.gravity * grain.mass * step));
                    body.velocity_at(offset)
                });
            } else {
                let force = plus(Point::new(0.0, grain.gravity * grain.mass), wind);
                grain.velocity = plus(grain.velocity, scaled(force, step / grain.mass));
            }
        }
    }

    /// Finds how each grain in the world at `time` lies to what it may touch over `step` seconds,
    /// wakes those asleep that something presses or no longer holds, and starts every touch from
    /// what it bore in the last substep.
    pub(super) fn meet_grains(&mut self, time: f64, step: f64) {
        let Granular {
            grains,
            walls,
            placed,
            meetings,
            insides,
            inwards,
            pairs,
            touches,
            bearings,
            ..
        } = &mut self.granular;
        placed.resize_with(walls.len(), Default::default);
        for (wall, (corners, outward)) in walls.iter().zip(placed.iter_mut()) {
            let body = &self.bodies[wall.body];
            let hull = body.hulls[wall.hull].iter().copied();
            corners.clear();
            corners.extend(hull.map(body.placing.mapping()));
            outward.clear();
            outward.extend(normals(corners));
        }
        for (place, &(first, second)) in pairs.iter().enumerate() {
            let (low, high) = grains.split_at_mut(second);
            let (one, other) = (&mut low[first], &mut high[0]);
            touches[place] = (one.present(time) && other.present(time))
                .then(|| touch(one, other, step))
                .flatten();
            if touches[place].is_none() {
                bearings[place] = Bearing::default();
            }
        }
        for meeting in meetings {
            let grain = &mut grains[meeting.grain];
            let body = &self.bodies[meeting.body];
            meeting.touch = if grain.present(time) {
                meeting.touch_over(grain, body, step, (placed, insides, inwards))
            } else {
                None
            };
            let Some(touch) = meeting.touch else {
                meeting.bearing = Bearing::default();
                continue;
            };
            if grain.sleeping()
                && touch.gap < 0.0
                && (length(minus(body.velocity_at(touch.offset), grain.velocity)) > WAKING_SPEED
                    || -touch.gap > WAKING_DEPTH_SHARE * grain.radius)
            {
                grain.wake();
            }
        }
        for ((&(first, second), touch), bearing) in pairs.iter().zip(touches).zip(bearings) {
            if let Some(touch) = touch.filter(|_| bearing.push > 0.0) {
                let (low, high) = grains.split_at_mut(second);
                let (one, other) = (&mut low[first], &mut high[0]);
                *bearing = bearing.kept(one.inverse_mass() + other.inverse_mass());
                part(one, other, touch.normal, *bearing);
            }
        }
        for meeting in &mut self.granular.meetings {
            if let Some(touch) = meeting.touch.filter(|_| meeting.bearing.push > 0.0) {
                let grain = &mut self.granular.grains[meeting.grain];
                let body = &mut self.bodies[meeting.body];
                let weight = borne_weight(grain, body, &touch);
                meeting.bearing = meeting.bearing.kept(weight);
                part_from(grain, body, &touch, weight, meeting.bearing);
            }
        }
    }

    /// Stops grains from closing their gaps within a substep of `step` seconds and from sliding
    /// faster than friction lets them, and slows how they roll.
    pub(super) fn solve_grains(&mut self, step: f64) {
        let Granular {
            grains,
            meetings,
            pairs,
            touches,
            bearings,
            ..
        } = &mut self.granular;
        for ((&(first, second), touch), bearing) in pairs.iter().zip(touches).zip(bearings) {
            if let Some(touch) = touch {
                let (low, high) = grains.split_at_mut(second);
                press(&mut low[first], &mut high[0], touch, bearing, step);
            }
        }
        for meeting in meetings {
            if let Some(touch) = &meeting.touch {
                let (grain, body) = (&mut grains[meeting.grain], &mut self.bodies[meeting.body]);
                press_on(grain, body, touch, &mut meeting.bearing, step);
            }
        }
    }

    /// Moves what overlaps apart after a substep of `step` seconds, leaving how fast it moves and
    /// slides as it is.
    pub(super) fn part_grains(&mut self, step: f64) {
        let Granular {
            grains,
            meetings,
            pairs,
            touches,
            ..
        } = &mut self.granular;
        for (&(first, second), touch) in pairs.iter().zip(touches) {
            if touch.is_some() {
                let (low, high) = grains.split_at_mut(second);
                move_apart(&mut low[first], &mut high[0], step);
            }
        }
        for meeting in meetings {
            if let Some(touch) = &meeting.touch {
                let (grain, body) = (&mut grains[meeting.grain], &mut self.bodies[meeting.body]);
                let turn = body.placing.angle - body.previous.angle;
                let carried = plus(
                    minus(body.placing.position, body.previous.position),
                    scaled(Point::new(-touch.offset.y, touch.offset.x), turn),
                );
                let moved = minus(minus(grain.position, grain.previous), carried);
                let gap = touch.gap + dot(moved, touch.normal);
                let weight = borne_weight(grain, body, touch);
                let along = weight + body.weight(touch.offset, touch.normal);
                if gap < 0.0 && along > 0.0 {
                    let shift = libm::fminimum_num(-gap, GRAIN_PUSH_OUT * step) / along;
                    grain.position = plus(grain.position, scaled(touch.normal, shift * weight));
                    body.push(touch.offset, scaled(touch.normal, -shift));
                }
            }
        }
    }

    /// Notes where the grains lie as a substep starts.
    pub(super) fn mark_grains(&mut self) {
        for grain in &mut self.granular.grains {
            grain.previous = grain.position;
        }
    }

    /// Moves each grain in the world at `time` on by `step` seconds, those asleep with their
    /// container.
    pub(super) fn move_grains(&mut self, time: f64, step: f64) {
        for grain in &mut self.granular.grains {
            if !grain.present(time) {
                continue;
            }
            grain.position = match (grain.asleep, grain.contained) {
                (Some(offset), Some(container)) => self.bodies[self.containers[container].body]
                    .placing
                    .apply(offset),
                (Some(offset), None) => offset,
                (None, _) => plus(grain.position, scaled(grain.velocity, step)),
            };
        }
    }

    /// Lays each grain in the world at `time` asleep once it stayed still long enough, as a frame
    /// of `length` seconds ends.
    pub(super) fn settle_grains(&mut self, time: f64, length: f64) {
        for grain in &mut self.granular.grains {
            if !grain.present(time) {
                continue;
            }
            if grain.sleeping() {
                grain.pace = 0.0;
                continue;
            }
            let carrier = grain
                .contained
                .map(|container| &self.bodies[self.containers[container].body]);
            let (local, borne) = carrier.map_or((grain.position, Point::default()), |body| {
                let offset = minus(grain.position, body.placing.position);
                (
                    turned(offset, -body.placing.angle),
                    body.velocity_at(offset),
                )
            });
            let off = super::length(minus(local, grain.anchor));
            grain.pace = if grain.still > 0.0 {
                off / (grain.still + length)
            } else {
                super::length(minus(grain.velocity, borne))
            };
            if grain.still > 0.0 && off <= STILL_SHARE * grain.radius {
                grain.still += length;
            } else {
                grain.anchor = local;
                grain.still = length;
            }
            if grain.still >= SECONDS_STILL_BEFORE_SLEEP {
                grain.asleep = Some(local);
            }
        }
    }

    /// Lets each grain out of its container once it lies wholly past the opening, and into a
    /// container once its centre lies in the inside below the container's mouth.
    pub(super) fn cross_grains(&mut self) {
        let Granular {
            grains, insides, ..
        } = &mut self.granular;
        place_insides(&self.containers, &self.bodies, insides);
        for grain in grains
            .iter_mut()
            .filter(|grain| grain.arrived && grain.taken.is_none())
        {
            if let Some(container) = grain.contained {
                let (_, (start, _, inward)) = insides[container];
                if dot(minus(grain.position, start), inward) < -grain.radius {
                    grain.contained = None;
                    grain.wake();
                }
            } else {
                grain.contained = holding(insides, grain.position);
                if grain.contained.is_some() {
                    grain.wake();
                }
            }
        }
    }

    /// Has the liquid `absorption` describes take up those of its grains lying in its container
    /// under its surface with no such grain over them that moved there for its seconds, scaled by
    /// the area of each over the mean area of a grain of the mass, as a frame of `length` seconds
    /// ends at `end`. `accept` stirs the area of each grain into the liquid and gives whether it
    /// went in.
    pub(crate) fn take_up(
        &mut self,
        end: f64,
        length: f64,
        absorption: &Absorption,
        mut accept: impl FnMut(f64) -> bool,
    ) {
        let Absorption {
            container,
            mass,
            seconds,
            covering,
            down,
        } = absorption;
        let grains = &mut self.granular.grains;
        let (count, squares) = grains
            .iter()
            .filter(|grain| grain.instance == *mass)
            .fold((0.0, 0.0), |(count, squares), grain| {
                (count + 1.0, squares + grain.radius * grain.radius)
            });
        let mean = squares / count;
        let covered: Vec<bool> = grains
            .iter()
            .map(|grain| {
                grain.instance == *mass
                    && grain.present(end)
                    && grain.contained == Some(*container)
                    && inside([covering.as_slice()], grain.position)
            })
            .collect();
        let mut buried = vec![false; grains.len()];
        for &(first, second) in &self.granular.pairs {
            if !(covered[first] && covered[second]) {
                continue;
            }
            let apart = minus(grains[second].position, grains[first].position);
            let distance = super::length(apart);
            if distance > (grains[first].radius + grains[second].radius) * OVER_REACH {
                continue;
            }
            let rise = -dot(apart, *down);
            if rise >= OVER_SLOPE * distance {
                buried[first] = true;
            } else if -rise >= OVER_SLOPE * distance {
                buried[second] = true;
            }
        }
        for ((grain, covered), buried) in grains.iter_mut().zip(covered).zip(buried) {
            if !covered || buried || grain.sleeping() || grain.pace <= grain.still_speed() {
                continue;
            }
            grain.stirred += length;
            if grain.stirred >= seconds * grain.radius * grain.radius / mean
                && accept(PI * grain.radius * grain.radius)
            {
                grain.taken = Some(end);
            }
        }
    }

    /// Puts each grain the scene starts with whose centre lies in the inside of a container below
    /// its opening in that container.
    pub(crate) fn contain_grains(&mut self) {
        place_insides(&self.containers, &self.bodies, &mut self.granular.insides);
        for grain in &mut self.granular.grains {
            if grain.from <= 1e-9 {
                grain.contained = holding(&self.granular.insides, grain.position);
                grain.arrived = true;
            }
        }
    }
}

/// Speed by which two parts `gap` apart moving apart at `speed` miss closing the gap within `step`
/// seconds, negative when they overlap by the end.
fn clearing(speed: f64, gap: f64, step: f64) -> f64 {
    if gap > 0.0 { speed + gap / step } else { speed }
}

/// What a touch bears over a substep when its two parts clear each other at the speed `clear` and
/// slide at `slip`, with the generalised inverse masses `along` and `across` the normal, from what
/// it `bore`, and what that changes.
fn borne(
    bore: Bearing,
    (clear, slip): (f64, f64),
    (along, across): (f64, f64),
    friction: f64,
) -> (Bearing, Bearing) {
    let push = libm::fmaximum_num(bore.push - clear / along, 0.0);
    let most = friction * push;
    let grip = (bore.grip + slip / across).clamp(-most, most);
    let change = Bearing {
        push: push - bore.push,
        grip: grip - bore.grip,
    };
    (Bearing { push, grip }, change)
}

/// Moves two grains apart by as much of their overlap as `step` seconds allow.
fn move_apart(one: &mut Grain, other: &mut Grain, step: f64) {
    let radii = one.radius + other.radius;
    if !within(one.position, other.position, radii) {
        return;
    }
    let between = minus(other.position, one.position);
    let distance = length(between);
    // Grains lying on one place are parted upwards.
    let normal = if distance > 1e-12 {
        scaled(between, 1.0 / distance)
    } else {
        Point::new(0.0, -1.0)
    };
    let (mut first_weight, mut second_weight) = (one.inverse_mass(), other.inverse_mass());
    // The upper grain gives way as if the lower were heavier, so a heap holds its weight without
    // the lower grains being pushed back down.
    let rise = dot(normal, Point::new(0.0, one.gravity));
    if rise < 0.0 {
        first_weight *= LOWER_SHARE;
    } else if rise > 0.0 {
        second_weight *= LOWER_SHARE;
    }
    let weight = first_weight + second_weight;
    if weight <= 0.0 {
        return;
    }
    let shift = libm::fminimum_num(radii - distance, GRAIN_PUSH_OUT * step) / weight;
    one.position = minus(one.position, scaled(normal, shift * first_weight));
    other.position = plus(other.position, scaled(normal, shift * second_weight));
}

/// Inverse mass with which `grain` bears `body` where they `touch`.
fn borne_weight(grain: &Grain, body: &Body, touch: &Touch) -> f64 {
    let weight = body.weight(touch.offset, touch.normal);
    // A grain under a body that can move bears it as one at least as heavy as the body.
    if weight > 0.0
        && dot(touch.normal, Point::new(0.0, grain.gravity)) > UNDER_SLOPE * grain.gravity.abs()
    {
        libm::fminimum_num(grain.inverse_mass(), weight)
    } else {
        grain.inverse_mass()
    }
}

/// Kicks `grain`, of inverse mass `weight`, and `body` apart by `change` where they `touch`.
fn part_from(grain: &mut Grain, body: &mut Body, touch: &Touch, weight: f64, change: Bearing) {
    let across = Point::new(-touch.normal.y, touch.normal.x);
    let impulse = minus(
        scaled(touch.normal, change.push),
        scaled(across, change.grip),
    );
    grain.velocity = plus(grain.velocity, scaled(impulse, weight));
    grain.spin += 2.0 * change.grip * weight / grain.radius;
    body.kick(touch.offset, scaled(impulse, -1.0));
}

/// Presses `grain` off `body` where they `touch`, holding it there by friction.
fn press_on(grain: &mut Grain, body: &mut Body, touch: &Touch, bearing: &mut Bearing, step: f64) {
    let relative = minus(grain.velocity, body.velocity_at(touch.offset));
    let clear = clearing(dot(relative, touch.normal), touch.gap, step);
    if bearing.push <= 0.0 && clear >= 0.0 {
        return;
    }
    let across = Point::new(-touch.normal.y, touch.normal.x);
    let weight = borne_weight(grain, body, touch);
    let along = weight + body.weight(touch.offset, touch.normal);
    if along <= 0.0 {
        return;
    }
    let friction = libm::fmaximum_num(grain.friction, body.friction);
    let (held, change) = borne(
        *bearing,
        (clear, dot(relative, across) - grain.radius * grain.spin),
        (along, 3.0 * weight + body.weight(touch.offset, across)),
        friction,
    );
    *bearing = held;
    part_from(grain, body, touch, weight, change);
    roll(grain, friction, held.push * grain.inverse_mass(), step);
}

/// Slows how `grain` spins by the resistance to rolling that `friction` and the speed `pressing`
/// takes from it over `step` seconds give. What presses a grain beyond its own weight adds
/// nothing, or grains arch over gaps and a heap holds too steep a slope.
fn roll(grain: &mut Grain, friction: f64, pressing: f64, step: f64) {
    let pressing = libm::fminimum_num(pressing, grain.gravity.abs() * step);
    let resisted = ROLLING_SHARE * friction * pressing / grain.radius;
    grain.spin -= libm::fminimum_num(grain.spin.abs(), resisted).copysign(grain.spin);
}

/// How two grains lie to each other when they may touch within `step` seconds, waking a sleeping
/// one the other presses or meets fast or no longer holds up.
fn touch(one: &mut Grain, other: &mut Grain, step: f64) -> Option<Touch> {
    let radii = one.radius + other.radius;
    let around = radii * (1.0 + PAIR_MARGIN);
    if !within(other.position, one.position, around) {
        let moving = length(minus(other.velocity, one.velocity)) * step;
        if !within(other.position, one.position, around + moving) {
            return None;
        }
    }
    let between = minus(other.position, one.position);
    let distance = length(between);
    // Grains lying on one place are parted upwards.
    let normal = if distance > 1e-12 {
        scaled(between, 1.0 / distance)
    } else {
        Point::new(0.0, -1.0)
    };
    if distance < around {
        wake_unheld(one, other, normal);
        wake_unheld(other, one, scaled(normal, -1.0));
    }
    let gap = distance - radii;
    if gap < 0.0 {
        let deep = -gap > libm::fminimum_num(one.radius, other.radius) * WAKING_DEPTH_SHARE;
        if one.sleeping() && (other.pace > WAKING_SPEED || deep) {
            one.wake();
        }
        if other.sleeping() && (one.pace > WAKING_SPEED || deep) {
            other.wake();
        }
    }
    Some(Touch {
        normal,
        gap,
        offset: Point::default(),
    })
}

/// Kicks two grains apart along `normal` and across it by `change`.
fn part(one: &mut Grain, other: &mut Grain, normal: Point, change: Bearing) {
    let across = Point::new(-normal.y, normal.x);
    let impulse = minus(scaled(normal, change.push), scaled(across, change.grip));
    let (first_weight, second_weight) = (one.inverse_mass(), other.inverse_mass());
    one.velocity = minus(one.velocity, scaled(impulse, first_weight));
    other.velocity = plus(other.velocity, scaled(impulse, second_weight));
    one.spin += 2.0 * change.grip * first_weight / one.radius;
    other.spin += 2.0 * change.grip * second_weight / other.radius;
}

/// Presses two grains apart where they `touch`, holding them to each other by friction.
fn press(one: &mut Grain, other: &mut Grain, touch: &Touch, bearing: &mut Bearing, step: f64) {
    let normal = touch.normal;
    let relative = minus(other.velocity, one.velocity);
    let clear = clearing(dot(relative, normal), touch.gap, step);
    if bearing.push <= 0.0 && clear >= 0.0 {
        return;
    }
    let weight = one.inverse_mass() + other.inverse_mass();
    if weight <= 0.0 {
        return;
    }
    let across = Point::new(-normal.y, normal.x);
    let slip = dot(relative, across) - one.radius * one.spin - other.radius * other.spin;
    let friction = libm::fmaximum_num(one.friction, other.friction);
    let (held, change) = borne(*bearing, (clear, slip), (weight, 3.0 * weight), friction);
    *bearing = held;
    part(one, other, normal, change);
    roll(one, friction, held.push * weight, step);
    roll(other, friction, held.push * weight, step);
}

/// Wakes `upper` when it sleeps on `lower`, which lies along `normal` from it towards its
/// gravity, and `lower` moves off faster than `upper` counts as at rest.
fn wake_unheld(upper: &mut Grain, lower: &Grain, normal: Point) {
    if upper.sleeping()
        && !lower.sleeping()
        && dot(normal, Point::new(0.0, upper.gravity)) > 0.0
        && lower.pace > upper.still_speed()
    {
        upper.wake();
    }
}

#[cfg(test)]
mod tests {
    use core::f64::consts::PI;

    use super::*;

    /// A body of `mass` with `hulls` at `position`, following `keyed` frame by frame when given.
    fn body_at(
        position: Point,
        mass: f64,
        hulls: Vec<Vec<Point>>,
        keyed: Option<Vec<Placing>>,
    ) -> Body {
        let placing = placed_at(position.x, position.y, 0.0);
        let mut body = Body::new(mass, mass, position, placing, hulls);
        body.keyed = keyed.map(Into::into);
        body
    }

    fn placed_at(x: f64, y: f64, angle: f64) -> Placing {
        Placing {
            position: Point::new(x, y),
            angle,
        }
    }

    /// A world whose first body is `carrier`, carrying an inside 20 across about its centre,
    /// open along its top.
    fn holding_world(carrier: Body) -> World {
        let mut world = World::default();
        world.bodies.push(carrier);
        world.containers.push(Container {
            body: 0,
            corners: vec![
                Point::new(-10.0, -10.0),
                Point::new(10.0, -10.0),
                Point::new(10.0, 10.0),
                Point::new(-10.0, 10.0),
            ],
            opening: 0,
        });
        world
    }

    /// A grain of radius 1 and unit density at `position` under `gravity`, already in the world.
    fn grain_at(position: Point, gravity: f64) -> Grain {
        let mut grain = Grain::new(position, 1.0, PI);
        grain.gravity = gravity;
        grain.friction = 1.0;
        grain.area = PI;
        grain.arrived = true;
        grain
    }

    /// A grain asleep at `offset` in the container of `world`.
    fn asleep_inside(world: &World, offset: Point, gravity: f64) -> Grain {
        let placing = world.bodies[0].placing;
        let mut grain = grain_at(placing.apply(offset), gravity);
        grain.contained = Some(0);
        grain.lay_asleep(Some(placing));
        grain
    }

    /// Plays `frames` frames of `world`.
    fn play(world: &mut World, frames: usize) {
        for frame in 0..frames {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a handful of frames counts exactly"
            )]
            let time = frame as f64 * World::FRAME;
            world.frame(time, World::FRAME, frame, &mut []);
        }
    }

    /// The pairs of `granular` that may meet over a frame, found among all, the lowest first and
    /// then by their grains.
    fn searched(granular: &Granular, time: f64) -> Vec<(usize, usize)> {
        let grains = &granular.grains;
        let mut pairs = Vec::new();
        for (second, other) in grains.iter().enumerate() {
            for (first, one) in grains[..second].iter().enumerate() {
                let apart = one.position.distance(other.position);
                let deep = libm::fminimum_num(one.radius, other.radius) * WAKING_DEPTH_SHARE;
                if one.present(time)
                    && other.present(time)
                    && apart <= reach(one, World::FRAME) + reach(other, World::FRAME)
                    && (!(one.sleeping() && other.sleeping())
                        || one.radius + other.radius - apart > deep)
                {
                    pairs.push((first, second));
                }
            }
        }
        pairs.sort_by(|one, other| {
            let lowest = |&(first, second): &(usize, usize)| {
                libm::fmaximum_num(grains[first].position.y, grains[second].position.y)
            };
            lowest(other).total_cmp(&lowest(one)).then(one.cmp(other))
        });
        pairs
    }

    #[test]
    fn kept_pairs_of_a_shaken_heap_are_those_a_full_search_finds() {
        let (shaken, frames) = (120, 600);
        let keyed = (0..=frames)
            .map(|frame| {
                let turn = f64::from(frame.min(shaken)) * 0.1;
                placed_at(
                    6.0 * libm::sin(turn),
                    2.0 * libm::cos(turn),
                    0.4 * libm::sin(turn),
                )
            })
            .collect();
        let mut world = holding_world(body_at(Point::default(), 1.0, Vec::new(), Some(keyed)));
        for row in 0..5 {
            for column in 0..6 {
                let position =
                    Point::new(f64::from(column) * 2.6 - 6.5, f64::from(row) * 2.6 - 4.0);
                let mut grain = grain_at(position, 1000.0);
                grain.contained = Some(0);
                grain.radius = 1.0 + 0.1 * f64::from(column % 3);
                grain.from = if row == 0 { 0.1 } else { 0.0 };
                world.granular.grains.push(grain);
            }
        }
        world.granular.grains[20].velocity = Point::new(0.0, -2000.0);
        let (mut kept, mut met, mut asleep) = (0, 0, 0);
        for frame in 0..frames {
            let time = f64::from(frame) * World::FRAME;
            let gathered: Vec<Point> = positions(&world.granular);
            world.prepare_grains(time, World::FRAME);
            kept += i32::from(!gathered.is_empty() && gathered == positions(&world.granular));
            let expected = searched(&world.granular, time + World::FRAME);
            assert_eq!(world.granular.pairs, expected, "frame {frame}");
            met += expected.len();
            let grains = &world.granular.grains;
            asleep += grains.iter().filter(|grain| grain.sleeping()).count();
            let index = usize::try_from(frame).expect("a frame counts up from 0");
            world.frame(time, World::FRAME, index, &mut []);
        }
        assert!(
            met > 0 && asleep > 0 && kept > 0 && kept < frames - 1,
            "{met} met, {asleep} asleep, {kept} frames kept"
        );
    }

    /// Where the grains lay as their neighbours were last gathered.
    fn positions(granular: &Granular) -> Vec<Point> {
        granular
            .gathered
            .iter()
            .map(|gathered| gathered.position)
            .collect()
    }

    #[test]
    fn body_woken_grain_collides_with_sleeping_neighbour() {
        let mut world = World::default();
        let mut pusher = body_at(
            Point::new(-4.0, 0.0),
            1000.0,
            vec![vec![
                Point::new(-2.0, -2.0),
                Point::new(2.0, -2.0),
                Point::new(2.0, 2.0),
                Point::new(-2.0, 2.0),
            ]],
            None,
        );
        pusher.velocity = Point::new(600.0, 0.0);
        world.bodies.push(pusher);
        let mut struck = grain_at(Point::new(-1.0, 0.0), 0.0);
        struck.lay_asleep(None);
        let mut beyond = grain_at(Point::new(1.0, 0.0), 0.0);
        beyond.lay_asleep(None);
        world.granular.grains.extend([struck, beyond]);
        play(&mut world, 1);
        let grains = &world.granular.grains;
        let apart = length(minus(grains[1].position, grains[0].position));
        assert!(apart > 1.5, "the grains overlap by {}", 2.0 - apart);
    }

    #[test]
    fn a_disc_beside_a_hull_is_pushed_off_the_nearest_of_all_its_sides() {
        let hull = [
            Point::new(0.0, 0.0),
            Point::new(8.0, 0.0),
            Point::new(9.0, 2.0),
            Point::new(3.0, 5.0),
        ];
        let outward: Vec<Point> = normals(&hull).collect();
        let (mut over_sides, mut off_corners) = (0, 0);
        for step in 0..360 {
            let turn = f64::from(step).to_radians();
            let centre = Point::new(5.0 + 9.0 * libm::cos(turn), 2.0 + 9.0 * libm::sin(turn));
            let sides = (0..4).map(|side| nearest_on(centre, hull[side], hull[(side + 1) % 4]));
            let (touched, distance) = nearest(centre, sides).expect("a hull has sides");
            let (normal, depth) =
                disc_in_hull(&hull, &outward, centre, 20.0).expect("the disc reaches the hull");
            assert!((20.0 - depth - distance).abs() < 1e-12, "{step}");
            let pushed = plus(touched, scaled(normal, distance));
            assert!(pushed.distance(centre) < 1e-12, "{step}");
            if hull.iter().any(|corner| corner.distance(touched) < 1e-12) {
                off_corners += 1;
            } else {
                over_sides += 1;
            }
        }
        assert!(over_sides > 0 && off_corners > 0);
    }

    #[test]
    fn a_kick_wakes_an_asleep_grain_and_moves_it() {
        let mut world = holding_world(body_at(Point::default(), 100.0, Vec::new(), None));
        let grain = asleep_inside(&world, Point::new(0.0, 5.0), 0.0);
        world.granular.grains.push(grain);
        world.granular.grains[0].kick(Point::new(50.0 * PI, 0.0));
        assert!(!world.granular.grains[0].sleeping());
        play(&mut world, 3);
        let (moved, expected) = (
            world.granular.grains[0].position.x,
            50.0 * 3.0 * World::FRAME,
        );
        assert!(
            (moved - expected).abs() < 0.1 * expected,
            "the grain moved {moved}, not {expected}"
        );
    }

    #[test]
    fn a_kick_slower_than_rest_leaves_an_asleep_grain_asleep() {
        let world = holding_world(body_at(Point::default(), 100.0, Vec::new(), None));
        let mut grain = asleep_inside(&world, Point::new(0.0, 5.0), 0.0);
        grain.kick(Point::new(0.5 * grain.still_speed() * grain.mass, 0.0));
        assert!(grain.sleeping());
    }

    #[test]
    fn an_asleep_grain_weighs_on_its_container() {
        let mut world = holding_world(body_at(Point::default(), 100.0, Vec::new(), None));
        let grain = asleep_inside(&world, Point::new(0.0, 5.0), 1000.0);
        world.granular.grains.push(grain);
        play(&mut world, 3);
        let expected = PI * 1000.0 * 3.0 * World::FRAME / 100.0;
        let falling = world.bodies[0].velocity.y;
        assert!(
            (falling - expected).abs() < 0.2 * expected,
            "the container falls at {falling}, not {expected}"
        );
        assert!(world.granular.grains[0].sleeping());
    }

    #[test]
    fn a_grain_past_a_wall_is_pushed_back_across_it_and_one_past_a_corner_by_both_its_sides() {
        let corners = [
            Point::new(-10.0, -10.0),
            Point::new(10.0, -10.0),
            Point::new(10.0, 10.0),
            Point::new(-10.0, 10.0),
        ];
        let (up, left) = (Point::new(0.0, -1.0), Point::new(-1.0, 0.0));
        assert_eq!(
            off_side(&corners, 2, up, Point::new(0.0, 12.0)),
            Some((up, -2.0))
        );
        let past = Point::new(11.0, 12.0);
        assert_eq!(off_side(&corners, 2, up, past), Some((up, -2.0)));
        assert_eq!(off_side(&corners, 1, left, past), Some((left, -1.0)));
    }

    #[test]
    fn a_mouth_rising_past_a_still_grain_takes_it_in() {
        let keyed = vec![placed_at(0.0, 0.0, 0.0), placed_at(0.0, -15.0, 0.0)];
        let mut world = holding_world(body_at(Point::default(), 1.0, Vec::new(), Some(keyed)));
        world
            .granular
            .grains
            .push(grain_at(Point::new(0.0, -15.0), 0.0));
        play(&mut world, 1);
        assert_eq!(world.granular.grains[0].contained, Some(0));
    }

    #[test]
    fn an_awake_grain_seeded_in_a_container_far_from_the_origin_leaves_its_neighbour_asleep() {
        let keyed = vec![placed_at(300.0, 300.0, 0.0); 2];
        let mut world = holding_world(body_at(
            Point::new(300.0, 300.0),
            1.0,
            Vec::new(),
            Some(keyed),
        ));
        let resting = asleep_inside(&world, Point::new(0.0, 5.0), 1000.0);
        let mut awake = grain_at(Point::new(300.0, 303.01), 1000.0);
        awake.contained = Some(0);
        world.granular.grains.extend([resting, awake]);
        play(&mut world, 1);
        assert!(world.granular.grains[0].sleeping());
    }

    #[test]
    fn a_body_resting_on_an_asleep_grain_is_held_up_by_it() {
        let mut world = World::default();
        let mut body = body_at(
            Point::new(0.0, -2.95),
            1.0,
            vec![vec![
                Point::new(-2.0, -2.0),
                Point::new(2.0, -2.0),
                Point::new(2.0, 2.0),
                Point::new(-2.0, 2.0),
            ]],
            None,
        );
        body.gravity = 1000.0;
        world.bodies.push(body);
        let mut grain = grain_at(Point::default(), 1000.0);
        grain.lay_asleep(None);
        world.granular.grains.push(grain);
        play(&mut world, 10);
        let bottom = world.bodies[0].placing.position.y + 2.0;
        assert!(
            world.granular.grains[0].sleeping() && bottom < -0.9,
            "the body sinks to {bottom}"
        );
    }

    #[test]
    fn a_container_moving_steadily_leaves_its_asleep_grains_asleep() {
        let mut carrier = body_at(Point::default(), 1000.0, Vec::new(), None);
        carrier.velocity = Point::new(50.0, 0.0);
        let mut world = holding_world(carrier);
        let grain = asleep_inside(&world, Point::new(0.0, 5.0), 1000.0);
        world.granular.grains.push(grain);
        play(&mut world, 3);
        assert!(world.granular.grains[0].sleeping());
    }

    #[test]
    fn an_asleep_grain_drags_nothing_resting_on_it() {
        let mut world = World::default();
        let mut below = grain_at(Point::default(), 1000.0);
        below.lay_asleep(None);
        below.spin = 0.3;
        world
            .granular
            .grains
            .extend([below, grain_at(Point::new(0.0, -1.999), 1000.0)]);
        play(&mut world, 1);
        let across = world.granular.grains[1].position.x;
        assert!(across.abs() < 1e-9, "the upper grain slides to {across}");
    }

    #[test]
    fn a_body_riding_a_container_with_its_grains_leaves_them_asleep() {
        let keyed = vec![placed_at(0.0, 0.0, 0.0), placed_at(0.05, 0.0, 0.0)];
        let mut carrier = body_at(Point::default(), 1.0, Vec::new(), Some(keyed));
        carrier.velocity = Point::new(30.0, 0.0);
        let mut world = holding_world(carrier);
        let mut rider = body_at(
            Point::new(0.0, 4.0),
            1.0,
            vec![vec![
                Point::new(-2.0, -2.0),
                Point::new(2.0, -2.0),
                Point::new(2.0, 2.0),
                Point::new(-2.0, 2.0),
            ]],
            None,
        );
        rider.velocity = Point::new(30.0, 0.0);
        rider.group = 1;
        rider.contained = Some(0);
        world.bodies.push(rider);
        let grain = asleep_inside(&world, Point::new(0.0, 7.1), 0.0);
        world.granular.grains.push(grain);
        play(&mut world, 1);
        assert!(world.granular.grains[0].sleeping());
    }

    #[test]
    fn a_rod_turning_fast_meets_a_grain_its_end_sweeps() {
        let keyed = vec![placed_at(0.0, 0.0, 0.0), placed_at(0.0, 0.0, 0.1)];
        let mut rod = body_at(
            Point::default(),
            1.0,
            vec![vec![
                Point::new(-50.0, -1.0),
                Point::new(50.0, -1.0),
                Point::new(50.0, 1.0),
                Point::new(-50.0, 1.0),
            ]],
            Some(keyed),
        );
        rod.spin = 60.0;
        let mut world = World::default();
        world.bodies.push(rod);
        world
            .granular
            .grains
            .push(grain_at(Point::new(49.0, 4.0), 0.0));
        play(&mut world, 1);
        let moved = length(minus(
            world.granular.grains[0].position,
            Point::new(49.0, 4.0),
        ));
        assert!(moved > 0.1, "the grain moves {moved}");
    }

    #[test]
    fn a_wind_on_another_instance_leaves_a_grain_still() {
        let mut world = World::default();
        world.gusts.push(super::super::Gust {
            instances: vec![1],
            start: 0.0,
            end: 1.0,
            strength: 1000.0,
            heading: Point::new(1.0, 0.0),
        });
        world
            .granular
            .grains
            .push(grain_at(Point::new(5.0, 5.0), 0.0));
        play(&mut world, 60);
        assert_eq!(world.granular.grains[0].position, Point::new(5.0, 5.0));
    }

    #[test]
    fn two_weightless_grains_overlapping_are_pushed_apart_evenly() {
        let mut world = World::default();
        world.granular.grains.extend([
            grain_at(Point::new(0.0, 0.0), 0.0),
            grain_at(Point::new(0.0, 1.5), 0.0),
        ]);
        play(&mut world, 1);
        let grains = &world.granular.grains;
        let middle = f64::midpoint(grains[0].position.y, grains[1].position.y);
        assert!(
            (middle - 0.75).abs() < 1e-9,
            "their middle moves to {middle}"
        );
        assert!(grains[1].position.y - grains[0].position.y > 1.5);
    }
}
