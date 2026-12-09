//! A liquid held in a container of the world, which lifts and holds back the bodies lying in it,
//! rises by what of them lies under its surface, and swings as they push through it.

use crate::geom::{Affine, Point, clip_convex};
use crate::liquid::{Liquid, Motion, Pull, Push, Shape, Surface, Swing, Vessel};
use crate::mechanics::rig::carried;

use super::{Body, World, length, scaled, sub, turned};

/// Where a liquid sits in the world.
#[derive(Debug, Clone)]
pub(crate) struct Holder {
    /// Container whose inside holds the bodies lying in the liquid, among the world's.
    pub(crate) container: usize,
    /// Body the vessel is drawn on.
    pub(crate) body: usize,
    /// Map from the vessel's units to the scene as the drawing is placed, before any motion.
    pub(crate) drawing: Affine,
    /// Point of the vessel, in its units, whose speeding up pulls on the liquid.
    pub(crate) pivot: Point,
}

/// What a liquid is at the frame boundary last readied.
#[derive(Debug, Clone)]
struct Readied {
    pull: Pull,
    /// Absent while the frame of the vessel flattens the plane.
    shape: Option<Shape>,
    surface: Option<Surface>,
    /// Corners of a polygon whose overlap with the vessel is the liquid, as offsets from the
    /// centre of mass of the body carrying it turned back by that body's turn.
    region: Vec<Point>,
    /// Push per square scene unit lying under the surface, turned back likewise.
    lift: Point,
}

/// A liquid in a container of the world.
#[derive(Debug, Clone)]
pub(crate) struct Pool {
    liquid: Liquid,
    vessel: Vessel,
    holder: Holder,
    /// Area the liquid takes in the vessel's units at each frame boundary.
    amounts: Vec<f64>,
    motion: Motion,
    readied: Option<Readied>,
    /// Where the pivot lay at the two frame boundaries before the one last readied, the older
    /// first, while the carrying body moves free of keys.
    trail: Option<[Point; 2]>,
    /// Impulses the bodies put on the liquid over this frame, each with the point it acts at.
    impulses: Vec<(Point, Point)>,
}

/// Area, centroid, and second moment about the centroid of the polygon `polygon`.
fn moments(polygon: &[Point]) -> (f64, Point, f64) {
    let origin = polygon[0];
    let (mut twice, mut x, mut y, mut spread) = (0.0, 0.0, 0.0, 0.0);
    for (&corner, &next) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        let (start, end) = (sub(corner, origin), sub(next, origin));
        let cross = start.x * end.y - end.x * start.y;
        twice += cross;
        x += (start.x + end.x) * cross;
        y += (start.y + end.y) * cross;
        spread += (start.x * start.x
            + start.x * end.x
            + end.x * end.x
            + start.y * start.y
            + start.y * end.y
            + end.y * end.y)
            * cross;
    }
    let area = twice / 2.0;
    if area.abs() <= 1e-12 {
        return (0.0, origin, 0.0);
    }
    let centre = Point::new(x / (6.0 * area), y / (6.0 * area));
    let about = spread / 12.0 - area * (centre.x * centre.x + centre.y * centre.y);
    (
        area.abs(),
        Point::new(origin.x + centre.x, origin.y + centre.y),
        about.abs(),
    )
}

impl Pool {
    /// `liquid` taking `amounts` of `vessel` at each frame boundary where `holder` says, moving
    /// as `start` says at the first, else at rest.
    pub(crate) fn new(
        liquid: Liquid,
        vessel: Vessel,
        holder: Holder,
        amounts: Vec<f64>,
        start: Option<&Swing>,
    ) -> Self {
        Self {
            motion: Motion::new(&liquid, start),
            liquid,
            vessel,
            holder,
            amounts,
            readied: None,
            trail: None,
            impulses: Vec::new(),
        }
    }

