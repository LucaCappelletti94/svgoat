//! Rigid bodies in the plane of the scene, held by joints, pushed apart where they touch, and
//! lifted and held back by the liquids they lie in, stepped by small-step extended position-based
//! dynamics.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::rc::Rc;

use super::solid::Solid;
use crate::geom::{Point, dot, minus, nearest, nearest_on, plus, scaled};

mod grains;
mod press;

pub(crate) use grains::{Absorption, Grain, Granular};
pub(crate) use press::Press;

/// Substeps in one frame of the world.
const SUBSTEPS: u32 = 14;

/// Distance in scene units by which two bodies are looked at as maybe touching.
const MARGIN: f64 = 2.0;

/// Speed in scene units per second at which overlapping bodies are pushed apart at most.
const PUSH_OUT: f64 = 100.0;

/// Speed in scene units per second at which overlapping bodies are pushed apart at least, until
/// they only touch.
const LEAST_PUSH_OUT: f64 = 1.0;

/// Gap in scene units two bodies may close over a frame beside what their speeds as it starts
/// close.
const CLOSING: f64 = 0.2;

/// Times a soft contact would swing back in a substep were it not damped.
const SWINGS_PER_SUBSTEP: f64 = 0.25;

/// Damping of a soft contact as a multiple of what keeps it from swinging.
const CONTACT_DAMPING: f64 = 10.0;

/// Distance in scene units a touching point may move over a body between two frames and still be
/// the same contact.
const SAME_CONTACT: f64 = 1.0;

/// Depth in scene units below which bodies drawn into each other count as touching.
const TOUCHING: f64 = 1e-9;

fn cross(first: Point, second: Point) -> f64 {
    first.x * second.y - first.y * second.x
}

fn length(point: Point) -> f64 {
    libm::hypot(point.x, point.y)
}

/// `point` turned by `angle` radians, clockwise on screen.
pub(crate) fn turned(point: Point, angle: f64) -> Point {
    turning(angle)(point)
}

/// The turn by `angle` radians, clockwise on screen, for many points.
pub(super) fn turning(angle: f64) -> impl Fn(Point) -> Point {
    let turn = Turn::by(angle);
    move |point| turn.apply(point)
}

/// A turn about the origin, clockwise on screen.
#[derive(Debug, Clone, Copy, Default)]
struct Turn {
    sin: f64,
    cos: f64,
}

impl Turn {
    /// The turn by `angle` radians.
    fn by(angle: f64) -> Self {
        let (sin, cos) = libm::sincos(angle);
        Self { sin, cos }
    }

    fn apply(self, point: Point) -> Point {
        Point::new(
            self.cos * point.x - self.sin * point.y,
            self.sin * point.x + self.cos * point.y,
        )
    }
}

/// Where a body is and how it is turned.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Placing {
    /// Its centre of mass in scene units.
    pub(crate) position: Point,
    /// Radians it is turned from how it was drawn, clockwise on screen.
    pub(crate) angle: f64,
}

impl Placing {
    /// Where the point `offset` from the centre of mass, as drawn, lies.
    pub(crate) fn apply(self, offset: Point) -> Point {
        self.mapping()(offset)
    }

    /// The map from offsets to where they lie, as [`Placing::apply`] gives it, for many of them.
    pub(super) fn mapping(self) -> impl Fn(Point) -> Point {
        let turn = turning(self.angle);
        move |offset| plus(self.position, turn(offset))
    }

    /// The same placement told by the point `offset` from the centre of mass, as drawn.
    pub(crate) fn about(self, offset: Point) -> Self {
        Self {
            position: self.apply(offset),
            angle: self.angle,
        }
    }

    /// Outlines mapped to this placement.
    pub(crate) fn outlines(self, outlines: &[Vec<Point>]) -> Vec<Vec<Point>> {
        let placed = self.mapping();
        outlines
            .iter()
            .map(|outline| outline.iter().copied().map(&placed).collect())
            .collect()
    }
}

/// A rigid body.
#[derive(Debug, Clone)]
pub(crate) struct Body {
    pub(crate) mass: f64,
    /// Moment of inertia about the centre of mass.
    pub(crate) inertia: f64,
    /// Its centre of mass as drawn, in scene units.
    pub(crate) drawn: Point,
    pub(crate) placing: Placing,
    /// Scene units per second.
    pub(crate) velocity: Point,
    /// Radians per second.
    pub(crate) spin: f64,
    previous: Placing,
    /// Placings the scene keys at each frame boundary, followed exactly while present.
    pub(crate) keyed: Option<Rc<[Placing]>>,
    /// Bodies of one group never touch each other.
    pub(crate) group: usize,
    /// Instance whose drawing the body is part of, for wind.
    pub(crate) instance: usize,
    pub(crate) gravity: f64,
    pub(crate) friction: f64,
    /// Share of the speed along a contact it parts at.
    pub(crate) restitution: f64,
    /// Speed gravity and wind give it per second over this substep.
    gained: f64,
    /// Drawn area in square scene units, what wind pushes on.
    pub(crate) area: f64,
    /// Convex outlines its fills paint, as offsets from the centre of mass as drawn, what it
    /// grinds into.
    pub(crate) fills: Vec<Vec<Point>>,
    /// Convex outlines as offsets from the centre of mass as drawn.
    pub(crate) hulls: Vec<Vec<Point>>,
    /// Container whose inside it lies in.
    pub(crate) contained: Option<usize>,
    /// Whether its hardest blow of each frame is kept, for it to break by.
    pub(crate) breakable: bool,
    /// Whether it broke into others and stands for nothing.
    pub(crate) retired: bool,
    /// What it paints while it follows its keys, to tell where another such body passes
    /// through it.
    pub(crate) solid: Option<Rc<Solid>>,
    reach: f64,
}

impl Body {
    /// A body at rest at `placing`, its centre of mass drawn at `drawn`.
    pub(crate) fn new(
        mass: f64,
        inertia: f64,
        drawn: Point,
        placing: Placing,
        hulls: Vec<Vec<Point>>,
    ) -> Self {
        let reach = hulls
            .iter()
            .flatten()
            .map(|point| length(*point))
            .fold(0.0, libm::fmaximum_num);
        Self {
            mass,
            inertia,
            drawn,
            placing,
            velocity: Point::default(),
            spin: 0.0,
            previous: placing,
            keyed: None,
            group: 0,
            instance: 0,
            gravity: 0.0,
            friction: 0.0,
            restitution: 0.0,
            gained: 0.0,
            area: 0.0,
            fills: Vec::new(),
            hulls,
            contained: None,
            breakable: false,
            retired: false,
            solid: None,
            reach,
        }
    }

    fn inverse_mass(&self) -> f64 {
        if self.keyed.is_some() {
            0.0
        } else {
            1.0 / self.mass
        }
    }

    fn inverse_inertia(&self) -> f64 {
        if self.keyed.is_some() {
            0.0
        } else {
            1.0 / self.inertia
        }
    }

    /// Generalised inverse mass for a push along `normal` at `offset` from the centre of mass.
    fn weight(&self, offset: Point, normal: Point) -> f64 {
        let turning = cross(offset, normal);
        self.inverse_mass() + turning * turning * self.inverse_inertia()
    }

    /// Moves it by the impulse `impulse` at `offset` from its centre of mass.
    fn push(&mut self, offset: Point, impulse: Point) {
        let inverse_mass = self.inverse_mass();
        self.placing.position = plus(self.placing.position, scaled(impulse, inverse_mass));
        self.placing.angle += cross(offset, impulse) * self.inverse_inertia();
    }

    /// Changes its velocity by the impulse `impulse` at `offset` from its centre of mass.
    pub(crate) fn kick(&mut self, offset: Point, impulse: Point) {
        self.velocity = plus(self.velocity, scaled(impulse, self.inverse_mass()));
        self.spin += cross(offset, impulse) * self.inverse_inertia();
    }

    /// Where its keys place it at `progress` through frame `frame`, when it follows keys.
    fn keyed_at(&self, frame: usize, progress: f64) -> Option<Placing> {
        let keyed = self.keyed.as_ref()?;
        let (from, to) = (keyed[frame], keyed[(frame + 1).min(keyed.len() - 1)]);
        Some(Placing {
            position: plus(
                from.position,
                scaled(minus(to.position, from.position), progress),
            ),
            angle: from.angle + (to.angle - from.angle) * progress,
        })
    }

    /// Moves at the speed that takes it from where the substep of `step` seconds began to `next`.
    fn follow(&mut self, next: Placing, step: f64) {
        self.velocity = scaled(minus(next.position, self.previous.position), 1.0 / step);
        self.spin = (next.angle - self.previous.angle) / step;
    }

    /// How far any point of it may move over `length` seconds.
    fn swept(&self, length: f64) -> f64 {
        (self::length(self.velocity) + self.spin.abs() * self.reach) * length
    }

    /// Velocity of the point `offset` from its centre of mass.
    pub(crate) fn velocity_at(&self, offset: Point) -> Point {
        Point::new(
            self.velocity.x - self.spin * offset.y,
            self.velocity.y + self.spin * offset.x,
        )
    }

    /// Outlines as placed now.
    pub(crate) fn placed_hulls(&self) -> Vec<Vec<Point>> {
        self.placing.outlines(&self.hulls)
    }

    /// Leaves it standing for nothing, as a body broken into others: it no longer moves, touches,
    /// weighs on joints or catches wind.
    fn retire(&mut self) {
        self.hulls.clear();
        self.reach = 0.0;
        self.gravity = 0.0;
        self.area = 0.0;
        self.fills.clear();
        self.velocity = Point::default();
        self.spin = 0.0;
        self.breakable = false;
        self.contained = None;
        self.retired = true;
        self.solid = None;
    }
}

/// Whether two bodies that follow their keys passed through each other as they lay.
#[derive(Debug, Clone)]
pub(crate) struct Meeting {
    /// What each paints.
    solids: [Rc<Solid>; 2],
    /// Centre of mass as drawn and placing of each.
    lying: [(Point, Placing); 2],
    passes: bool,
}

/// The hardest blow a breakable body took over a frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Blow {
    /// Half the reduced mass of the two bodies times the square of the speed they closed at.
    pub(crate) energy: f64,
    /// Where it struck, as an offset from the centre of mass as drawn.
    pub(crate) at: Point,
    /// The body that struck it.
    pub(crate) other: usize,
    /// Where the other body touched, as an offset from its centre of mass as drawn.
    on_other: Point,
    /// Unit direction pushing the struck body away from the other.
    normal: Point,
    /// Generalised inverse mass of the two bodies along `normal`.
    weight: f64,
}

/// A pin between two bodies with a rotational spring, or a spring holding a body to a pose.
#[derive(Debug, Clone)]
pub(crate) struct Joint {
    pub(crate) parent: usize,
    pub(crate) child: usize,
    /// Where it sits as offsets from each centre of mass as drawn.
    pub(crate) parent_anchor: Point,
    pub(crate) child_anchor: Point,
    /// Where the child's anchor rests from the parent's in scene units, unloaded.
    pub(crate) offset: Point,
    /// Inverse of the stiffness pulling the anchors together, zero for a pin.
    pub(crate) linear_compliance: f64,
    pub(crate) linear_damping: f64,
    /// Inverse of the rotational stiffness, infinite for a joint free to turn.
    pub(crate) compliance: f64,
    /// Damps how fast the child turns from its set, not how fast the set itself moves.
    pub(crate) damping: f64,
    /// Radians the child rests at from the parent, unloaded.
    pub(crate) set: f64,
    /// Radians it rests at as drawn, from which its set hardens it.
    pub(crate) rest: f64,
    /// Radians from its set past which it takes a new one.
    pub(crate) yield_angle: f64,
    /// Radians per second its set moved over the last substep.
    pub(crate) flow: f64,
    /// Turn against a new set as a fraction of the turn the set itself moves, from its hardening.
    pub(crate) hardening: f64,
    pub(crate) active: bool,
}

impl Joint {
    /// Takes the springs of `redrawn`, the same joint of its drawing in another state, keeping
    /// how far its set moved from how it was drawn.
    pub(crate) fn respring(&mut self, redrawn: &Self) {
        self.set += redrawn.rest - self.rest;
        self.rest = redrawn.rest;
        self.offset = redrawn.offset;
        self.linear_compliance = redrawn.linear_compliance;
        self.linear_damping = redrawn.linear_damping;
        self.compliance = redrawn.compliance;
        self.damping = redrawn.damping;
        self.yield_angle = redrawn.yield_angle;
        self.hardening = redrawn.hardening;
    }

    /// A resting pin between two body anchors.
    pub(crate) fn pin(
        parent: usize,
        child: usize,
        parent_anchor: Point,
        child_anchor: Point,
    ) -> Self {
        Self {
            parent,
            child,
            parent_anchor,
            child_anchor,
            offset: Point::default(),
            linear_compliance: 0.0,
            linear_damping: 0.0,
            compliance: 0.0,
            damping: 0.0,
            set: 0.0,
            rest: 0.0,
            yield_angle: f64::INFINITY,
            flow: 0.0,
            hardening: 0.0,
            active: true,
        }
    }

    /// Radians the child is turned from the parent.
    pub(crate) fn angle(&self, bodies: &[Body]) -> f64 {
        bodies[self.child].placing.angle - bodies[self.parent].placing.angle
    }

    /// Radians per second the child turns from the parent.
    pub(crate) fn speed(&self, bodies: &[Body]) -> f64 {
        bodies[self.child].spin - bodies[self.parent].spin
    }
}

/// The inside of a container, from within which what lies in it cannot leave but by its opening.
#[derive(Debug, Clone)]
pub(crate) struct Container {
    /// Body carrying the inside.
    pub(crate) body: usize,
    /// Corners of the inside, turning either way and maybe bending inwards, as offsets from that
    /// body's centre of mass as drawn.
    pub(crate) corners: Vec<Point>,
    /// Side from corner `opening` to the next through which things enter.
    pub(crate) opening: usize,
}

impl Container {
    /// The corners of the inside placed as its body is now, with the ends of the opening and its
    /// normal pointing inside.
    pub(crate) fn placed(&self, bodies: &[Body]) -> (Vec<Point>, (Point, Point, Point)) {
        let mut corners = Vec::with_capacity(self.corners.len());
        let opening = self.place(bodies, &mut corners);
        (corners, opening)
    }

