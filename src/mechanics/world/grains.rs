//! Grains among the bodies of the world, spinning discs pushed apart where they touch, held by
//! the inside of their container, pushing back on the bodies they meet and asleep once still.

use core::f64::consts::PI;

use super::{
    Body, Container, Placing, World, dot, length, minus, nearest_on, nearest_wall, normals, plus,
    scaled, turned, wind,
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

/// Rigid substeps of a frame between two grain substeps, a divisor of the substeps of a frame.
pub(super) const RIGID_SUBSTEPS_PER_GRAIN_SUBSTEP: u32 = 4;

/// Scene units per second by which a grain is pushed out of what it overlaps at most, beside
/// what pressing on it takes back.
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

/// How much heavier the lower of two grains stacked straight on each other counts as the overlap
/// left between them is pushed out, as the power of e.
const STACKING: f64 = 2.0;

/// Times the pairs of grains are pushed apart in each grain substep.
const PAIR_PASSES: u32 = 2;

/// Share of the friction between a grain and what it rolls on that resists its rolling, as a
/// share of how hard it presses.
const ROLLING_SHARE: f64 = 0.1;

/// Share of the sum of two radii by which grains further apart are still looked at as maybe
/// touching, beside how far they move over a frame.
const PAIR_MARGIN: f64 = 0.25;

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
    /// Radians it turned over the current grain substep.
    turn: f64,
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
    /// Scene units per second it moved at since it last moved off where it lay, or over the last
    /// grain substep as it moves off, in the frame of its container, which unlike its velocity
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
            turn: 0.0,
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

/// A convex hull of a body a grain may meet over a frame.
#[derive(Debug, Clone)]
struct Wall {
    body: usize,
    hull: usize,
}

/// How a grain orders and bounds the pairs it is in over a frame.
#[derive(Debug, Clone, Copy, Default)]
struct Rank {
    /// Its place among the heights grains lie at, the lowest first.
    height: usize,
    /// Row and column of the cell it lies in.
    cell: (i64, i64),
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
    /// Pairs of grains that may touch while none has used up its room.
    near: Vec<(usize, usize)>,
    gathered: Vec<Gathered>,
    /// Rank of each grain taking part over this frame, by grain.
    ranks: Vec<Rank>,
    /// Grains in the world over this frame, the lowest first.
    ranked: Vec<usize>,
    walls: Vec<Wall>,
    /// Grain and index in `walls` of each that may touch over this frame.
    meetings: Vec<(usize, usize)>,
    /// Grains that may meet the inside of their container over this frame, each with that
    /// container.
    near_inside: Vec<(usize, usize)>,
    holders: Vec<Holder>,
    /// Where each body was as the last grain substep ended.
    marks: Vec<Placing>,
    /// Corners and outward normals of each wall placed as this grain substep starts.
    placed: Vec<(Vec<Point>, Vec<Point>)>,
    /// The inside of each container placed as this grain substep starts.
    insides: Vec<Inside>,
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
    let sides =
        (0..hull.len()).map(|side| nearest_on(centre, hull[side], hull[(side + 1) % hull.len()]));
    let (touched, distance) = nearest(centre, sides)?;
    (distance < radius && distance > 1e-12).then(|| {
        (
            scaled(minus(centre, touched), 1.0 / distance),
            radius - distance,
        )
    })
}

/// Unit normal pushing a disc at `centre` of `radius` back into the polygon `corners`, away from
/// every side but `opening`, and how far it lies past where it may, when it does.
fn disc_past_walls(
    corners: &[Point],
    opening: usize,
    centre: Point,
    radius: f64,
) -> Option<(Point, f64)> {
    let (wall, distance) = nearest_wall(corners, opening, centre)?;
    if distance <= 1e-12 {
        return None;
    }
    if inside([corners], centre) {
        (distance < radius).then(|| {
            (
                scaled(minus(centre, wall), 1.0 / distance),
                radius - distance,
            )
        })
    } else {
        Some((
            scaled(minus(wall, centre), 1.0 / distance),
            radius + distance,
        ))
    }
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
            gathered,
            taking_part,
            ..
        } = self;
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
    }

    /// Ranks the grains taking part by height, the lowest first and those level with each other
    /// alike, and by the cell of side `cell` they lie in, row by row.
    fn rank(&mut self, length: f64, cell: f64) {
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
                let (column, row) = cell_of(grains[index].position, cell);
                ranks[index] = Rank {
                    height,
                    cell: (row, column),
                    reach: reach(&grains[index], length),
                };
            }
        }
    }

    /// Gathers the pairs of the grains taking part that may meet over `length` seconds, the
    /// lowest first, then by their first grain and the cell of side `cell` their second lies in.
    fn pair(&mut self, length: f64, cell: f64) {
        if !self.still_near(length) {
            self.gather(length);
        }
        self.rank(length, cell);
        let Self {
            grains,
            pairs,
            near,
            ranks,
            ..
        } = self;
        pairs.clear();
        pairs.extend(near.iter().copied().filter(|&(first, second)| {
            let (one, other) = (&grains[first], &grains[second]);
            within(
                one.position,
                other.position,
                ranks[first].reach + ranks[second].reach,
            ) && (!(one.sleeping() && other.sleeping())
                || one.radius + other.radius - one.position.distance(other.position)
                    > libm::fminimum_num(one.radius, other.radius) * WAKING_DEPTH_SHARE)
        }));
        pairs.sort_unstable_by_key(|&(first, second)| {
            let lowest = ranks[first].height.min(ranks[second].height);
            (lowest, first, ranks[second].cell, second)
        });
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
            near_inside,
            insides,
            taking_part,
            cells,
            ..
        } = granular;
        walls.clear();
        meetings.clear();
        for (index, body) in bodies.iter().enumerate() {
            let speed = swept(body, length);
            let placed = body.placing.mapping();
            for (hull, points) in body.hulls.iter().enumerate() {
                let bounds = crate::geom::Rect::from_points(points.iter().copied().map(&placed))
                    .expect("a hull has corners");
                let slot = walls.len();
                let mut met = false;
                nearby.clear();
                nearby.extend(wall_candidates(cells, cell, bounds, farthest + speed));
                nearby.sort_unstable();
                for &grain_index in &nearby {
                    let grain = &mut grains[grain_index];
                    let carrier = grain
                        .contained
                        .map(|container| &bodies[containers[container].body]);
                    if carrier.is_some_and(|carrier| carrier.group == body.group) {
                        continue;
                    }
                    let around = reach(grain, length) + speed;
                    if grain.position.x >= bounds.x - around
                        && grain.position.x <= bounds.right() + around
                        && grain.position.y >= bounds.y - around
                        && grain.position.y <= bounds.bottom() + around
                    {
                        let borne = carrier.map_or(Point::default(), |carrier| {
                            carrier.velocity_at(minus(grain.position, carrier.placing.position))
                        });
                        let moving = minus(
                            body.velocity_at(minus(grain.position, body.placing.position)),
                            borne,
                        );
                        if grain.sleeping() && super::length(moving) > grain.still_speed() {
                            grain.wake();
                        }
                        meetings.push((grain_index, slot));
                        met = true;
                    }
                }
                if met {
                    walls.push(Wall { body: index, hull });
                }
            }
        }

        place_insides(containers, bodies, insides);
        near_inside.clear();
        for &index in taking_part.iter() {
            let grain = &grains[index];
            let Some(container) = grain.contained else {
                continue;
            };
            let (corners, _) = &insides[container];
            let opening = containers[container].opening;
            let speed = swept(&bodies[containers[container].body], length);
            let nearest = nearest_wall(corners, opening, grain.position)
                .map_or(f64::INFINITY, |(_, distance)| distance);
            if nearest <= reach(grain, length) + speed
                || !inside([corners.as_slice()], grain.position)
            {
                near_inside.push((index, container));
            }
        }
        granular.pair(length, cell);
    }

    /// Wakes the grains of each container that turned or shook, over a frame of `length` seconds,
    /// past a share of the pull they felt when last woken, no shake counted on the frame its
    /// grains are first looked at.
    fn wake_shaken(&mut self, length: f64) {
        let bodies = &self.bodies;
        let granular = &mut self.granular;
        granular.marks.clear();
        granular
            .marks
            .extend(bodies.iter().map(|body| body.placing));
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

    /// Steps the grains through one grain substep of `step` seconds from `time`, the bodies
    /// placed as the rigid substeps leave them.
    pub(super) fn grain_substep(&mut self, time: f64, step: f64) {
        place_insides(&self.containers, &self.bodies, &mut self.granular.insides);
        self.advance_grains(time, step);
        let granular = &mut self.granular;
        granular
            .placed
            .resize_with(granular.walls.len(), Default::default);
        for (wall, (corners, outward)) in granular.walls.iter().zip(&mut granular.placed) {
            let body = &self.bodies[wall.body];
            corners.clear();
            corners.extend(
                body.hulls[wall.hull]
                    .iter()
                    .copied()
                    .map(body.placing.mapping()),
            );
            outward.clear();
            outward.extend(normals(corners));
        }

        for &(grain_index, slot) in &granular.meetings {
            let grain = &granular.grains[grain_index];
            if !grain.present(time) {
                continue;
            }
            let wall = &granular.walls[slot];
            let (corners, outward) = &granular.placed[slot];
            let Some((normal, depth)) =
                disc_in_hull(corners, outward, grain.position, grain.radius)
            else {
                continue;
            };
            let touching = minus(grain.position, scaled(normal, grain.radius));
            let borne = borne(grain, &self.containers, &self.bodies, &granular.marks);
            meet(
                &mut granular.grains[grain_index],
                &mut self.bodies[wall.body],
                (granular.marks[wall.body], borne),
                touching,
                normal,
                depth,
                step,
            );
        }

        for &(grain_index, index) in &granular.near_inside {
            let grain = &granular.grains[grain_index];
            if !grain.present(time) || grain.sleeping() {
                continue;
            }
            let (corners, (mouth, _, inward)) = &granular.insides[index];
            let container = &self.containers[index];
            if dot(minus(grain.position, *mouth), *inward) <= 0.0 {
                continue;
            }
            let Some((normal, depth)) =
                disc_past_walls(corners, container.opening, grain.position, grain.radius)
            else {
                continue;
            };
            let touching = minus(grain.position, scaled(normal, grain.radius));
            let body = container.body;
            let borne = borne(grain, &self.containers, &self.bodies, &granular.marks);
            meet(
                &mut granular.grains[grain_index],
                &mut self.bodies[body],
                (granular.marks[body], borne),
                touching,
                normal,
                depth,
                step,
            );
        }

        for grain in &granular.grains {
            if !grain.present(time) || !grain.sleeping() {
                continue;
            }
            let Some(container) = grain.contained else {
                continue;
            };
            let body = &mut self.bodies[self.containers[container].body];
            let offset = minus(grain.position, body.placing.position);
            body.kick(offset, Point::new(0.0, grain.gravity * grain.mass * step));
        }

        for _ in 0..PAIR_PASSES {
            for &(first, second) in &granular.pairs {
                let (low, high) = granular.grains.split_at_mut(second);
                let (one, other) = (&mut low[first], &mut high[0]);
                if one.present(time) && other.present(time) {
                    touch(one, other, step);
                }
            }
        }

        self.settle_grains(time, step);
    }

    /// Moves each grain in the world at `time` on by `step` seconds of gravity and wind, or with
    /// its container, unturning, while it sleeps through a wind too weak to wake it, deciding the
    /// container of each as it arrives.
    fn advance_grains(&mut self, time: f64, step: f64) {
        for grain in &mut self.granular.grains {
            if !grain.present(time) {
                continue;
            }
            if !grain.arrived {
                grain.contained = holding(&self.granular.insides, grain.position);
                grain.arrived = true;
            }
            grain.previous = grain.position;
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
            if let Some(offset) = grain.asleep {
                grain.position = match grain.contained {
                    Some(container) => self.bodies[self.containers[container].body]
                        .placing
                        .apply(offset),
                    None => offset,
                };
                grain.turn = 0.0;
            } else {
                let force = plus(Point::new(0.0, grain.gravity * grain.mass), wind);
                grain.velocity = plus(grain.velocity, scaled(force, step / grain.mass));
                grain.position = plus(grain.position, scaled(grain.velocity, step));
                grain.turn = grain.spin * step;
            }
        }
    }

    /// Gives each grain in the world at `time` the velocity and spin its move over `step` seconds
    /// left it, and lays it asleep once it stayed still long enough.
    fn settle_grains(&mut self, time: f64, step: f64) {
        let Granular { grains, marks, .. } = &mut self.granular;
        let local_to =
            |point: Point, placing: Placing| turned(minus(point, placing.position), -placing.angle);
        for grain in grains.iter_mut() {
            if !grain.present(time) {
                continue;
            }
            if grain.sleeping() {
                grain.velocity = scaled(minus(grain.position, grain.previous), 1.0 / step);
                grain.spin = 0.0;
                grain.pace = 0.0;
                continue;
            }
            grain.velocity = scaled(minus(grain.position, grain.previous), 1.0 / step);
            grain.spin = grain.turn / step;
            let carrier = grain
                .contained
                .map(|container| self.containers[container].body);
            let (local, before) = carrier.map_or((grain.position, grain.previous), |body| {
                (
                    local_to(grain.position, self.bodies[body].placing),
                    local_to(grain.previous, marks[body]),
                )
            });
            let off = length(minus(local, grain.anchor));
            grain.pace = if grain.still > 0.0 {
                off / (grain.still + step)
            } else {
                length(minus(local, before)) / step
            };
            if grain.still > 0.0 && off <= STILL_SHARE * grain.radius {
                grain.still += step;
            } else {
                grain.anchor = local;
                grain.still = step;
            }
            if grain.still >= SECONDS_STILL_BEFORE_SLEEP {
                grain.asleep = Some(local);
            }
        }
        for (mark, body) in marks.iter_mut().zip(&self.bodies) {
            *mark = body.placing;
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

/// How far the container of `grain` carried the place where it lies since the bodies lay at
/// `marks`, nothing when it lies loose.
fn borne(grain: &Grain, containers: &[Container], bodies: &[Body], marks: &[Placing]) -> Point {
    grain.contained.map_or(Point::default(), |container| {
        let body = containers[container].body;
        let placing = bodies[body].placing;
        let local = turned(minus(grain.position, placing.position), -placing.angle);
        minus(placing.apply(local), marks[body].apply(local))
    })
}

/// Pushes `grain` out along `normal` by its share of `depth` against `body`, which it touches at
/// `touching`, and pushes and kicks the body back by the rest, holding the grain to the body by
/// friction against how far it slid over the body since `mark`. A sleeping grain the body does
/// not wake, moving relative to the grain's container `borne` carried it, holds still as the
/// body is pushed off it.
fn meet(
    grain: &mut Grain,
    body: &mut Body,
    (mark, borne): (Placing, Point),
    touching: Point,
    normal: Point,
    depth: f64,
    step: f64,
) {
    let offset = minus(touching, body.placing.position);
    let local = turned(offset, -body.placing.angle);
    let carried = minus(body.placing.apply(local), mark.apply(local));
    let moved = minus(minus(grain.position, grain.previous), carried);
    let pressing = libm::fminimum_num(depth, libm::fmaximum_num(-dot(moved, normal), 0.0));
    if grain.sleeping()
        && (length(minus(carried, borne)) / step > WAKING_SPEED
            || depth > WAKING_DEPTH_SHARE * grain.radius)
    {
        grain.wake();
    }
    let overlap = libm::fminimum_num(depth - pressing, GRAIN_PUSH_OUT * step);
    let grain_weight = grain.inverse_mass();
    let body_weight = body.weight(offset, normal);
    // A grain under a body that can move bears it as one at least as heavy as the body.
    let grain_weight = if body_weight > 0.0
        && dot(normal, Point::new(0.0, grain.gravity)) > UNDER_SLOPE * grain.gravity.abs()
    {
        libm::fminimum_num(grain_weight, body_weight)
    } else {
        grain_weight
    };
    let weight = grain_weight + body_weight;
    if weight <= 0.0 {
        return;
    }
    let correction = (pressing + overlap) / weight;
    grain.position = plus(grain.position, scaled(normal, correction * grain_weight));
    grain.previous = plus(
        grain.previous,
        scaled(normal, overlap / weight * grain_weight),
    );
    let back = scaled(normal, -pressing / weight);
    body.push(offset, scaled(normal, -correction));
    body.kick(offset, scaled(back, 1.0 / step));
    let across = Point::new(-normal.y, normal.x);
    let slip = dot(
        minus(minus(grain.position, grain.previous), carried),
        across,
    ) - grain.radius * grain.turn;
    let friction = libm::fmaximum_num(grain.friction, body.friction);
    let held = libm::fminimum_num(slip.abs(), friction * pressing).copysign(slip);
    let weight = 3.0 * grain_weight + body.weight(offset, across);
    if held == 0.0 || weight <= 0.0 {
        return;
    }
    let impulse = held / weight;
    grain.position = minus(grain.position, scaled(across, impulse * grain_weight));
    grain.turn += 2.0 * impulse * grain_weight / grain.radius;
    roll(grain, friction, pressing);
    body.push(offset, scaled(across, impulse));
    body.kick(offset, scaled(across, impulse / step));
}

/// Slows how `grain` turns by the resistance to rolling that `friction` and how hard it is
/// `pressing` give.
fn roll(grain: &mut Grain, friction: f64, pressing: f64) {
    let resisted = ROLLING_SHARE * friction * pressing / grain.radius;
    grain.turn -= libm::fminimum_num(grain.turn.abs(), resisted).copysign(grain.turn);
}

/// Pushes two grains apart where they overlap, waking a sleeping one the other presses or meets
/// fast or no longer holds up, and holds them to each other by friction against how far they
/// slid.
fn touch(one: &mut Grain, other: &mut Grain, step: f64) {
    let holding = if one.sleeping() || other.sleeping() {
        1.0 + PAIR_MARGIN
    } else {
        1.0
    };
    if !within(
        other.position,
        one.position,
        (one.radius + other.radius) * holding,
    ) {
        return;
    }
    let gap = minus(other.position, one.position);
    let distance = length(gap);
    // Grains lying on one place are parted upwards.
    let normal = if distance > 1e-12 {
        scaled(gap, 1.0 / distance)
    } else {
        Point::new(0.0, -1.0)
    };
    if distance < (one.radius + other.radius) * (1.0 + PAIR_MARGIN) {
        wake_unheld(one, other, normal);
        wake_unheld(other, one, scaled(normal, -1.0));
    }
    let depth = one.radius + other.radius - distance;
    if depth <= 0.0 {
        return;
    }
    let moved = minus(
        minus(other.position, other.previous),
        minus(one.position, one.previous),
    );
    let pressing = libm::fminimum_num(depth, libm::fmaximum_num(-dot(moved, normal), 0.0));
    let deep = libm::fminimum_num(one.radius, other.radius) * WAKING_DEPTH_SHARE;
    if one.sleeping() && (other.pace > WAKING_SPEED || pressing > deep || depth > deep) {
        one.wake();
    }
    if other.sleeping() && (one.pace > WAKING_SPEED || pressing > deep || depth > deep) {
        other.wake();
    }
    let (first_weight, second_weight) = (one.inverse_mass(), other.inverse_mass());
    let weight = first_weight + second_weight;
    if weight <= 0.0 {
        return;
    }
    // What is left of the overlap goes to the upper of the two grains as if the lower were
    // heavier, so a heap holds its weight without the lower grains being pushed back down.
    let rise = if one.gravity == 0.0 {
        0.0
    } else {
        dot(normal, Point::new(0.0, one.gravity.signum())) * STACKING
    };
    let (first_bearing, second_bearing) = if rise < 0.0 {
        (first_weight * libm::exp(rise), second_weight)
    } else {
        (first_weight, second_weight * libm::exp(-rise))
    };
    let shift = libm::fminimum_num(depth - pressing, GRAIN_PUSH_OUT * step)
        / (first_bearing + second_bearing);
    let correction = pressing / weight;
    one.position = minus(
        one.position,
        scaled(normal, correction * first_weight + shift * first_bearing),
    );
    one.previous = minus(one.previous, scaled(normal, shift * first_bearing));
    other.position = plus(
        other.position,
        scaled(normal, correction * second_weight + shift * second_bearing),
    );
    other.previous = plus(other.previous, scaled(normal, shift * second_bearing));
    let across = Point::new(-normal.y, normal.x);
    let slip = dot(
        minus(
            minus(other.position, other.previous),
            minus(one.position, one.previous),
        ),
        across,
    ) - one.radius * one.turn
        - other.radius * other.turn;
    let friction = libm::fmaximum_num(one.friction, other.friction);
    let held = libm::fminimum_num(slip.abs(), friction * pressing).copysign(slip);
    if held == 0.0 {
        return;
    }
    let impulse = held / (3.0 * weight);
    one.position = plus(one.position, scaled(across, impulse * first_weight));
    other.position = minus(other.position, scaled(across, impulse * second_weight));
    one.turn += 2.0 * impulse * first_weight / one.radius;
    other.turn += 2.0 * impulse * second_weight / other.radius;
    roll(one, friction, pressing);
    roll(other, friction, pressing);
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
    /// then by the cell their second grain lies in.
    fn searched(granular: &Granular, cell: f64, time: f64) -> Vec<(usize, usize)> {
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
            let place = |&(first, second): &(usize, usize)| {
                let (column, row) = cell_of(grains[second].position, cell);
                (first, row, column, second)
            };
            lowest(other)
                .total_cmp(&lowest(one))
                .then(place(one).cmp(&place(other)))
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
            let (cell, _) = world.granular.grid(World::FRAME);
            let expected = searched(&world.granular, cell, time + World::FRAME);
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
    fn a_disc_past_a_wall_is_pushed_back_across_it() {
        let corners = [
            Point::new(-10.0, -10.0),
            Point::new(10.0, -10.0),
            Point::new(10.0, 10.0),
            Point::new(-10.0, 10.0),
        ];
        assert_eq!(
            disc_past_walls(&corners, 0, Point::new(0.0, 12.0), 1.0),
            Some((Point::new(0.0, -1.0), 3.0))
        );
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
        below.turn = 0.3;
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