    /// Works out the liquid at boundary `frame` from where `bodies` lie.
    pub(crate) fn ready(&mut self, bodies: &[Body], frame: usize) {
        let carrier = &bodies[self.holder.body];
        let map = |placing| carried(carrier.drawn, placing, self.holder.drawing);
        let at = |placing| map(placing).apply(self.holder.pivot);
        let squared = World::FRAME * World::FRAME;
        let bent = |before: Point, now: Point, after: Point| {
            Point::new(
                (after.x - 2.0 * now.x + before.x) / squared,
                (after.y - 2.0 * now.y + before.y) / squared,
            )
        };
        let (acceleration, turn) = match carrier.keyed.as_deref() {
            Some(keyed) if !keyed.is_empty() => {
                let keyed_at = |index: usize| keyed[index.min(keyed.len() - 1)];
                let (before, now, after) = (
                    keyed_at(frame.saturating_sub(1)),
                    keyed_at(frame),
                    keyed_at(frame + 1),
                );
                let span = World::FRAME * {
                    let steps = (frame + 1).min(keyed.len() - 1) - frame.saturating_sub(1);
                    f64::from(u32::try_from(steps).unwrap_or(u32::MAX))
                };
                (
                    bent(at(before), at(now), at(after)),
                    if span > 0.0 {
                        (after.angle - before.angle) / span
                    } else {
                        0.0
                    },
                )
            }
            _ => {
                let now = at(carrier.placing);
                let [older, old] = self.trail.unwrap_or_else(|| {
                    let speed = carrier.velocity_at(sub(now, carrier.placing.position));
                    [
                        sub(now, scaled(speed, 2.0 * World::FRAME)),
                        sub(now, scaled(speed, World::FRAME)),
                    ]
                });
                self.trail = Some([old, now]);
                (bent(older, old, now), carrier.spin)
            }
        };
        let pull = Pull::new(self.liquid.gravity, acceleration, turn);
        let frame_map = map(carrier.placing);
        let amount = self.amounts[frame.min(self.amounts.len() - 1)];
        let displaced: Vec<Vec<Point>> = frame_map.inverse().map_or_else(Vec::new, |inverse| {
            bodies
                .iter()
                .filter(|body| body.contained == Some(self.holder.container))
                .flat_map(Body::placed_hulls)
                .map(|hull| {
                    let local: Vec<Point> =
                        hull.into_iter().map(|point| inverse.apply(point)).collect();
                    self.vessel.within(&local)
                })
                .filter(|piece| piece.len() >= 3)
                .collect()
        });
        let shape = Shape::new(
            &self.vessel,
            &frame_map,
            self.motion.angle(),
            amount,
            &displaced,
        );
        let surface = shape.as_ref().map(|shape| self.motion.surface(shape));
        let placing = carrier.placing;
        let local = |point: Point| turned(sub(point, placing.position), -placing.angle);
        let region = surface
            .as_ref()
            .map(|surface| {
                surface
                    .outline(&self.vessel)
                    .into_iter()
                    .map(|corner| local(frame_map.apply(corner)))
                    .collect()
            })
            .unwrap_or_default();
        let (sin, cos) = self.motion.angle().sin_cos();
        let lift = turned(
            scaled(Point::new(cos, sin), -self.liquid.density * pull.strength()),
            -placing.angle,
        );
        self.readied = Some(Readied {
            pull,
            shape,
            surface,
            region,
            lift,
        });
    }

    /// The surface at the frame boundary last readied, in the vessel's units.
    pub(crate) fn surface(&self) -> Option<Surface> {
        self.readied
            .as_ref()
            .and_then(|readied| readied.surface.clone())
    }