    /// Places the corners of the inside into `corners` as its body is now, giving the ends of the
    /// opening and its normal pointing inside.
    pub(crate) fn place(&self, bodies: &[Body], corners: &mut Vec<Point>) -> (Point, Point, Point) {
        let placed = bodies[self.body].placing.mapping();
        corners.clear();
        corners.extend(self.corners.iter().copied().map(placed));
        inward_side(corners, self.opening, signed_area(corners).signum())
    }
}

/// Side `index` of the polygon `corners` as its two ends and its normal pointing inside, when
/// `turn` is the sign of the polygon's area.
fn inward_side(corners: &[Point], index: usize, turn: f64) -> (Point, Point, Point) {
    let (start, end) = (corners[index], corners[(index + 1) % corners.len()]);
    let along = minus(end, start);
    let normal = scaled(
        Point::new(-along.y, along.x),
        turn / libm::fmaximum_num(length(along), 1e-12),
    );
    (start, end, normal)
}

/// Each side of the polygon `corners` as its two ends and its normal pointing inside.
fn inward_sides(corners: &[Point]) -> Vec<(Point, Point, Point)> {
    let turn = signed_area(corners).signum();
    (0..corners.len())
        .map(|index| inward_side(corners, index, turn))
        .collect()
}

/// Nearest point and distance on every side except `opening`.
fn nearest_wall(corners: &[Point], opening: usize, point: Point) -> Option<(Point, f64)> {
    let walls = (0..corners.len())
        .filter(|side| *side != opening)
        .map(|side| nearest_on(point, corners[side], corners[(side + 1) % corners.len()]));
    nearest(point, walls)
}

/// The point nearest `point` on the sides of the polygon `corners` but the side `opening`, and how
/// far `point` lies from it, when `point` lies outside the polygon.
fn beyond(corners: &[Point], opening: usize, point: Point) -> Option<(Point, f64)> {
    if super::rig::inside([corners], point) {
        return None;
    }
    let (wall, depth) = nearest_wall(corners, opening, point)?;
    (depth > 1e-9).then_some((wall, depth))
}

/// Nearest point of each wall of the polygon `corners`, every one of its `sides` but `opening`,
/// that `point` inside it may reach by moving `margin`, each with the unit normal pushing it off
/// that wall, or of the nearest wall alone when it lies outside.
fn walls_near(
    corners: &[Point],
    sides: &[(Point, Point, Point)],
    opening: usize,
    point: Point,
    margin: f64,
) -> Vec<(Point, Point)> {
    if let Some((wall, depth)) = beyond(corners, opening, point) {
        return vec![(wall, scaled(minus(wall, point), 1.0 / depth))];
    }
    sides
        .iter()
        .enumerate()
        .filter(|&(side, _)| side != opening)
        .filter_map(|(_, &(start, end, inward))| {
            let (along, past) = (minus(end, start), minus(point, start));
            let depth = dot(past, inward);
            let over = (0.0..=dot(along, along)).contains(&dot(past, along));
            (over && (0.0..=margin).contains(&depth))
                .then(|| (minus(point, scaled(inward, depth)), inward))
        })
        .collect()
}

/// What of the convex polygon `polygon` lies on the side of the line through `origin` that
/// `normal` points to.
pub(crate) fn clipped(polygon: &[Point], origin: Point, normal: Point) -> Vec<Point> {
    let mut kept = Vec::with_capacity(polygon.len() + 1);
    for (index, &point) in polygon.iter().enumerate() {
        let next = polygon[(index + 1) % polygon.len()];
        let (here, there) = (
            dot(minus(point, origin), normal),
            dot(minus(next, origin), normal),
        );
        let mut keep = |corner: Point| {
            if kept
                .last()
                .is_none_or(|last: &Point| length(minus(*last, corner)) > 1e-9)
            {
                kept.push(corner);
            }
        };
        if here >= 0.0 {
            keep(point);
        }
        if here * there < 0.0 {
            keep(plus(
                point,
                scaled(minus(next, point), here / (here - there)),
            ));
        }
    }
    if kept.len() > 1 && length(minus(kept[0], kept[kept.len() - 1])) <= 1e-9 {
        kept.pop();
    }
    kept
}

/// Whether the corner at `here` between `before` and `after` turns the positive way or runs on
/// straight.
fn bulges(before: Point, here: Point, after: Point) -> bool {
    let (incoming, outgoing) = (minus(here, before), minus(after, here));
    cross(incoming, outgoing) >= -1e-9 * length(incoming) * length(outgoing)
}

/// Convex polygons, their corners turning the positive way, tiling the simple polygon `corners`.
fn convex_parts(corners: &[Point]) -> Vec<Vec<Point>> {
    let mut ring = corners.to_vec();
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    let mut left: Vec<usize> = (0..ring.len()).collect();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    while left.len() > 3 {
        let count = left.len();
        let corner = |at: usize| {
            (
                left[(at + count - 1) % count],
                left[at],
                left[(at + 1) % count],
            )
        };
        let turn = |at: usize| {
            let (before, here, after) = corner(at);
            cross(
                minus(ring[here], ring[before]),
                minus(ring[after], ring[here]),
            )
        };
        let ear = |at: usize| {
            let (before, here, after) = corner(at);
            turn(at) > 0.0
                && left.iter().all(|&other| {
                    [before, here, after].contains(&other)
                        || [(before, here), (here, after), (after, before)].iter().any(
                            |&(start, end)| {
                                cross(
                                    minus(ring[end], ring[start]),
                                    minus(ring[other], ring[start]),
                                ) < 0.0
                            },
                        )
                })
        };
        let ear = (0..count)
            .max_by(|&first, &second| {
                ear(first)
                    .cmp(&ear(second))
                    .then(turn(first).total_cmp(&turn(second)))
            })
            .unwrap_or(0);
        let (before, here, after) = corner(ear);
        parts.push(vec![before, here, after]);
        left.remove(ear);
    }
    parts.push(left);
    while let Some((first, second, merged)) = (0..parts.len()).find_map(|first| {
        (first + 1..parts.len()).find_map(|second| {
            joined(&parts[first], &parts[second]).and_then(|merged| {
                let count = merged.len();
                (0..count)
                    .all(|at| {
                        bulges(
                            ring[merged[(at + count - 1) % count]],
                            ring[merged[at]],
                            ring[merged[(at + 1) % count]],
                        )
                    })
                    .then_some((first, second, merged))
            })
        })
    }) {
        parts[first] = merged;
        parts.remove(second);
    }
    parts
        .into_iter()
        .map(|part| part.into_iter().map(|corner| ring[corner]).collect())
        .collect()
}

/// The polygon `first` and `second` make through a side they share, each turning the same way.
fn joined(first: &[usize], second: &[usize]) -> Option<Vec<usize>> {
    let (count, other) = (first.len(), second.len());
    (0..count).find_map(|at| {
        let (from, to) = (first[at], first[(at + 1) % count]);
        let back = (0..other).find(|&on| second[on] == to && second[(on + 1) % other] == from)?;
        let mut merged: Vec<usize> = (1..=count).map(|step| first[(at + step) % count]).collect();
        merged.extend((2..other).map(|step| second[(back + step) % other]));
        Some(merged)
    })
}

/// The convex pieces of the convex polygon `piece` lying outside the convex polygon `part`.
fn without(piece: Vec<Point>, part: &[Point]) -> Vec<Vec<Point>> {
    if !overlapping(&piece, part, 0.0) {
        return vec![piece];
    }
    let mut rest = piece;
    let mut pieces = Vec::new();
    for (start, _, inward) in inward_sides(part) {
        let outside = clipped(&rest, start, scaled(inward, -1.0));
        if area(&outside) > 1e-9 {
            pieces.push(outside);
        }
        rest = clipped(&rest, start, inward);
    }
    pieces
}

/// The walls of a container in the convex `hull`, as convex pieces of it lying outside both its
/// inside `corners` and the column that the side `opening` opens outwards.
pub(crate) fn walls(hull: &[Point], corners: &[Point], opening: usize) -> Vec<Vec<Point>> {
    let (start, end, inward) = inward_side(corners, opening, signed_area(corners).signum());
    let reach = hull
        .iter()
        .chain(corners)
        .map(|point| length(minus(*point, start)))
        .fold(0.0, libm::fmaximum_num)
        + 1.0;
    let outwards = scaled(inward, -reach);
    let (mut open, past) = (corners.to_vec(), opening + 1);
    open.splice(past..past, [plus(start, outwards), plus(end, outwards)]);
    let mut pieces = vec![hull.to_vec()];
    for part in convex_parts(&open) {
        pieces = pieces
            .into_iter()
            .flat_map(|piece| without(piece, &part))
            .collect();
    }
    pieces
}

/// What of the convex polygon `polygon` lies inside the convex polygon `convex`.
pub(crate) fn intersection(polygon: &[Point], convex: &[Point]) -> Vec<Point> {
    let mut kept = polygon.to_vec();
    for (start, _, inward) in inward_sides(convex) {
        if kept.len() < 3 {
            break;
        }
        kept = clipped(&kept, start, inward);
    }
    kept
}

/// Area enclosed by `polygon`, positive when its corners turn the positive way.
fn signed_area(polygon: &[Point]) -> f64 {
    (0..polygon.len())
        .map(|index| cross(polygon[index], polygon[(index + 1) % polygon.len()]))
        .sum::<f64>()
        / 2.0
}

/// Area enclosed by `polygon`, whichever way its corners turn.
pub(crate) fn area(polygon: &[Point]) -> f64 {
    signed_area(polygon).abs()
}

/// Adds wind on an instance to its existing force in gust order.
fn wind(gusts: &[Gust], instance: usize, time: f64, area: f64, force: Point) -> Point {
    gusts
        .iter()
        .filter(|gust| gust.instances.contains(&instance))
        .fold(force, |force, gust| {
            plus(force, scaled(gust.heading, gust.strength_at(time) * area))
        })
}

/// Wind blowing on the bodies of some instances over a span.
#[derive(Debug, Clone)]
pub(crate) struct Gust {
    pub(crate) instances: Vec<usize>,
    pub(crate) start: f64,
    pub(crate) end: f64,
    /// Push per square scene unit at the height of the gust.
    pub(crate) strength: f64,
    /// Unit direction it blows towards.
    pub(crate) heading: Point,
}

impl Gust {
    /// Push per square scene unit at `time`, rising and falling as a squared sine over its span.
    fn strength_at(&self, time: f64) -> f64 {
        if time <= self.start || time >= self.end {
            return 0.0;
        }
        let phase = libm::sin(PI * (time - self.start) / (self.end - self.start));
        self.strength * phase * phase
    }
}

/// One point where two bodies, or a body and the inside of its container, press together.
#[derive(Debug, Clone, Copy)]
struct Contact {
    first: usize,
    second: usize,
    /// Unit direction pushing the second body away from the first.
    normal: Point,
    /// Where the first body touches, as an offset from its centre of mass as drawn.
    on_first: Point,
    /// Where the second body touches, as an offset from its centre of mass as drawn.
    on_second: Point,
    /// Offsets of the two touching points from each centre of mass as the frame starts. Every
    /// impulse of the frame acts there, so one taken back leaves no spin.
    arms: (Point, Point),
    /// Least speed at which the touching points moved apart along the normal before they pressed
    /// this frame, negative as they close.
    approach: f64,
    /// Whether the two pressed this frame.
    pressed: bool,
    /// Whether it is solved at once with the contact after it, the other end of the same side.
    paired: bool,
    /// Impulse along the normal in the last substep.
    push: f64,
    /// Impulse across the normal in the last substep.
    grip: f64,
}

/// The contacts solved at once, one or the two ends of a side.
fn sides_mut(contacts: &mut [Contact]) -> impl Iterator<Item = &mut [Contact]> {
    let mut inner = false;
    contacts.chunk_by_mut(move |one, _| {
        inner = one.paired && !inner;
        inner
    })
}

/// Impulse along the normal of each contact of `side`, from none up, that leaves it parting no
/// slower than it has to. `wanted` gives for a contact and its generalised inverse mass the speed
/// at which it may close, and the speed by which it yields per impulse.
fn pressed_apart(
    side: &[Contact],
    bodies: &[Body],
    wanted: impl Fn(&Contact, f64) -> (f64, f64),
) -> [f64; 2] {
    let normal = side[0].normal;
    let (one, other) = (&bodies[side[0].first], &bodies[side[0].second]);
    let arms: [(f64, f64); 2] = std::array::from_fn(|place| {
        side.get(place).map_or((0.0, 0.0), |contact| {
            let (on_first, on_second) = contact.arms;
            (cross(on_first, normal), cross(on_second, normal))
        })
    });
    let shared = |first: usize, second: usize| {
        one.inverse_mass()
            + other.inverse_mass()
            + arms[first].0 * arms[second].0 * one.inverse_inertia()
            + arms[first].1 * arms[second].1 * other.inverse_inertia()
    };
    let between = shared(0, 1);
    let [near, far] = std::array::from_fn(|place| {
        side.get(place).map_or((0.0, 0.0), |contact| {
            let weight = shared(place, place);
            let (closing, yielding) = wanted(contact, weight);
            let speed = dot(contact.closing(bodies), normal);
            let partner = side.get(1 - place).map_or(0.0, |partner| partner.push);
            let unpressed = speed + closing - weight * contact.push - between * partner;
            (weight + yielding, unpressed)
        })
    });
    let alone = |(weight, speed): (f64, f64)| {
        if weight > 0.0 {
            libm::fmaximum_num(-speed / weight, 0.0)
        } else {
            0.0
        }
    };
    if side.len() == 1 {
        return [alone(near), 0.0];
    }
    let determinant = near.0 * far.0 - between * between;
    if determinant > 1e-12 * near.0 * far.0 {
        let both = [
            (between * far.1 - far.0 * near.1) / determinant,
            (between * near.1 - near.0 * far.1) / determinant,
        ];
        if both[0] >= 0.0 && both[1] >= 0.0 {
            return both;
        }
    }
    let first = alone(near);
    if far.1 + between * first >= 0.0 {
        return [first, 0.0];
    }
    [0.0, alone(far)]
}

/// How a soft contact answers the overlap it finds over a substep.
#[derive(Debug, Clone, Copy)]
struct Softness {
    /// Share of the overlap per second it pushes out.
    rate: f64,
    /// Share of its generalised inverse mass by which it yields to the impulse it holds.
    yielding: f64,
}

impl Softness {
    /// The stiffest contact stable over substeps of `step` seconds.
    fn new(step: f64) -> Self {
        let turn = 2.0 * PI * SWINGS_PER_SUBSTEP;
        let damped = 2.0 * CONTACT_DAMPING + turn;
        Self {
            rate: turn / step / damped,
            yielding: 1.0 / (turn * damped),
        }
    }
}

impl Contact {
    /// A contact pushing `second` away from `first` along `normal`, touching at `on_first` and
    /// `on_second` as the bodies are placed now.
    fn new(
        bodies: &[Body],
        (first, on_first): (usize, Point),
        (second, on_second): (usize, Point),
        normal: Point,
    ) -> Self {
        let drawn = |body: &Body, point: Point| {
            turned(minus(point, body.placing.position), -body.placing.angle)
        };
        Self {
            first,
            second,
            normal,
            on_first: drawn(&bodies[first], on_first),
            on_second: drawn(&bodies[second], on_second),
            arms: (
                minus(on_first, bodies[first].placing.position),
                minus(on_second, bodies[second].placing.position),
            ),
            approach: f64::INFINITY,
            pressed: false,
            paired: false,
            push: 0.0,
            grip: 0.0,
        }
    }

    /// Whether `other`, found a frame before, is this contact.
    fn continues(&self, other: &Self) -> bool {
        let near = |one: Point, two: Point| length(minus(one, two)) < SAME_CONTACT;
        (self.first, self.second) == (other.first, other.second)
            && (near(self.on_first, other.on_first) || near(self.on_second, other.on_second))
            && dot(self.normal, other.normal) > 0.9
    }

    /// Gap along the normal between the touching points as the bodies lie now, negative as they
    /// overlap.
    fn gap(&self, bodies: &[Body]) -> f64 {
        dot(
            minus(
                bodies[self.second].placing.apply(self.on_second),
                bodies[self.first].placing.apply(self.on_first),
            ),
            self.normal,
        )
    }

    /// Velocity of the touching point of the second body against that of the first.
    fn closing(&self, bodies: &[Body]) -> Point {
        minus(
            bodies[self.second].velocity_at(self.arms.1),
            bodies[self.first].velocity_at(self.arms.0),
        )
    }

    /// Kicks the two apart by `push` along the normal and `grip` across it.
    fn kick(&self, bodies: &mut [Body], push: f64, grip: f64) {
        let across = Point::new(-self.normal.y, self.normal.x);
        let impulse = plus(scaled(self.normal, push), scaled(across, grip));
        bodies[self.second].kick(self.arms.1, impulse);
        bodies[self.first].kick(self.arms.0, scaled(impulse, -1.0));
    }
}

#[derive(Default)]
struct PlacedHull {
    corners: Vec<Point>,
    /// Outward normal of each side, empty until [`PlacedHull::face`] finds them.
    normals: Vec<Point>,
    bounds: Bounds,
}

impl PlacedHull {
    /// Finds the normals of its sides once for this placing.
    fn face(&mut self) {
        if self.normals.is_empty() {
            self.normals.extend(normals(&self.corners));
        }
    }
}

/// Box around points, holding its edges exactly where a [`crate::geom::Rect`] rounds its width and
/// height. Empty by default.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    low: Point,
    high: Point,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            low: Point::new(f64::INFINITY, f64::INFINITY),
            high: Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }
}

impl Bounds {
    fn around(points: &[Point]) -> Self {
        points.iter().fold(Self::default(), |bounds, &point| {
            bounds.joined(Self {
                low: point,
                high: point,
            })
        })
    }

    /// Smallest box around both.
    fn joined(self, other: Self) -> Self {
        // Plain comparisons, as `libm::fminimum_num` is too slow for the contact search.
        let least = |one: f64, two: f64| if two < one { two } else { one };
        let most = |one: f64, two: f64| if two > one { two } else { one };
        Self {
            low: Point::new(
                least(self.low.x, other.low.x),
                least(self.low.y, other.low.y),
            ),
            high: Point::new(
                most(self.high.x, other.high.x),
                most(self.high.y, other.high.y),
            ),
        }
    }

    /// Whether the two lie within `margin` of each other along both axes.
    fn meets(self, other: Self, margin: f64) -> bool {
        self.low.x <= other.high.x + margin
            && other.low.x <= self.high.x + margin
            && self.low.y <= other.high.y + margin
            && other.low.y <= self.high.y + margin
    }
}

#[derive(Default)]
struct ContactHulls {
    hulls: Vec<PlacedHull>,
    /// Box around all the hulls.
    bounds: Bounds,
    ready: bool,
}

impl ContactHulls {
    /// Places a body's hulls once for this contact pass.
    fn prepare(&mut self, body: &Body) {
        if self.ready {
            return;
        }
        self.hulls
            .resize_with(body.hulls.len(), PlacedHull::default);
        self.bounds = Bounds::default();
        let mapping = body.placing.mapping();
        for (placed, hull) in self.hulls.iter_mut().zip(&body.hulls) {
            placed.corners.clear();
            placed.corners.extend(hull.iter().copied().map(&mapping));
            placed.normals.clear();
            placed.bounds = Bounds::around(&placed.corners);
            self.bounds = self.bounds.joined(placed.bounds);
        }
        self.ready = true;
    }
}

/// Bodies, joints, containers and the liquids in them stepped together.
#[derive(Debug, Clone, Default)]
pub(crate) struct World {
    pub(crate) bodies: Vec<Body>,
    pub(crate) joints: Vec<Joint>,
    pub(crate) containers: Vec<Container>,
    pub(crate) gusts: Vec<Gust>,
    /// Pairs of bodies drawn overlapping, not touching until they come apart.
    excluded: BTreeSet<(usize, usize)>,
    candidates: Vec<(usize, usize)>,
    /// Points where bodies may press together over this frame.
    contacts: Vec<Contact>,
    /// Damping of each tree of bodies the active joints hold together, over this frame.
    dampers: Vec<Damper>,
    /// Joints by which a keyed body pulls a point of a tree, solved with the tree, left out of the
    /// dampers and damped on their own.
    pulls: Vec<usize>,
    /// Joints of each tree of bodies the active joints hold together, solved at once, over this
    /// frame.
    trees: Vec<Tree>,
    pub(crate) granular: Granular,
    /// Hardest blow each breakable body took over the last frame, by body.
    pub(crate) blows: BTreeMap<usize, Blow>,
}

impl World {
    /// Seconds of one frame, at whose boundaries keyed placings are given.
    pub(crate) const FRAME: f64 = 1.0 / 600.0;

    /// Adds a keyed body on the point `offset` from the centre of mass of `body` as drawn, keyed
    /// there at `frames` + 1 frame boundaries, and an inactive joint free to turn by which it pulls
    /// that point on a spring of `stiffness` damped by `damping`, rigid at infinite stiffness. Gives
    /// the joint.
    pub(crate) fn add_pull(
        &mut self,
        body: usize,
        offset: Point,
        (stiffness, damping): (f64, f64),
        frames: usize,
    ) -> usize {
        let pulled = &self.bodies[body];
        let placing = Placing {
            position: pulled.placing.apply(offset),
            angle: 0.0,
        };
        let mut anchor = Body::new(1.0, 1.0, placing.position, placing, Vec::new());
        anchor.group = pulled.group;
        anchor.instance = pulled.instance;
        anchor.keyed = Some(vec![placing; frames + 1].into());
        self.bodies.push(anchor);
        self.joints.push(Joint {
            linear_compliance: 1.0 / stiffness,
            linear_damping: damping,
            compliance: f64::INFINITY,
            active: false,
            ..Joint::pin(self.bodies.len() - 1, body, Point::default(), offset)
        });
        self.pulls.push(self.joints.len() - 1);
        self.joints.len() - 1
    }

    /// Gives body `index` the mass and outlines of `redrawn`, the same body of its drawing in
    /// another state, its drawing staying where it is and moving on as it did. Gives how far the
    /// centre of mass moved as drawn.
    pub(crate) fn redraw(&mut self, index: usize, redrawn: Body) -> Point {
        let body = &mut self.bodies[index];
        let offset = minus(redrawn.drawn, body.drawn);
        body.velocity = body.velocity_at(turned(offset, body.placing.angle));
        body.placing = body.placing.about(offset);
        body.previous = body.previous.about(offset);
        if let Some(keyed) = &mut body.keyed {
            *keyed = keyed.iter().map(|placing| placing.about(offset)).collect();
        }
        body.mass = redrawn.mass;
        body.inertia = redrawn.inertia;
        body.drawn = redrawn.drawn;
        body.area = redrawn.area;
        body.fills = redrawn.fills;
        body.hulls = redrawn.hulls;
        body.solid = redrawn.solid;
        body.reach = redrawn.reach;
        for joint in &mut self.joints {
            if joint.parent == index {
                joint.parent_anchor = minus(joint.parent_anchor, offset);
            }
            if joint.child == index {
                joint.child_anchor = minus(joint.child_anchor, offset);
            }
        }
        for container in &mut self.containers {
            if container.body == index {
                for corner in &mut container.corners {
                    *corner = minus(*corner, offset);
                }
            }
        }
        self.granular.wake_all();
        offset
    }

    /// Takes `consumed` of the energy of `blow` on body `struck` out of the speed at which the two
    /// bodies close, by an impulse along the blow's normal that keeps their momentum.
    pub(crate) fn absorb(&mut self, struck: usize, blow: &Blow, consumed: f64) {
        let closing = (2.0 * blow.energy * blow.weight).sqrt();
        let left = libm::fmaximum_num(closing * closing - 2.0 * consumed * blow.weight, 0.0).sqrt();
        let impulse = scaled(blow.normal, (closing - left) / blow.weight);
        let at = turned(blow.at, self.bodies[struck].placing.angle);
        let on_other = turned(blow.on_other, self.bodies[blow.other].placing.angle);
        self.bodies[struck].kick(at, impulse);
        self.bodies[blow.other].kick(on_other, scaled(impulse, -1.0));
    }

    /// Leaves body `body` standing for nothing once broken into others, letting go every joint
    /// it takes part in.
    pub(crate) fn retire(&mut self, body: usize) {
        self.bodies[body].retire();
        for joint in &mut self.joints {
            if joint.parent == body || joint.child == body {
                joint.active = false;
            }
        }
    }