    /// Lifts and holds back each body lying in the liquid over a substep of `step` seconds, by
    /// what of it lies under the surface, and pushes the body carrying the liquid back.
    pub(crate) fn press(&mut self, bodies: &mut [Body], step: f64) {
        let Some(readied) = self
            .readied
            .as_ref()
            .filter(|readied| !readied.region.is_empty())
        else {
            return;
        };
        let carrier = self.holder.body;
        let placing = bodies[carrier].placing;
        let region: Vec<Point> = readied
            .region
            .iter()
            .map(|corner| placing.apply(*corner))
            .collect();
        let lift = turned(readied.lift, placing.angle);
        let drag = self.liquid.drag;
        for index in 0..bodies.len() {
            if index == carrier
                || bodies[index].keyed.is_some()
                || bodies[index].contained != Some(self.holder.container)
            {
                continue;
            }
            for hull in bodies[index].placed_hulls() {
                let piece = clip_convex(&region, &hull);
                if piece.len() < 3 {
                    continue;
                }
                let (area, centre, spread) = moments(&piece);
                if area <= 1e-9 {
                    continue;
                }
                let offset = sub(centre, bodies[index].placing.position);
                let held = sub(centre, bodies[carrier].placing.position);
                let lifted = scaled(lift, area * step);
                bodies[index].kick(offset, lifted);
                bodies[carrier].kick(held, scaled(lifted, -1.0));
                let relative = sub(
                    bodies[index].velocity_at(offset),
                    bodies[carrier].velocity_at(held),
                );
                let speed = length(relative);
                if speed > 1e-12 {
                    let direction = scaled(relative, 1.0 / speed);
                    let weight = bodies[index].weight(offset, direction)
                        + bodies[carrier].weight(held, direction);
                    let rate = drag * area;
                    let impulse = if weight > 1e-12 {
                        speed * -(-rate * weight * step).exp_m1() / weight
                    } else {
                        rate * speed * step
                    };
                    let slowed = scaled(direction, impulse);
                    bodies[index].kick(offset, scaled(slowed, -1.0));
                    bodies[carrier].kick(held, slowed);
                    self.impulses.push((centre, slowed));
                }
                let turning = bodies[index].spin - bodies[carrier].spin;
                let inverse = bodies[index].inverse_inertia() + bodies[carrier].inverse_inertia();
                if inverse > 0.0 {
                    let held_back = turning * -(-drag * spread * inverse * step).exp_m1() / inverse;
                    bodies[index].spin -= held_back * bodies[index].inverse_inertia();
                    bodies[carrier].spin += held_back * bodies[carrier].inverse_inertia();
                }
            }
        }
    }

    /// Moves the swing on over a frame of `length` seconds under the pushes of the bodies.
    pub(crate) fn advance(&mut self, length: f64) {
        let Some(readied) = &self.readied else {
            return;
        };
        let pushes: Vec<Push> = self
            .impulses
            .drain(..)
            .map(|(at, impulse)| Push {
                at,
                force: scaled(impulse, 1.0 / length),
            })
            .collect();
        self.motion.advance(
            &self.liquid,
            &readied.pull,
            readied.shape.as_ref(),
            &pushes,
            length,
        );
    }

    /// How the liquid moves at the frame boundary last readied, absent when it lies still.
    pub(crate) fn swing(&self) -> Option<Swing> {
        self.readied
            .as_ref()
            .and_then(|readied| self.motion.swing(&readied.pull, readied.shape.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_has_its_area_middle_and_spread_whichever_way_it_winds() {
        let square = [
            Point::new(2.0, 2.0),
            Point::new(6.0, 2.0),
            Point::new(6.0, 6.0),
            Point::new(2.0, 6.0),
        ];
        let mut reversed = square;
        reversed.reverse();
        for polygon in [square, reversed] {
            let (area, centre, spread) = moments(&polygon);
            assert!((area - 16.0).abs() < 1e-9, "{area}");
            assert!(centre.distance(Point::new(4.0, 4.0)) < 1e-9, "{centre:?}");
            assert!((spread - 16.0 * 32.0 / 12.0).abs() < 1e-9, "{spread}");
        }
    }
}