    /// Leaves every pair of bodies of different groups that overlap now out of contact until
    /// they come apart, among pairs holding a body of `groups`, or every pair when empty.
    pub(crate) fn exclude_overlapping(&mut self, groups: &[usize]) {
        let members: Vec<usize> = self
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, body)| groups.is_empty() || groups.contains(&body.group))
            .map(|(index, _)| index)
            .collect();
        for &member in &members {
            for other in 0..self.bodies.len() {
                if other == member
                    || (other < member
                        && (groups.is_empty() || groups.contains(&self.bodies[other].group)))
                {
                    continue;
                }
                let (first, second) = (member.min(other), member.max(other));
                if self.may_touch(first, second) && self.overlap(first, second) {
                    self.excluded.insert((first, second));
                }
            }
        }
    }

    /// Leaves every pair of bodies of two different groups of `groups` that overlap now out of
    /// contact until they come apart.
    pub(crate) fn exclude_among(&mut self, groups: &[usize]) {
        let members: Vec<usize> = self
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, body)| groups.contains(&body.group))
            .map(|(index, _)| index)
            .collect();
        for (place, &first) in members.iter().enumerate() {
            for &second in &members[place + 1..] {
                if self.may_touch(first, second) && self.overlap(first, second) {
                    self.excluded.insert((first, second));
                }
            }
        }
    }

    /// Whether two bodies of different groups could press together at all, a body never pressing
    /// on the container it lies in, whose inside holds it instead.
    fn may_touch(&self, first: usize, second: usize) -> bool {
        let (one, other) = (&self.bodies[first], &self.bodies[second]);
        let held_by = |body: &Body, holder: &Body| {
            body.contained.is_some_and(|container| {
                self.bodies[self.containers[container].body].group == holder.group
            })
        };
        one.group != other.group
            && !held_by(one, other)
            && !held_by(other, one)
            && (one.keyed.is_none() || other.keyed.is_none())
            && !one.hulls.is_empty()
            && !other.hulls.is_empty()
    }

    fn overlap(&self, first: usize, second: usize) -> bool {
        let (one, other) = (&self.bodies[first], &self.bodies[second]);
        if length(minus(one.placing.position, other.placing.position)) > one.reach + other.reach {
            return false;
        }
        let hulls = other.placed_hulls();
        one.placed_hulls().iter().any(|hull| {
            hulls
                .iter()
                .any(|second| overlapping(hull, second, TOUCHING))
        })
    }

    /// Pairs of bodies, the lower first, that both follow their keys and pass through each
    /// other. A pair lying as `met` last found it is not looked at again.
    pub(crate) fn passing_through(
        &self,
        met: &mut BTreeMap<(usize, usize), Meeting>,
    ) -> Vec<(usize, usize)> {
        let solids: Vec<(usize, &Body, &Rc<Solid>)> = self
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, body)| body.keyed.is_some())
            .filter_map(|(index, body)| Some((index, body, body.solid.as_ref()?)))
            .collect();
        let mut pairs = Vec::new();
        for (place, &(first, one, solid)) in solids.iter().enumerate() {
            for &(second, other, other_solid) in &solids[place + 1..] {
                debug_assert_ne!(one.group, other.group, "one body of a group paints");
                let lying = [(one.drawn, one.placing), (other.drawn, other.placing)];
                let known = met.get(&(first, second)).filter(|known| {
                    known.lying == lying
                        && Rc::ptr_eq(&known.solids[0], solid)
                        && Rc::ptr_eq(&known.solids[1], other_solid)
                });
                let passes = known.map_or_else(
                    || solid.passes_through(lying[0], other_solid, lying[1]),
                    |known| known.passes,
                );
                if known.is_none() {
                    let solids = [Rc::clone(solid), Rc::clone(other_solid)];
                    met.insert(
                        (first, second),
                        Meeting {
                            solids,
                            lying,
                            passes,
                        },
                    );
                }
                if passes {
                    pairs.push((first, second));
                }
            }
        }
        pairs
    }

    /// Collects nearby pairs in body order.
    fn contact_candidates(&self, duration: f64, candidates: &mut Vec<(usize, usize)>) {
        let mut active: Vec<(usize, f64)> = (0..self.bodies.len())
            .filter(|&index| !self.bodies[index].hulls.is_empty())
            .map(|index| (index, length(self.bodies[index].velocity)))
            .collect();
        active.sort_unstable_by(|&(first, _), &(second, _)| {
            self.bodies[first]
                .placing
                .position
                .x
                .total_cmp(&self.bodies[second].placing.position.x)
        });
        let maximum_reach = active
            .iter()
            .map(|&(index, _)| self.bodies[index].reach)
            .fold(0.0, libm::fmaximum_num);
        let maximum_speed = active
            .iter()
            .map(|&(_, speed)| speed)
            .fold(0.0, libm::fmaximum_num);
        candidates.clear();
        for (offset, &(first, speed)) in active.iter().enumerate() {
            let one = &self.bodies[first];
            let bound =
                (one.reach + maximum_reach + MARGIN + duration * (speed + maximum_speed)).next_up();
            for &(second, second_speed) in &active[offset + 1..] {
                let other = &self.bodies[second];
                if other.placing.position.x - one.placing.position.x > bound {
                    break;
                }
                let pair = (first.min(second), first.max(second));
                let reach = one.reach + other.reach + MARGIN + duration * (speed + second_speed);
                if length(minus(one.placing.position, other.placing.position)) <= reach
                    && self.may_touch(pair.0, pair.1)
                    && !self.excluded.contains(&pair)
                {
                    candidates.push(pair);
                }
            }
        }
        candidates.sort_unstable();
    }

    /// Steps the world through one frame of `length` seconds from `time`, the keyed bodies
    /// following their placings `frame` and `frame + 1` and the liquids `presses` gives lifting
    /// and holding back the bodies lying in them.
    pub(crate) fn frame(&mut self, time: f64, length: f64, frame: usize, presses: &mut [Press]) {
        self.blows.clear();
        let mut excluded = std::mem::take(&mut self.excluded);
        excluded.retain(|&(first, second)| self.overlap(first, second));
        self.excluded = excluded;
        let mut candidates = std::mem::take(&mut self.candidates);
        self.contact_candidates(length, &mut candidates);
        self.candidates = candidates;
        let before: Vec<Point> = self
            .bodies
            .iter()
            .map(|body| body.placing.position)
            .collect();
        let step = length / f64::from(SUBSTEPS);
        self.dampers = self.dampers(step);
        self.trees = self.trees();
        let grained = !self.granular.grains.is_empty();
        if grained {
            self.prepare_grains(time, length);
        }
        self.contacts = self.contacts(length);
        for press in presses.iter_mut() {
            press.sink(&self.bodies);
        }
        for substep in 0..SUBSTEPS {
            let progress = f64::from(substep + 1) / f64::from(SUBSTEPS);
            self.substep(
                time + step * f64::from(substep),
                step,
                frame,
                progress,
                presses,
            );
        }
        self.rebound(length);
        self.leave_containers();
        self.enter_containers(&before);
        if grained {
            self.settle_grains(time, length);
            self.cross_grains();
        }
    }

    /// Damping of each tree of bodies the active joints hold together, for substeps of `step`
    /// seconds, built from where the bodies are now.
    fn dampers(&self, step: f64) -> Vec<Damper> {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.bodies.len()];
        let mut held = vec![false; self.bodies.len()];
        for (index, joint) in self.joints.iter().enumerate() {
            if joint.active && !self.pulls.contains(&index) {
                children[joint.parent].push(index);
                held[joint.child] = true;
            }
        }
        (0..self.bodies.len())
            .filter(|&root| !held[root] && !children[root].is_empty())
            .filter_map(|root| Damper::new(&self.bodies, &self.joints, &children, root, step))
            .collect()
    }

    /// Joints of each tree of bodies the active joints other than the pulls hold together, as
    /// the bodies are keyed now. A tree hangs from a joint whose parent is keyed, or from a body
    /// free to move that hangs from no joint.
    fn trees(&self) -> Vec<Tree> {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.bodies.len()];
        let mut pulled: Vec<Vec<usize>> = vec![Vec::new(); self.bodies.len()];
        let mut hung = vec![false; self.bodies.len()];
        let mut roots = Vec::new();
        for (index, joint) in self.joints.iter().enumerate() {
            if !joint.active || self.bodies[joint.child].keyed.is_some() {
                continue;
            }
            if self.pulls.contains(&index) {
                pulled[joint.child].push(index);
                continue;
            }
            hung[joint.child] = true;
            if self.bodies[joint.parent].keyed.is_some() {
                roots.push(Node::Joint(index));
            } else {
                children[joint.parent].push(index);
            }
        }
        roots.extend(
            (0..self.bodies.len())
                .filter(|&body| {
                    !hung[body] && (!children[body].is_empty() || !pulled[body].is_empty())
                })
                .map(|body| Node::Body(body, None)),
        );
        roots
            .into_iter()
            .map(|root| Tree::new(root, &children, &pulled, &self.bodies, &self.joints))
            .collect()
    }

    fn substep(
        &mut self,
        time: f64,
        step: f64,
        frame: usize,
        progress: f64,
        presses: &mut [Press],
    ) {
        for press in presses.iter_mut() {
            press.press(&mut self.bodies, step);
        }
        for body in &mut self.bodies {
            body.previous = body.placing;
            if let Some(next) = body.keyed_at(frame, progress) {
                body.follow(next, step);
                continue;
            }
            let force = wind(
                &self.gusts,
                body.instance,
                time,
                body.area,
                Point::new(0.0, body.gravity * body.mass),
            );
            body.gained = length(force) / body.mass;
            body.velocity = plus(body.velocity, scaled(force, step / body.mass));
        }
        self.mark_grains();
        self.gain_grains(time, step);
        self.meet_grains(time, step);
        self.meet_contacts();
        let softness = Some(Softness::new(step));
        self.solve_grains(step);
        self.solve_contacts(step, softness);
        for body in &mut self.bodies {
            if let Some(next) = body.keyed_at(frame, progress) {
                body.placing = next;
                continue;
            }
            body.placing.position = plus(body.placing.position, scaled(body.velocity, step));
            body.placing.angle += body.spin * step;
        }
        for tree in &mut self.trees {
            tree.solve(&mut self.bodies, &self.joints, step);
        }
        for body in &mut self.bodies {
            body.follow(body.placing, step);
        }
        self.move_grains(time, step);
        self.part_grains(step);
        self.solve_contacts(step, None);
        for damper in &self.dampers {
            damper.damp(&mut self.bodies, &self.joints, step);
        }
        let pulls = std::mem::take(&mut self.pulls);
        for &pull in &pulls {
            self.damp_pull(pull, step);
        }
        self.pulls = pulls;
        for joint in &mut self.joints {
            joint.flow = 0.0;
            if !joint.active || !joint.yield_angle.is_finite() {
                continue;
            }
            let excess =
                joint.angle(&self.bodies) - joint.set - joint.hardening * (joint.set - joint.rest);
            if excess.abs() > joint.yield_angle {
                let moved =
                    (excess - excess.signum() * joint.yield_angle) / (1.0 + joint.hardening);
                joint.set += moved;
                joint.flow = moved / step;
            }
        }
    }

    /// Slows how fast the point a pull holds moves from its place by the pull's damping over a
    /// substep of `step` seconds.
    fn damp_pull(&mut self, index: usize, step: f64) {
        let joint = &self.joints[index];
        if !joint.active || joint.linear_damping <= 0.0 {
            return;
        }
        let (parent, child) = (joint.parent, joint.child);
        let (parent_offset, child_offset) = (
            turned(joint.parent_anchor, self.bodies[parent].placing.angle),
            turned(joint.child_anchor, self.bodies[child].placing.angle),
        );
        let relative = minus(
            self.bodies[child].velocity_at(child_offset),
            self.bodies[parent].velocity_at(parent_offset),
        );
        let speed = length(relative);
        if speed > 1e-12 {
            let normal = scaled(relative, 1.0 / speed);
            let weight = self.bodies[parent].weight(parent_offset, normal)
                + self.bodies[child].weight(child_offset, normal);
            let rate = joint.linear_damping * step;
            let impulse = scaled(normal, -rate * speed / (1.0 + rate * weight));
            self.bodies[child].kick(child_offset, impulse);
            self.bodies[parent].kick(parent_offset, scaled(impulse, -1.0));
        }
    }

    /// Keeps the blow of `contact` on each breakable body of it, when it is the hardest that body
    /// took this frame.
    fn record_blow(&mut self, contact: &Contact) {
        let (first, second) = (contact.first, contact.second);
        if !self.bodies[first].breakable && !self.bodies[second].breakable {
            return;
        }
        let (first_offset, second_offset) = contact.arms;
        let closing = -contact.approach;
        let weight = self.bodies[first].weight(first_offset, contact.normal)
            + self.bodies[second].weight(second_offset, contact.normal);
        if closing <= 0.0 || weight <= 0.0 {
            return;
        }
        let energy = closing * closing / (2.0 * weight);
        for (struck, at, other, on_other, normal) in [
            (
                first,
                contact.on_first,
                second,
                contact.on_second,
                scaled(contact.normal, -1.0),
            ),
            (
                second,
                contact.on_second,
                first,
                contact.on_first,
                contact.normal,
            ),
        ] {
            if self.bodies[struck].breakable
                && self
                    .blows
                    .get(&struck)
                    .is_none_or(|hardest| energy > hardest.energy)
            {
                self.blows.insert(
                    struck,
                    Blow {
                        energy,
                        at,
                        other,
                        on_other,
                        normal,
                        weight,
                    },
                );
            }
        }
    }

    /// Points where bodies press together or may over the next `length` seconds, each starting
    /// from the impulses it bore when found a frame before.
    fn contacts(&self, length: f64) -> Vec<Contact> {
        let mut hulls = Vec::new();
        hulls.resize_with(self.bodies.len(), ContactHulls::default);
        let mut contacts = Vec::new();
        for &(first, second) in &self.candidates {
            let margin =
                CLOSING + self.bodies[first].swept(length) + self.bodies[second].swept(length);
            hulls[first].prepare(&self.bodies[first]);
            hulls[second].prepare(&self.bodies[second]);
            let (below, above) = hulls.split_at_mut(second);
            let (one, other) = (&mut below[first], &mut above[0]);
            if !one.bounds.meets(other.bounds, margin) {
                continue;
            }
            for hull in &mut one.hulls {
                if !hull.bounds.meets(other.bounds, margin) {
                    continue;
                }
                for second_hull in &mut other.hulls {
                    if !hull.bounds.meets(second_hull.bounds, margin) {
                        continue;
                    }
                    hull.face();
                    second_hull.face();
                    if let Some((normal, points)) = manifold(hull, second_hull, margin) {
                        let start = contacts.len();
                        contacts.extend(points.into_iter().map(|(on_first, on_second)| {
                            Contact::new(
                                &self.bodies,
                                (first, on_first),
                                (second, on_second),
                                normal,
                            )
                        }));
                        contacts[start].paired = contacts.len() == start + 2;
                    }
                }
            }
        }
        for (index, body) in self.bodies.iter().enumerate() {
            let Some(container) = body.contained.map(|container| &self.containers[container])
            else {
                continue;
            };
            let margin = CLOSING + body.swept(length) + self.bodies[container.body].swept(length);
            let (corners, (mouth, _, inward)) = container.placed(&self.bodies);
            let sides = inward_sides(&corners);
            hulls[index].prepare(body);
            for hull in &hulls[index].hulls {
                let mut met: Vec<(Point, Point, Point)> = hull
                    .corners
                    .iter()
                    .filter(|&&point| dot(minus(point, mouth), inward) > 0.0)
                    .flat_map(|&point| {
                        walls_near(&corners, &sides, container.opening, point, margin)
                            .into_iter()
                            .map(move |(wall, normal)| (normal, wall, point))
                    })
                    .collect();
                let gap = |&(normal, wall, point): &(Point, Point, Point)| {
                    dot(minus(point, wall), normal)
                };
                met.sort_by(|one, other| {
                    (one.0.x.total_cmp(&other.0.x)).then(one.0.y.total_cmp(&other.0.y))
                });
                for wall in met.chunk_by(|one, other| dot(one.0, other.0) > 1.0 - 1e-12) {
                    // The deepest point and the one furthest from it bear the hull as one pair.
                    let deepest = *wall
                        .iter()
                        .min_by(|one, other| gap(one).total_cmp(&gap(other)))
                        .expect("a wall is met at a point");
                    let from = |point: Point| point.distance(deepest.2);
                    let furthest = wall
                        .iter()
                        .copied()
                        .max_by(|one, other| from(one.2).total_cmp(&from(other.2)))
                        .filter(|furthest| from(furthest.2) > 0.0);
                    let start = contacts.len();
                    contacts.extend([Some(deepest), furthest].into_iter().flatten().map(
                        |(normal, wall, point)| {
                            Contact::new(
                                &self.bodies,
                                (container.body, wall),
                                (index, point),
                                normal,
                            )
                        },
                    ));
                    contacts[start].paired = furthest.is_some();
                }
            }
        }
        self.carry_on(&mut contacts);
        contacts
    }

    /// Starts each of `contacts` from the impulses it bore when found a frame before.
    fn carry_on(&self, contacts: &mut [Contact]) {
        for contact in contacts {
            if let Some(before) = self
                .contacts
                .iter()
                .find(|before| contact.continues(before))
            {
                contact.push = before.push;
                contact.grip = before.grip;
            }
        }
    }

    /// Starts each contact from the impulses it bore over the last substep, noting how fast those
    /// that have not pressed yet close.
    fn meet_contacts(&mut self) {
        for contact in &mut self.contacts {
            if !contact.pressed {
                let speed = dot(contact.closing(&self.bodies), contact.normal);
                contact.approach = libm::fminimum_num(contact.approach, speed);
            }
        }
        for contact in &self.contacts {
            contact.kick(&mut self.bodies, contact.push, contact.grip);
        }
    }

    /// Stops bodies from closing their gaps within a substep of `step` seconds and from sliding
    /// faster than friction lets them, pushing overlapping ones apart by `softness` when given.
    fn solve_contacts(&mut self, step: f64, softness: Option<Softness>) {
        let mut contacts = std::mem::take(&mut self.contacts);
        for side in sides_mut(&mut contacts) {
            let bodies = &mut self.bodies;
            let pushes = pressed_apart(side, bodies, |contact, weight| {
                let gap = contact.gap(bodies);
                match softness {
                    _ if gap > 0.0 => (gap / step, 0.0),
                    Some(softness) => (
                        libm::fmaximum_num(
                            libm::fminimum_num(softness.rate * gap, -LEAST_PUSH_OUT),
                            libm::fmaximum_num(gap / step, -PUSH_OUT),
                        ),
                        weight * softness.yielding,
                    ),
                    None => (0.0, 0.0),
                }
            });
            for (contact, push) in side.iter_mut().zip(pushes) {
                contact.kick(bodies, push - contact.push, 0.0);
                contact.push = push;
                contact.pressed |= push > 0.0;
            }
            for contact in side {
                let (one, other) = (&bodies[contact.first], &bodies[contact.second]);
                let across = Point::new(-contact.normal.y, contact.normal.x);
                let weight =
                    one.weight(contact.arms.0, across) + other.weight(contact.arms.1, across);
                if weight <= 0.0 {
                    continue;
                }
                let most = libm::fmaximum_num(one.friction, other.friction) * contact.push;
                let sliding = dot(contact.closing(bodies), across);
                let grip = (contact.grip - sliding / weight).clamp(-most, most);
                contact.kick(bodies, 0.0, grip - contact.grip);
                contact.grip = grip;
            }
        }
        self.contacts = contacts;
    }

    /// Has bodies that met over this frame of `length` seconds part at the larger of their
    /// restitutions times the speed they met at, when that speed is more than twice what gravity
    /// and wind give them over a frame, so what rests stays at rest, and keeps their blows.
    fn rebound(&mut self, length: f64) {
        let mut contacts = std::mem::take(&mut self.contacts);
        for contact in contacts.iter().filter(|contact| contact.pressed) {
            self.record_blow(contact);
        }
        for side in sides_mut(&mut contacts) {
            let (one, other) = (&self.bodies[side[0].first], &self.bodies[side[0].second]);
            let restitution = libm::fmaximum_num(one.restitution, other.restitution);
            let resting = -2.0 * (one.gained + other.gained) * length;
            let met = |contact: &Contact| contact.pressed && contact.approach < resting;
            if restitution <= 0.0 || !side.iter().any(met) {
                continue;
            }
            let held: Vec<f64> = side.iter().map(|contact| contact.push).collect();
            for contact in side.iter_mut() {
                contact.push = 0.0;
            }
            let pushes = pressed_apart(side, &self.bodies, |contact, _| {
                let parting = if met(contact) {
                    restitution * contact.approach
                } else {
                    0.0
                };
                (parting, 0.0)
            });
            for ((contact, push), held) in side.iter_mut().zip(pushes).zip(held) {
                contact.kick(&mut self.bodies, push, 0.0);
                contact.push = held;
            }
        }
        self.contacts = contacts;
    }

    /// Lets each group out of its container once its centres of mass and its outline all lie back
    /// past the container's opening.
    fn leave_containers(&mut self) {
        let openings: Vec<(Point, Point)> = self
            .containers
            .iter()
            .map(|container| {
                let (_, (start, _, inward)) = container.placed(&self.bodies);
                (start, inward)
            })
            .collect();
        let mut staying = BTreeSet::new();
        for body in &self.bodies {
            let Some((start, inward)) = body.contained.map(|container| openings[container]) else {
                continue;
            };
            let within = |point: &Point| dot(minus(*point, start), inward) > 0.0;
            if within(&body.placing.position) || body.placed_hulls().iter().flatten().any(within) {
                staying.insert(body.group);
            }
        }
        for body in &mut self.bodies {
            if !staying.contains(&body.group) {
                body.contained = None;
            }
        }
    }

    /// Puts each free group lying in a container as the world stands inside it.
    pub(crate) fn contain(&mut self) {
        let here: Vec<Point> = self
            .bodies
            .iter()
            .map(|body| body.placing.position)
            .collect();
        self.enter_containers(&here);
    }

    /// Centres of mass of the bodies lying in the inside of container `container` that move
    /// against it faster than `speed` scene units per second.
    pub(crate) fn moving_in(&self, container: usize, speed: f64) -> Vec<Point> {
        let carrier = &self.bodies[self.containers[container].body];
        self.bodies
            .iter()
            .filter(|body| body.contained == Some(container))
            .filter(|body| {
                let borne =
                    carrier.velocity_at(minus(body.placing.position, carrier.placing.position));
                length(minus(body.velocity, borne)) > speed
            })
            .map(|body| body.placing.position)
            .collect()
    }

    /// Puts each free group inside a container once its outline passes the container's opening,
    /// every point of it past the opening lying in the inside or sunk into the container and every
    /// other point over the mouth, or once the centre of mass of one of its bodies crosses the
    /// mouth this frame, as for a group straddling the rim.
    fn enter_containers(&mut self, before: &[Point]) {
        for (index, container) in self.containers.iter().enumerate() {
            let (corners, (left, right, normal)) = container.placed(&self.bodies);
            let (span, owner) = (minus(right, left), self.bodies[container.body].group);
            let past = |point: Point| dot(minus(point, left), normal);
            let sunk = |point: Point| {
                self.bodies
                    .iter()
                    .filter(|body| body.group == owner)
                    .any(|body| {
                        let drawn =
                            turned(minus(point, body.placing.position), -body.placing.angle);
                        body.hulls
                            .iter()
                            .any(|hull| super::rig::inside([hull.as_slice()], drawn))
                    })
            };
            let inside =
                |point: Point| beyond(&corners, container.opening, point).is_none() || sunk(point);
            let over = |point: Point| {
                let along = dot(minus(point, left), span);
                (-1e-9..=dot(span, span) + 1e-9).contains(&along)
            };
            let mut outlined: BTreeMap<usize, (bool, bool)> = BTreeMap::new();
            let mut entering = BTreeSet::new();
            for (body, candidate) in self.bodies.iter().enumerate() {
                if candidate.contained.is_some()
                    || candidate.keyed.is_some()
                    || candidate.group == owner
                {
                    continue;
                }
                let (from, to) = (before[body], candidate.placing.position);
                if past(from) < 0.0
                    && past(to) >= 0.0
                    && crosses(from, to, left, right)
                    && inside(to)
                {
                    entering.insert(candidate.group);
                }
                let (passed, clean) = outlined.entry(candidate.group).or_insert((false, true));
                for drawn in candidate.hulls.iter().flatten() {
                    let point = candidate.placing.apply(*drawn);
                    let through = past(point) > 0.0;
                    *passed |= through;
                    *clean &= if through { inside(point) } else { over(point) };
                }
            }
            entering.extend(
                outlined
                    .into_iter()
                    .filter_map(|(group, (passed, clean))| (passed && clean).then_some(group)),
            );
            for body in &mut self.bodies {
                if entering.contains(&body.group) && !body.retired {
                    body.contained = Some(index);
                }
            }
        }
    }
}

/// One way a tree of bodies held by joints moves.
#[derive(Debug, Clone)]
struct Way {
    /// Joint that gives this way, none for a whole tree no keyed body holds.
    joint: Option<usize>,
    /// Unit direction it slides what it moves, or none where it turns it about `point`.
    along: Option<Point>,
    point: Point,
    damping: f64,
}

impl Way {
    /// Velocity and spin it gives a body at `position` moving one unit its way.
    fn motion(&self, position: Point) -> (Point, f64) {
        if let Some(along) = self.along {
            (along, 0.0)
        } else {
            let arm = minus(position, self.point);
            (Point::new(-arm.y, arm.x), 1.0)
        }
    }
}

/// Damping of the joints of one tree of bodies, the tree moving only the ways its joints let it,
/// so each joint's damping meets the inertia it swings.
#[derive(Debug, Clone)]
struct Damper {
    ways: Vec<Way>,
    /// Each body of the tree, where it lay as the damper was built, and the ways that move it.
    bodies: Vec<(usize, Point, Vec<usize>)>,
    /// Lower triangle, row by row, of the Cholesky factor of the inertia of the tree over its ways
    /// plus its damping over a substep.
    factor: Vec<f64>,
}

impl Damper {
    /// Damping of the tree of `bodies` held from `root` through the joints each body is the
    /// parent of, `children`, over substeps of `step` seconds, none when nothing damps it.
    fn new(
        bodies: &[Body],
        joints: &[Joint],
        children: &[Vec<usize>],
        root: usize,
        step: f64,
    ) -> Option<Self> {
        let mut ways = Vec::new();
        if bodies[root].keyed.is_none() {
            let point = bodies[root].placing.position;
            for along in [Some(Point::new(1.0, 0.0)), Some(Point::new(0.0, 1.0)), None] {
                ways.push(Way {
                    joint: None,
                    along,
                    point,
                    damping: 0.0,
                });
            }
        }
        let mut moved: Vec<(usize, Point, Vec<usize>)> = vec![(
            root,
            bodies[root].placing.position,
            (0..ways.len()).collect(),
        )];
        let mut next = 0;
        while let Some((body, _, carried)) = moved.get(next) {
            let (body, carried): (usize, Vec<usize>) = (*body, carried.clone());
            for &index in &children[body] {
                let joint = &joints[index];
                let child = &bodies[joint.child];
                let point = plus(
                    child.placing.position,
                    turned(joint.child_anchor, child.placing.angle),
                );
                let mut own = carried.clone();
                let mut give = |along: Option<Point>, damping: f64| {
                    own.push(ways.len());
                    ways.push(Way {
                        joint: Some(index),
                        along,
                        point,
                        damping,
                    });
                };
                if joint.linear_compliance > 0.0 {
                    give(Some(Point::new(1.0, 0.0)), joint.linear_damping);
                    give(Some(Point::new(0.0, 1.0)), joint.linear_damping);
                }
                if joint.compliance > 0.0 {
                    give(None, joint.damping);
                }
                moved.push((joint.child, child.placing.position, own));
            }
            next += 1;
        }
        if ways.iter().all(|way| way.damping <= 0.0) {
            return None;
        }
        let count = ways.len();
        let mut matrix = vec![0.0; count * count];
        for (body, position, carried) in &moved {
            let body = &bodies[*body];
            for &first in carried {
                let (velocity, spin) = ways[first].motion(*position);
                for &second in carried {
                    let (other, turn) = ways[second].motion(*position);
                    matrix[first * count + second] +=
                        body.mass * dot(velocity, other) + body.inertia * spin * turn;
                }
            }
        }
        for (index, way) in ways.iter().enumerate() {
            matrix[index * count + index] += step * way.damping;
        }
        let factor = cholesky(matrix, count);
        Some(Self {
            ways,
            bodies: moved,
            factor,
        })
    }

    /// Slows the ways the joints of the tree give by their damping over a substep of `step`
    /// seconds, the whole tree answering.
    fn damp(&self, bodies: &mut [Body], joints: &[Joint], step: f64) {
        let mut change: Vec<f64> = self
            .ways
            .iter()
            .map(|way| {
                let Some(index) = way.joint.filter(|_| way.damping > 0.0) else {
                    return 0.0;
                };
                let joint = &joints[index];
                let rate = match way.along {
                    Some(along) => {
                        let (parent, child) = (&bodies[joint.parent], &bodies[joint.child]);
                        dot(
                            minus(
                                child.velocity_at(turned(joint.child_anchor, child.placing.angle)),
                                parent
                                    .velocity_at(turned(joint.parent_anchor, parent.placing.angle)),
                            ),
                            along,
                        )
                    }
                    None => joint.speed(bodies) - joint.flow,
                };
                -step * way.damping * rate
            })
            .collect();
        substitute(&self.factor, &mut change);
        for (body, position, carried) in &self.bodies {
            let body = &mut bodies[*body];
            for &way in carried {
                let (velocity, spin) = self.ways[way].motion(*position);
                body.velocity = plus(body.velocity, scaled(velocity, change[way]));
                body.spin += spin * change[way];
            }
        }
    }
}

/// Three by three matrix, of which a block of a tree's system uses the leading rows and columns.
type Block = [[f64; 3]; 3];

/// A body or a joint of a tree.
#[derive(Debug, Clone, Copy)]
enum Node {
    /// A body free to move, and the joint it hangs from in the tree.
    Body(usize, Option<usize>),
    /// A joint whose child is a body of the tree and whose parent is too, or is keyed.
    Joint(usize),
    /// A pull on a body of the tree, hanging from that body.
    Pull(usize),
}

/// One node's share of the system of a tree, as it is solved, of two rows for a pull, which lets
/// what it holds turn, and of three for a body or a joint.
#[derive(Debug, Clone, Copy, Default)]
struct Share {
    diagonal: Block,
    /// The node's rows of the columns of the node it hangs from.
    coupling: Block,
    /// The diagonal solved against the coupling.
    link: Block,
    /// Right side, then the solution.
    value: [f64; 3],
    /// The diagonal solved against the right side.
    alone: [f64; 3],
    /// Impulse of a joint over the passes of this substep.
    impulse: [f64; 3],
    /// Impulse of a joint over the substep before.
    tension: [f64; 3],
    /// Turning stiffness the tensions of the joints of a body add to it.
    stiffening: f64,
}

impl Share {
    /// Solves the `ROWS` rows of the node for its link and its own part of the solution, and takes
    /// them out of the rows of `up`, the node it hangs from.
    fn fold_into<const ROWS: usize>(&mut self, up: &mut Self) -> Option<()> {
        let mut right = [[0.0; 4]; 3];
        for (row, sides) in right.iter_mut().enumerate() {
            sides[..3].copy_from_slice(&self.coupling[row]);
            sides[3] = self.value[row];
        }
        let solution = solved::<4, ROWS>(self.diagonal, right)?;
        for (row, [first, second, third, alone]) in solution.into_iter().enumerate() {
            self.link[row] = [first, second, third];
            self.alone[row] = alone;
        }
        for first in 0..3 {
            for second in 0..3 {
                up.diagonal[first][second] -=
                    total::<ROWS>(|row| self.coupling[row][first] * self.link[row][second]);
            }
            up.value[first] -= total::<ROWS>(|row| self.link[row][first] * self.value[row]);
        }
        Some(())
    }
}

/// How one node of a tree lies before a solve.
#[derive(Debug, Clone, Copy, Default)]
struct Lie {
    /// How a body is turned.
    turn: Turn,
    /// Where a joint sits from the centres of mass of its parent and of its child.
    offsets: (Point, Point),
    /// How far the point of a joint on its child is from where its parent holds it.
    gap: Point,
    /// Radians a joint is turned past its set.
    past: f64,
}

impl Lie {
    /// How `joint` lies with its point `offsets` from the centres of mass of its bodies.
    fn of(joint: &Joint, bodies: &[Body], offsets: (Point, Point)) -> Self {
        let (parent, child) = (&bodies[joint.parent], &bodies[joint.child]);
        Self {
            turn: Turn::default(),
            offsets,
            gap: minus(
                plus(child.placing.position, offsets.1),
                plus(plus(parent.placing.position, offsets.0), joint.offset),
            ),
            past: joint.angle(bodies) - joint.set,
        }
    }
}

/// Share of what the springs change about where a joint ends a substep that pulls it, which
/// takes no swing away. A lone spring needs a quarter to stay bounded, and one next to pins more.
const SPRING_CHANGE_SHARE: f64 = 0.5;

/// Share of how far a joint moves over a substep that pulls it, which calms the swings too fast
/// for the substeps to follow.
const SPRING_MOVE_SHARE: f64 = 0.1;

/// How the springs of a joint pull over one substep.
///
/// A spring pulled only by where it ends the substep loses swing to the length of the step, and
/// one pulled only by where it starts gains without bound once it is stiff.
#[derive(Debug, Clone, Copy, Default)]
struct Spring {
    /// Gap and turn the springs give by for an impulse.
    softness: [f64; 2],
    /// Gap and turn added to those the joint ends the substep with.
    gap: Point,
    past: f64,
}

impl Spring {
    /// The springs of `joint` over a substep of `step` seconds, its bodies placed where they
    /// would end it without them.
    fn of(joint: &Joint, bodies: &[Body], step: f64) -> Self {
        let taken = SPRING_CHANGE_SHARE + SPRING_MOVE_SHARE;
        let softness = |compliance: f64| compliance / (step * step * taken);
        let (starting, ending) = (
            (1.0 - SPRING_MOVE_SHARE) / taken,
            -SPRING_CHANGE_SHARE / taken,
        );
        let mut spring = Self::default();
        if joint.linear_compliance > 0.0 {
            let gap = |place: fn(&Body) -> Placing| {
                let (parent, child) = (place(&bodies[joint.parent]), place(&bodies[joint.child]));
                minus(
                    child.apply(joint.child_anchor),
                    plus(parent.apply(joint.parent_anchor), joint.offset),
                )
            };
            spring.softness[0] = softness(joint.linear_compliance);
            spring.gap = plus(
                scaled(gap(|body| body.previous), starting),
                scaled(gap(|body| body.placing), ending),
            );
        }
        if joint.compliance > 0.0 && joint.compliance.is_finite() {
            let before = bodies[joint.child].previous.angle - bodies[joint.parent].previous.angle;
            spring.softness[1] = softness(joint.compliance);
            spring.past =
                starting * (before - joint.set) + ending * (joint.angle(bodies) - joint.set);
        }
        spring
    }
}

/// Solves of a tree's system in one substep, most.
const MOST_TREE_PASSES: usize = 64;

/// Gap in scene units or turn in radians a joint that lets it open by nothing may keep after a
/// substep.
const PIN_TOLERANCE: f64 = 1e-6;

/// The bodies free to move of one tree, the joints between them and the pulls on them, whose gaps
/// and turns are closed together by solves of the system of the bodies' masses and the joints'
/// rows, which the tree keeps free of fill when its leaves are solved first.
///
/// A rigid pull yields as a spring that moves the mass of the whole tree across its gap in one
/// substep, so a point pulled beyond the reach of the tree stops at that reach. The impulse each
/// joint bore over the substep before stiffens the turn of the bodies it holds where it draws
/// their points outward, as tension keeps a stretched chain straight.
#[derive(Debug, Clone)]
struct Tree {
    /// Each node, leaves first, with the place in this list of the node it hangs from.
    nodes: Vec<(Node, Option<usize>)>,
    shares: Vec<Share>,
    lies: Vec<Lie>,
    springs: Vec<Spring>,
    mass: f64,
}

impl Tree {
    /// The tree of `bodies` hanging from `root` through the joints each body is the parent of,
    /// `children`, and bearing the pulls on each body, `pulled`.
    fn new(
        root: Node,
        children: &[Vec<usize>],
        pulled: &[Vec<usize>],
        bodies: &[Body],
        joints: &[Joint],
    ) -> Self {
        let mut nodes = vec![(root, None)];
        let mut next = 0;
        while let Some(&(node, _)) = nodes.get(next) {
            match node {
                Node::Body(body, _) => {
                    nodes.extend(
                        children[body]
                            .iter()
                            .map(|&joint| (Node::Joint(joint), Some(next))),
                    );
                    nodes.extend(
                        pulled[body]
                            .iter()
                            .map(|&joint| (Node::Pull(joint), Some(next))),
                    );
                }
                Node::Joint(joint) => {
                    nodes.push((Node::Body(joints[joint].child, Some(joint)), Some(next)));
                }
                Node::Pull(_) => {}
            }
            next += 1;
        }
        let last = nodes.len() - 1;
        nodes.reverse();
        for (_, parent) in &mut nodes {
            *parent = parent.map(|place| last - place);
        }
        let mass = nodes
            .iter()
            .filter_map(|&(node, _)| match node {
                Node::Body(body, _) => Some(bodies[body].mass),
                Node::Joint(_) | Node::Pull(_) => None,
            })
            .sum();
        Self {
            shares: vec![Share::default(); nodes.len()],
            lies: vec![Lie::default(); nodes.len()],
            springs: vec![Spring::default(); nodes.len()],
            nodes,
            mass,
        }
    }

    /// Moves the bodies of the tree by the impulses that close the gaps and the turns from their
    /// sets of all its joints and pulls at once, each against its compliance over a substep of
    /// `step` seconds.
    fn solve(&mut self, bodies: &mut [Body], joints: &[Joint], step: f64) {
        for share in &mut self.shares {
            *share = Share {
                tension: share.impulse,
                ..Share::default()
            };
        }
        for (&(node, _), spring) in self.nodes.iter().zip(&mut self.springs) {
            if let Node::Joint(joint) | Node::Pull(joint) = node {
                *spring = Spring::of(&joints[joint], bodies, step);
            }
        }
        for pass in 0..MOST_TREE_PASSES {
            let left = self.lie(bodies, joints);
            if pass > 0 && left <= PIN_TOLERANCE {
                return;
            }
            self.gather(bodies, joints);
            if self.eliminate().is_none() {
                return;
            }
            for (&(node, _), share) in self.nodes.iter().zip(&mut self.shares) {
                match node {
                    Node::Body(body, _) => {
                        let body = &mut bodies[body];
                        body.placing.position = plus(
                            body.placing.position,
                            Point::new(share.value[0], share.value[1]),
                        );
                        body.placing.angle += share.value[2];
                    }
                    Node::Joint(_) | Node::Pull(_) => {
                        for (impulse, value) in share.impulse.iter_mut().zip(share.value) {
                            *impulse -= value;
                        }
                    }
                }
            }
        }
    }

    /// Reads how the bodies of the tree lie now, from the root on, and gives the largest gap or
    /// turn left by a joint that lets it open by nothing.
    fn lie(&mut self, bodies: &[Body], joints: &[Joint]) -> f64 {
        let mut left: f64 = 0.0;
        for (place, &(node, parent)) in self.nodes.iter().enumerate().rev() {
            match node {
                Node::Body(body, from) => {
                    let turn = Turn::by(bodies[body].placing.angle);
                    self.lies[place].turn = turn;
                    let Some((parent, from)) = parent.zip(from) else {
                        continue;
                    };
                    let joint = &joints[from];
                    let offsets = (self.lies[parent].offsets.0, turn.apply(joint.child_anchor));
                    let lie = Lie::of(joint, bodies, offsets);
                    self.lies[parent] = lie;
                    if joint.linear_compliance == 0.0 {
                        left = libm::fmaximum_num(left, length(lie.gap));
                    }
                    if joint.compliance == 0.0 {
                        left = libm::fmaximum_num(left, lie.past.abs());
                    }
                }
                Node::Joint(index) => {
                    let joint = &joints[index];
                    let turn = parent.map_or_else(
                        || Turn::by(bodies[joint.parent].placing.angle),
                        |parent| self.lies[parent].turn,
                    );
                    self.lies[place].offsets.0 = turn.apply(joint.parent_anchor);
                }
                Node::Pull(index) => {
                    let joint = &joints[index];
                    self.lies[place] = Lie::of(joint, bodies, offsets(joint, bodies));
                }
            }
        }
        left
    }

    /// Fills the system of the tree as its bodies were last read to lie.
    fn gather(&mut self, bodies: &[Body], joints: &[Joint]) {
        for (place, (&(node, parent), share)) in self.nodes.iter().zip(&mut self.shares).enumerate()
        {
            *share = Share {
                impulse: share.impulse,
                tension: share.tension,
                ..Share::default()
            };
            let joint = match node {
                Node::Body(body, _) => {
                    let body = &bodies[body];
                    share.diagonal = [
                        [body.mass, 0.0, 0.0],
                        [0.0, body.mass, 0.0],
                        [0.0, 0.0, body.inertia],
                    ];
                    if let Some(parent) = parent {
                        let (_, offset) = self.lies[parent].offsets;
                        share.coupling = transposed(&rows(offset, 1.0));
                    }
                    continue;
                }
                Node::Joint(index) | Node::Pull(index) => &joints[index],
            };
            let Lie {
                offsets: (parent_offset, child_offset),
                gap,
                past,
                ..
            } = self.lies[place];
            let pulled = matches!(node, Node::Pull(_));
            let spring = self.springs[place];
            let softness = if pulled && joint.linear_compliance == 0.0 {
                1.0 / self.mass
            } else {
                spring.softness[0]
            };
            share.diagonal[0][0] = -softness;
            share.diagonal[1][1] = -softness;
            share.value = [-gap.x - spring.gap.x, -gap.y - spring.gap.y, 0.0];
            if !pulled {
                share.diagonal[2][2] = -spring.softness[1];
                share.value[2] = -past - spring.past;
            }
            for (row, value) in share.value.iter_mut().enumerate() {
                *value += share.diagonal[row][row] * share.impulse[row];
            }
            if pulled {
                share.coupling = rows(child_offset, 1.0);
            } else if parent.is_some() {
                share.coupling = rows(parent_offset, -1.0);
            }
        }
        for (place, &(node, parent)) in self.nodes.iter().enumerate() {
            let Some(parent) = parent else {
                continue;
            };
            let (body, tension, outward) = match node {
                Node::Body(..) => (
                    place,
                    self.shares[parent].tension,
                    self.lies[parent].offsets.1,
                ),
                Node::Joint(_) => (
                    parent,
                    self.shares[place].tension,
                    scaled(self.lies[place].offsets.0, -1.0),
                ),
                Node::Pull(_) => (
                    parent,
                    self.shares[place].tension,
                    self.lies[place].offsets.1,
                ),
            };
            self.shares[body].stiffening += tension[0] * outward.x + tension[1] * outward.y;
        }
        for share in &mut self.shares {
            share.diagonal[2][2] += libm::fmaximum_num(share.stiffening, 0.0);
        }
    }

    /// Solves the system gathered, leaves first and back from the root, leaving the move of each
    /// body and the change of impulse of each joint as their values, none when it is singular.
    fn eliminate(&mut self) -> Option<()> {
        for (place, &(node, parent)) in self.nodes.iter().enumerate() {
            let Some(parent) = parent else {
                continue;
            };
            let (below, above) = self.shares.split_at_mut(parent);
            let (share, up) = (&mut below[place], &mut above[0]);
            match node {
                Node::Pull(_) => share.fold_into::<2>(up)?,
                Node::Body(..) | Node::Joint(_) => share.fold_into::<3>(up)?,
            }
        }
        for (place, &(_, parent)) in self.nodes.iter().enumerate().rev() {
            let share = &self.shares[place];
            self.shares[place].value = if let Some(parent) = parent {
                let (mut solution, up) = (share.alone, &self.shares[parent]);
                for (value, row) in solution.iter_mut().zip(&share.link) {
                    *value -= total::<3>(|column| row[column] * up.value[column]);
                }
                solution
            } else {
                let right = share.value.map(|value| [value]);
                solved::<1, 3>(share.diagonal, right)?.map(|[value]| value)
            };
        }
        Some(())
    }
}

/// Where `joint` sits from the centre of mass of its parent and of its child, as they lie now.
fn offsets(joint: &Joint, bodies: &[Body]) -> (Point, Point) {
    (
        turned(joint.parent_anchor, bodies[joint.parent].placing.angle),
        turned(joint.child_anchor, bodies[joint.child].placing.angle),
    )
}

/// Rows by which the gap and the turn of a joint change as one of its bodies moves and turns,
/// the joint sitting `offset` from that body's centre of mass, `sign` one for its child and minus
/// one for its parent.
fn rows(offset: Point, sign: f64) -> Block {
    [
        [sign, 0.0, -sign * offset.y],
        [0.0, sign, sign * offset.x],
        [0.0, 0.0, sign],
    ]
}

fn transposed(block: &Block) -> Block {
    let mut flipped = [[0.0; 3]; 3];
    for (row, values) in block.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            flipped[column][row] = *value;
        }
    }
    flipped
}

/// Solves the system whose lower Cholesky factor, row by row, is `factor` against `values` in
/// place.
fn substitute(factor: &[f64], values: &mut [f64]) {
    let count = values.len();
    for row in 0..count {
        let known: f64 = (0..row)
            .map(|column| factor[row * count + column] * values[column])
            .sum();
        values[row] = (values[row] - known) / factor[row * count + row];
    }
    for row in (0..count).rev() {
        let known: f64 = (row + 1..count)
            .map(|below| factor[below * count + row] * values[below])
            .sum();
        values[row] = (values[row] - known) / factor[row * count + row];
    }
}

/// Sum of the `COUNT` values of `term`, one or more.
#[inline]
fn total<const COUNT: usize>(term: impl Fn(usize) -> f64) -> f64 {
    let mut total = term(0);
    for index in 1..COUNT {
        total += term(index);
    }
    total
}

/// Solution of the first `COUNT` rows and columns of `matrix` against each column of `right`, zero
/// past them, none when the matrix is singular there.
fn solved<const SIDES: usize, const COUNT: usize>(
    mut matrix: Block,
    mut right: [[f64; SIDES]; 3],
) -> Option<[[f64; SIDES]; 3]> {
    for pivot in 0..COUNT {
        let row = (pivot..COUNT).max_by(|first, second| {
            matrix[*first][pivot]
                .abs()
                .total_cmp(&matrix[*second][pivot].abs())
        })?;
        if matrix[row][pivot].abs() <= 1e-300 {
            return None;
        }
        matrix.swap(pivot, row);
        right.swap(pivot, row);
        let (source, source_right) = (matrix[pivot], right[pivot]);
        for below in pivot + 1..COUNT {
            let factor = matrix[below][pivot] / source[pivot];
            for (target, value) in matrix[below][pivot..COUNT]
                .iter_mut()
                .zip(&source[pivot..COUNT])
            {
                *target -= factor * value;
            }
            for (target, value) in right[below].iter_mut().zip(&source_right) {
                *target -= factor * value;
            }
        }
    }
    let mut solution = [[0.0; SIDES]; 3];
    for row in (0..COUNT).rev() {
        for side in 0..SIDES {
            let mut known = 0.0;
            for column in row + 1..COUNT {
                known += matrix[row][column] * solution[column][side];
            }
            solution[row][side] = (right[row][side] - known) / matrix[row][row];
        }
    }
    solution
        .iter()
        .flatten()
        .all(|value| value.is_finite())
        .then_some(solution)
}

/// Lower Cholesky factor, row by row, of the symmetric positive definite `count` by `count`
/// matrix `matrix`.
fn cholesky(mut matrix: Vec<f64>, count: usize) -> Vec<f64> {
    for row in 0..count {
        for column in 0..=row {
            let known: f64 = (0..column)
                .map(|inner| matrix[row * count + inner] * matrix[column * count + inner])
                .sum();
            let value = matrix[row * count + column] - known;
            matrix[row * count + column] = if row == column {
                value.sqrt()
            } else {
                value / matrix[column * count + column]
            };
        }
        for column in row + 1..count {
            matrix[row * count + column] = 0.0;
        }
    }
    matrix
}

/// Whether the segment from `from` to `to` meets the segment from `start` to `end`.
fn crosses(from: Point, to: Point, start: Point, end: Point) -> bool {
    let side = |point: Point| cross(minus(end, start), minus(point, start));
    let across = |point: Point| cross(minus(to, from), minus(point, from));
    side(from) * side(to) <= 0.0 && across(start) * across(end) <= 0.0
}

/// Mean of `points`, the origin when there are none.
fn mean(points: &[Point]) -> Point {
    scaled(
        points
            .iter()
            .fold(Point::default(), |sum, point| plus(sum, *point)),
        1.0 / super::rig::real(points.len().max(1)),
    )
}

/// Unit outward normal of each side of convex `polygon`.
fn normals(polygon: &[Point]) -> impl Iterator<Item = Point> + '_ {
    let centre = mean(polygon);
    (0..polygon.len()).map(move |index| {
        let (start, end) = (polygon[index], polygon[(index + 1) % polygon.len()]);
        let along = minus(end, start);
        let mut normal = Point::new(along.y, -along.x);
        normal = scaled(normal, 1.0 / libm::fmaximum_num(length(normal), 1e-12));
        if dot(minus(start, centre), normal) < 0.0 {
            normal = scaled(normal, -1.0);
        }
        normal
    })
}

/// Greatest separation of `other` from a side of `polygon`, with that side, or the first past
/// `margin`. Any separation past it parts the two, so its size means nothing to a caller.
fn separation(polygon: &[Point], normals: &[Point], other: &[Point], margin: f64) -> (f64, usize) {
    let mut best = (f64::NEG_INFINITY, 0);
    for (side, (&corner, &normal)) in polygon.iter().zip(normals).enumerate() {
        let mut least = f64::INFINITY;
        for &point in other {
            let gap = dot(minus(point, corner), normal);
            if gap < least {
                least = gap;
                if least <= best.0 {
                    break;
                }
            }
        }
        if least > best.0 {
            best = (least, side);
            if least > margin {
                break;
            }
        }
    }
    best
}

/// Whether two convex polygons pass into each other deeper than `depth` across every side of
/// either.
fn overlapping(first: &[Point], second: &[Point], depth: f64) -> bool {
    first.len() >= 3
        && second.len() >= 3
        && separation(first, &normals(first).collect::<Vec<_>>(), second, 0.0).0 < -depth
        && separation(second, &normals(second).collect::<Vec<_>>(), first, 0.0).0 < -depth
}

/// Unit normal pushing `second` away from `first` and the pairs of points, one on `first` and one
/// on `second`, where they press together or lie within `margin`, when two convex polygons do.
fn manifold(
    first_hull: &PlacedHull,
    second_hull: &PlacedHull,
    margin: f64,
) -> Option<(Point, Vec<(Point, Point)>)> {
    let (first, second) = (
        first_hull.corners.as_slice(),
        second_hull.corners.as_slice(),
    );
    if first.len() < 3 || second.len() < 3 {
        return None;
    }
    let (first_normals, second_normals) = (&first_hull.normals, &second_hull.normals);
    let (first_gap, first_side) = separation(first, first_normals, second, margin);
    if first_gap > margin {
        return None;
    }
    let (second_gap, second_side) = separation(second, second_normals, first, margin);
    if second_gap > margin {
        return None;
    }
    let (reference, reference_normals, side, incident, incident_normals, flipped) =
        if second_gap > first_gap + 1e-9 {
            (
                second,
                second_normals,
                second_side,
                first,
                first_normals,
                true,
            )
        } else {
            (
                first,
                first_normals,
                first_side,
                second,
                second_normals,
                false,
            )
        };
    let normal = reference_normals[side];
    let incident_side = (0..incident.len())
        .min_by(|&one, &other| {
            dot(incident_normals[one], normal).total_cmp(&dot(incident_normals[other], normal))
        })
        .unwrap_or(0);
    let mut points = vec![
        incident[incident_side],
        incident[(incident_side + 1) % incident.len()],
    ];
    let (start, end) = (reference[side], reference[(side + 1) % reference.len()]);
    let along = minus(end, start);
    let span = length(along);
    if span <= 1e-12 {
        return None;
    }
    let tangent = scaled(along, 1.0 / span);
    for (origin, sign) in [(start, 1.0), (end, -1.0)] {
        let inside = |point: Point| sign * dot(minus(point, origin), tangent);
        let (one, other) = (points[0], points[1]);
        let (one_inside, other_inside) = (inside(one), inside(other));
        if one_inside < 0.0 && other_inside < 0.0 {
            return None;
        }
        if one_inside < 0.0 || other_inside < 0.0 {
            let cut = plus(
                one,
                scaled(minus(other, one), one_inside / (one_inside - other_inside)),
            );
            if one_inside < 0.0 {
                points[0] = cut;
            } else {
                points[1] = cut;
            }
        }
    }
    let touching: Vec<(Point, Point)> = points
        .into_iter()
        .filter_map(|point| {
            let gap = dot(minus(point, start), normal);
            (gap < margin).then(|| {
                let on_reference = minus(point, scaled(normal, gap));
                if flipped {
                    (point, on_reference)
                } else {
                    (on_reference, point)
                }
            })
        })
        .collect();
    if touching.is_empty() {
        return None;
    }
    Some((
        if flipped {
            scaled(normal, -1.0)
        } else {
            normal
        },
        touching,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mechanics::rig::inside;

    /// Finds contact points using normals from the supplied polygons.
    fn manifold(first: &[Point], second: &[Point]) -> Option<(Point, Vec<(Point, Point)>)> {
        let placed = |corners: &[Point]| PlacedHull {
            corners: corners.to_vec(),
            normals: normals(corners).collect(),
            bounds: Bounds::around(corners),
        };
        super::manifold(&placed(first), &placed(second), 0.0)
    }

    /// Regular polygon of `count` corners `radius` from `centre`, turned by `angle`.
    fn regular(centre: Point, radius: f64, count: u32, angle: f64) -> Vec<Point> {
        (0..count)
            .map(|corner| {
                let turn = angle + 2.0 * PI * f64::from(corner) / f64::from(count);
                plus(centre, turned(Point::new(radius, 0.0), turn))
            })
            .collect()
    }

    /// Polygons that lie apart from, touch, overlap, hold and lie inside one another.
    fn scattered() -> Vec<Vec<Point>> {
        let mut polygons = vec![
            square(Point::default(), 1.0),
            square(Point::new(2.0, 0.0), 1.0),
            square(Point::new(2.0, 2.0), 1.0),
            square(Point::new(2.0_f64.next_up(), -2.0), 1.0),
            square(Point::new(0.5, 0.5), 6.0),
        ];
        for index in 0..24 {
            let place = f64::from(index);
            polygons.push(regular(
                Point::new(5.0 * libm::sin(place * 1.7), 5.0 * libm::cos(place * 2.3)),
                0.4 + 0.1 * f64::from(index % 9),
                3 + index % 5,
                place * 0.7,
            ));
        }
        polygons
    }

    #[test]
    fn a_separation_is_the_greatest_over_all_sides_or_positive_once_one_parts_the_two() {
        let (mut parted, mut pressed) = (0, 0);
        for polygon in scattered() {
            let sides: Vec<Point> = normals(&polygon).collect();
            for other in scattered() {
                let gaps: Vec<f64> = (0..polygon.len())
                    .map(|side| {
                        other
                            .iter()
                            .map(|point| dot(minus(*point, polygon[side]), sides[side]))
                            .fold(f64::INFINITY, libm::fminimum_num)
                    })
                    .collect();
                let greatest = gaps
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, libm::fmaximum_num);
                let (gap, side) = separation(&polygon, &sides, &other, 0.0);
                if greatest > 0.0 {
                    parted += 1;
                    assert!(gap > 0.0, "{gap} for {greatest}");
                } else {
                    pressed += 1;
                    assert_eq!(
                        Some((gap, side)),
                        gaps.iter()
                            .position(|gap| *gap >= greatest)
                            .map(|side| (greatest, side))
                    );
                }
            }
        }
        assert!(parted > 100 && pressed > 100, "{parted} {pressed}");
    }

    #[test]
    fn contacts_are_those_of_every_pair_of_hulls_in_order() {
        let polygons = scattered();
        let mut world = World::default();
        for (index, hulls) in polygons.chunks(5).enumerate() {
            let mut body = resting(Point::default(), false, hulls.to_vec());
            body.group = index;
            world.bodies.push(body);
        }
        let mut candidates = Vec::new();
        world.contact_candidates(0.0, &mut candidates);
        world.candidates = candidates;
        let mut expected = Vec::new();
        for &(first, second) in &world.candidates {
            for hull in &world.bodies[first].hulls {
                for other in &world.bodies[second].hulls {
                    let placed = |corners: &[Point]| PlacedHull {
                        corners: corners.to_vec(),
                        normals: normals(corners).collect(),
                        bounds: Bounds::around(corners),
                    };
                    let Some((normal, points)) =
                        super::manifold(&placed(hull), &placed(other), CLOSING)
                    else {
                        continue;
                    };
                    let start = expected.len();
                    expected.extend(points.into_iter().map(|(on_first, on_second)| {
                        Contact::new(
                            &world.bodies,
                            (first, on_first),
                            (second, on_second),
                            normal,
                        )
                    }));
                    expected[start].paired = expected.len() == start + 2;
                }
            }
        }
        assert!(expected.len() > 50, "{}", expected.len());
        assert_eq!(
            format!("{:?}", world.contacts(0.0)),
            format!("{expected:?}")
        );
    }

    #[test]
    fn swept_candidates_keep_body_order_and_the_exact_distance_boundary() {
        let mut world = World::default();
        for index in 0..32 {
            let position = Point::new(f64::from(31 - index) * 2.0, 0.0);
            let mut body = resting(
                position,
                index % 7 == 0,
                vec![square(Point::default(), 1.0)],
            );
            body.group = world.bodies.len();
            body.velocity = Point::new(f64::from(index % 5), 0.0);
            if index % 11 == 0 {
                body.retire();
            }
            world.bodies.push(body);
        }
        world.excluded.insert((2, 3));
        let reach = world.bodies[1].reach + world.bodies[2].reach + MARGIN;
        for distance in [reach.next_down(), reach, reach.next_up()] {
            world.bodies[1].placing.position = Point::default();
            world.bodies[2].placing.position = Point::new(distance, 0.0);
            for duration in [0.0, World::FRAME] {
                let expected: Vec<_> = (0..world.bodies.len())
                    .flat_map(|first| {
                        (first + 1..world.bodies.len()).map(move |second| (first, second))
                    })
                    .filter(|&(first, second)| {
                        let (one, other) = (&world.bodies[first], &world.bodies[second]);
                        let reach = one.reach
                            + other.reach
                            + MARGIN
                            + duration * (length(one.velocity) + length(other.velocity));
                        world.may_touch(first, second)
                            && !world.excluded.contains(&(first, second))
                            && length(minus(one.placing.position, other.placing.position)) <= reach
                    })
                    .collect();
                let mut actual = Vec::new();
                world.contact_candidates(duration, &mut actual);
                assert_eq!(actual, expected);
            }
        }
    }

    fn square(centre: Point, half: f64) -> Vec<Point> {
        vec![
            Point::new(centre.x - half, centre.y - half),
            Point::new(centre.x + half, centre.y - half),
            Point::new(centre.x + half, centre.y + half),
            Point::new(centre.x - half, centre.y + half),
        ]
    }

    /// `polygon` with its corners in the opposite turning order.
    fn reversed(mut polygon: Vec<Point>) -> Vec<Point> {
        polygon.reverse();
        polygon
    }

    /// A body of unit mass and inertia resting at `position`, followed exactly there when `keyed`.
    fn resting(position: Point, keyed: bool, hulls: Vec<Vec<Point>>) -> Body {
        let placing = Placing {
            position,
            angle: 0.0,
        };
        let mut body = Body::new(1.0, 1.0, position, placing, hulls);
        body.keyed = keyed.then(|| vec![placing].into());
        body
    }

    #[test]
    fn two_contacts_at_one_point_stop_a_body_as_one_does() {
        let mut falling = resting(Point::default(), false, Vec::new());
        falling.velocity = Point::new(0.0, -3.0);
        let bodies = [resting(Point::default(), true, Vec::new()), falling];
        let contact = Contact {
            first: 0,
            second: 1,
            normal: Point::new(0.0, 1.0),
            on_first: Point::default(),
            on_second: Point::default(),
            arms: (Point::default(), Point::default()),
            approach: 0.0,
            pressed: false,
            paired: true,
            push: 0.0,
            grip: 0.0,
        };
        let still = |_: &Contact, _: f64| (0.0, 0.0);
        let one = pressed_apart(&[contact], &bodies, still);
        assert_eq!(one, [3.0, 0.0]);
        assert_eq!(pressed_apart(&[contact; 2], &bodies, still), one);
    }

    /// An inside of a bottle open along its top from (4, 0) to (6, 0), a neck widening into a body.
    fn bottle() -> Vec<Point> {
        [
            (4.0, 0.0),
            (6.0, 0.0),
            (6.0, 3.0),
            (9.0, 3.0),
            (9.0, 9.0),
            (1.0, 9.0),
            (1.0, 3.0),
            (4.0, 3.0),
        ]
        .map(|(x, y)| Point::new(x, y))
        .to_vec()
    }

    #[test]
    fn retiring_a_body_lets_go_only_the_joints_it_takes_part_in() {
        let mut world = World::default();
        for index in 0..4 {
            let position = Point::new(10.0 * f64::from(index), 0.0);
            world
                .bodies
                .push(resting(position, false, vec![square(position, 1.0)]));
        }
        for (parent, child) in [(0, 1), (2, 3)] {
            world.joints.push(Joint {
                offset: Point::new(10.0, 0.0),
                ..Joint::pin(parent, child, Point::default(), Point::default())
            });
        }
        world.retire(1);
        assert!(world.bodies[1].retired);
        assert!(!world.joints[0].active);
        assert!(world.joints[1].active);
    }

    #[test]
    fn a_tree_whose_system_is_singular_leaves_its_bodies_where_they_lie() {
        let mut world = World::default();
        let (anchor, hung) = (Point::new(0.0, 0.0), Point::new(12.0, 0.0));
        world
            .bodies
            .push(resting(anchor, true, vec![square(anchor, 1.0)]));
        world.bodies.push(Body::new(
            0.0,
            0.0,
            hung,
            Placing {
                position: hung,
                angle: 0.0,
            },
            vec![square(hung, 1.0)],
        ));
        world.joints.push(Joint {
            offset: Point::new(10.0, 0.0),
            ..Joint::pin(0, 1, Point::default(), Point::default())
        });
        let mut trees = world.trees();
        trees[0].solve(&mut world.bodies, &world.joints, 1e-3);
        assert_eq!(world.bodies[1].placing.position, hung);
        assert_eq!(world.bodies[1].placing.angle, 0.0);
    }

    #[test]
    fn the_sides_of_an_inside_face_inwards_whichever_way_its_corners_turn_and_bend() {
        for corners in [bottle(), reversed(bottle())] {
            for (start, end, normal) in inward_sides(&corners) {
                let middle = scaled(plus(start, end), 0.5);
                assert!((length(normal) - 1.0).abs() < 1e-9, "{normal:?}");
                assert!(
                    inside([corners.as_slice()], plus(middle, scaled(normal, 0.01)))
                        && !inside([corners.as_slice()], plus(middle, scaled(normal, -0.01))),
                    "{normal:?} at {middle:?}"
                );
            }
        }
    }

    #[test]
    fn squares_press_apart_the_same_whichever_way_their_corners_turn() {
        let (normal, points) = manifold(
            &reversed(square(Point::new(0.0, 0.0), 1.0)),
            &reversed(square(Point::new(0.0, 1.5), 1.0)),
        )
        .expect("The squares overlap.");
        assert!((normal.y - 1.0).abs() < 1e-9, "{normal:?}");
        assert_eq!(points.len(), 2);
        assert!(pass(normal, &points, 0.5));
    }

    #[test]
    fn a_square_pressing_past_the_end_of_a_side_touches_only_along_the_overlap() {
        let (normal, points) = manifold(
            &square(Point::new(0.0, 0.0), 1.0),
            &square(Point::new(1.0, 1.5), 1.0),
        )
        .expect("The squares overlap.");
        assert!((normal.y - 1.0).abs() < 1e-9, "{normal:?}");
        let mut across: Vec<f64> = points.iter().map(|(_, on_second)| on_second.x).collect();
        across.sort_by(f64::total_cmp);
        assert_eq!(across, [0.0, 1.0]);
        assert!(pass(normal, &points, 0.5));
    }

    #[test]
    fn squares_meeting_along_a_side_do_not_press() {
        assert!(
            manifold(
                &square(Point::new(0.0, 0.0), 1.0),
                &square(Point::new(0.0, 2.0), 1.0)
            )
            .is_none()
        );
    }

    #[test]
    fn bodies_drawn_touching_stay_in_contact_when_one_is_released_or_broken_off() {
        for (gap, excluded) in [(1e-14, false), (-1e-14, false), (-0.5, true)] {
            for among in [false, true] {
                let mut world = World::default();
                let mut released = resting(
                    Point::default(),
                    false,
                    vec![square(Point::new(0.0, 2.0 + gap), 1.0)],
                );
                released.group = 1;
                world.bodies.extend([
                    resting(Point::default(), false, vec![square(Point::default(), 1.0)]),
                    released,
                ]);
                if among {
                    world.exclude_among(&[0, 1]);
                } else {
                    world.exclude_overlapping(&[1]);
                }
                assert_eq!(world.excluded.contains(&(0, 1)), excluded, "{gap} {among}");
            }
        }
    }

    #[test]
    fn a_segment_presses_on_nothing() {
        let segment = [Point::new(-2.0, 0.0), Point::new(2.0, 0.0)];
        let square = square(Point::new(0.0, 0.0), 1.0);
        assert!(manifold(&segment, &square).is_none());
        assert!(manifold(&square, &segment).is_none());
    }

    #[test]
    fn a_side_too_short_to_give_a_unit_normal_never_presses() {
        let notched = vec![
            Point::new(-1.0, -1.0),
            Point::new(1.0, -1.0),
            Point::new(1.0, 1.0),
            Point::new(1.0 - 1e-13, 1.0),
            Point::new(-1.0, 1.0),
        ];
        assert!(manifold(&notched, &square(Point::new(0.0, 1.5), 1.0)).is_none());
    }

    #[test]
    fn a_body_pushed_past_a_corner_of_its_container_is_pressed_back_towards_that_corner() {
        let mut world = World::default();
        world
            .bodies
            .push(resting(Point::new(0.0, 0.0), true, Vec::new()));
        let mut inside = resting(
            Point::new(9.0, 9.0),
            false,
            vec![vec![
                Point::new(1.5, 1.3),
                Point::new(0.0, -1.0),
                Point::new(-1.0, 0.0),
            ]],
        );
        inside.contained = Some(0);
        world.bodies.push(inside);
        world.containers.push(Container {
            body: 0,
            corners: square(Point::default(), 10.0),
            opening: 0,
        });
        let contacts = world.contacts(0.0);
        assert_eq!(contacts.len(), 1, "{contacts:?}");
        let contact = contacts[0];
        let depth = libm::hypot(0.5_f64, 0.3);
        let gap = contact.gap(&world.bodies);
        assert!((gap + depth).abs() < 1e-9, "{contact:?}");
        assert!(
            (contact.normal.x + 0.5 / depth).abs() < 1e-9
                && (contact.normal.y + 0.3 / depth).abs() < 1e-9,
            "{contact:?}"
        );
    }

    #[test]
    fn a_contact_between_two_keyed_bodies_moves_neither() {
        let mut world = World::default();
        world
            .bodies
            .push(resting(Point::new(0.0, 0.0), true, Vec::new()));
        world
            .bodies
            .push(resting(Point::new(0.0, 1.0), true, Vec::new()));
        world.bodies[1].velocity = Point::new(0.0, 3.0);
        let contact = Contact::new(
            &world.bodies,
            (0, Point::new(0.0, 0.5)),
            (1, Point::new(0.0, 0.0)),
            Point::new(0.0, 1.0),
        );
        world.contacts = vec![contact];
        world.meet_contacts();
        world.solve_contacts(0.01, Some(Softness::new(0.01)));
        world.solve_contacts(0.01, None);
        world.rebound(0.01);
        let placed: Vec<(Placing, Point)> = world
            .bodies
            .iter()
            .map(|body| (body.placing, body.velocity))
            .collect();
        assert_eq!(
            placed,
            [
                (
                    Placing {
                        position: Point::new(0.0, 0.0),
                        angle: 0.0
                    },
                    Point::new(0.0, 0.0)
                ),
                (
                    Placing {
                        position: Point::new(0.0, 1.0),
                        angle: 0.0
                    },
                    Point::new(0.0, 3.0)
                ),
            ]
        );
    }

    #[test]
    fn a_body_found_overlapping_the_wall_of_its_container_is_pushed_out_without_gaining_speed() {
        let mut world = World::default();
        world
            .bodies
            .push(resting(Point::new(0.0, 0.0), true, Vec::new()));
        let round: Vec<Point> = (0..16)
            .map(|corner| {
                let angle = PI / 8.0 * f64::from(corner);
                Point::new(2.0 * libm::sin(angle), 2.0 * libm::cos(angle))
            })
            .collect();
        let mut overlapping = resting(Point::new(9.0, 0.0), false, vec![round]);
        overlapping.contained = Some(0);
        world.bodies.push(overlapping);
        world.containers.push(Container {
            body: 0,
            corners: square(Point::default(), 10.0),
            opening: 0,
        });
        for _ in 0..100 {
            world.contacts = world.contacts(1e-3);
            world.substep(0.0, 1e-3, 0, 1.0, &mut []);
            let body = &world.bodies[1];
            assert!(
                length(body.velocity) < 1e-6 && body.spin.abs() < 1e-6,
                "the body moves at {:?} turning at {}",
                body.velocity,
                body.spin
            );
        }
        let right = world.bodies[1]
            .placed_hulls()
            .into_iter()
            .flatten()
            .map(|point| point.x)
            .fold(f64::NEG_INFINITY, libm::fmaximum_num);
        assert!(
            (9.0..=10.0 + 1e-9).contains(&right),
            "the body reaches {right}"
        );
    }

    #[test]
    fn overlapping_squares_press_apart_along_the_shallowest_side() {
        let (normal, points) = manifold(
            &square(Point::new(0.0, 0.0), 1.0),
            &square(Point::new(0.0, 1.5), 1.0),
        )
        .expect("The squares overlap.");
        assert!((normal.y - 1.0).abs() < 1e-9, "{normal:?}");
        assert_eq!(points.len(), 2);
        assert!(pass(normal, &points, 0.5));
    }

    #[test]
    fn a_square_cut_along_its_diagonal_keeps_each_corner_once() {
        let normal = scaled(Point::new(1.0, -1.0), 1.0 / 2.0_f64.sqrt());
        let origin = minus(Point::new(-1.0, -1.0), scaled(normal, 1e-12));
        let kept = clipped(&square(Point::default(), 1.0), origin, normal);
        assert_eq!(kept.len(), 3, "{kept:?}");
        for (index, corner) in kept.iter().enumerate() {
            let next = kept[(index + 1) % kept.len()];
            assert!(length(minus(next, *corner)) > 1.0, "{kept:?}");
        }
    }

    #[test]
    fn apart_squares_do_not_touch() {
        assert!(
            manifold(
                &square(Point::new(0.0, 0.0), 1.0),
                &square(Point::new(0.0, 2.5), 1.0)
            )
            .is_none()
        );
    }

    #[test]
    fn the_walls_of_a_hull_around_a_bending_inside_tile_it_apart_from_the_inside_and_the_mouth() {
        let hull =
            [(0.0, -1.0), (10.0, -1.0), (10.0, 10.0), (0.0, 10.0)].map(|(x, y)| Point::new(x, y));
        for (corners, opening) in [(bottle(), 0), (reversed(bottle()), 6)] {
            let pieces = walls(&hull, &corners, opening);
            let holding = |point: Point| {
                pieces
                    .iter()
                    .filter(|piece| inside([piece.as_slice()], point))
                    .count()
            };
            let total: f64 = pieces.iter().map(|piece| area(piece)).sum();
            assert!((total - 54.0).abs() < 1e-9, "the walls cover {total}");
            for wall in [
                Point::new(2.0, 1.0),
                Point::new(8.0, 1.0),
                Point::new(0.5, 6.0),
                Point::new(5.0, 9.5),
            ] {
                assert_eq!(holding(wall), 1, "{wall:?} lies in one wall");
            }
            for open in [
                Point::new(5.0, -0.5),
                Point::new(5.0, 1.5),
                Point::new(2.0, 4.0),
                Point::new(5.0, 6.0),
            ] {
                assert_eq!(holding(open), 0, "{open:?} lies in a wall");
            }
        }
    }

    /// Whether each pair of touching points has passed each other along `normal` by `depth`.
    fn pass(normal: Point, points: &[(Point, Point)], depth: f64) -> bool {
        points.iter().all(|&(on_first, on_second)| {
            (dot(minus(on_first, on_second), normal) - depth).abs() < 1e-9
        })
    }
}
