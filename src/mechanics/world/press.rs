//! What a liquid held in a container of the world does to the bodies lying in it over a frame: it
//! lifts and holds them back by what of them lies under its surface, and takes the impulses they
//! put on it.

use crate::geom::{Point, Rect, clip_convex_into, moments};

use super::{Body, length, minus, scaled, turned};

/// Gap in scene units between the boxes of two polygons whose clip encloses no area even as it
/// is rounded.
const APART: f64 = 1e-6;

/// A liquid in a container of the world as it lies over one frame.
#[derive(Debug, Clone)]
pub(crate) struct Press {
    /// Container whose inside holds the bodies lying in the liquid, among the world's.
    pub(crate) container: usize,
    /// Body the liquid's vessel is drawn on.
    pub(crate) carrier: usize,
    /// Corners of a polygon whose overlap with the inside is the liquid, as offsets from the
    /// centre of mass of the carrier turned back by its turn.
    pub(crate) region: Vec<Point>,
    /// Push per square scene unit lying under the surface, turned back likewise.
    pub(crate) lift: Point,
    pub(crate) drag: f64,
    /// Unit vector in the scene along the surface.
    pub(crate) along: Point,
    /// Impulses the bodies put on the liquid over the frame, each with the point it acts at and
    /// the width across the surface of what it acts on.
    pub(crate) impulses: Vec<(Point, Point, f64)>,
}

impl Press {
    /// Lifts and holds back each body lying in the liquid over a substep of `step` seconds, by
    /// what of it lies under the surface, and pushes the carrier back.
    pub(crate) fn press(&mut self, bodies: &mut [Body], step: f64) {
        let carrier = self.carrier;
        let placing = bodies[carrier].placing;
        let region: Vec<Point> = self
            .region
            .iter()
            .map(|corner| placing.apply(*corner))
            .collect();
        let bounds = Rect::from_points(region.iter().copied()).map(|bounds| {
            Rect::new(
                bounds.x - APART,
                bounds.y - APART,
                bounds.width + 2.0 * APART,
                bounds.height + 2.0 * APART,
            )
        });
        let reaches = |other: &Rect| bounds.is_some_and(|bounds| bounds.intersects(other));
        let (mut hull, mut under, mut spare) = (Vec::new(), Vec::new(), Vec::new());
        let lift = turned(self.lift, placing.angle);
        let drag = self.drag;
        for index in 0..bodies.len() {
            if index == carrier
                || bodies[index].keyed.is_some()
                || bodies[index].contained != Some(self.container)
            {
                continue;
            }
            let (position, reach) = (bodies[index].placing.position, bodies[index].reach);
            if !reaches(&Rect::new(
                position.x - reach,
                position.y - reach,
                2.0 * reach,
                2.0 * reach,
            )) {
                continue;
            }
            let placed = bodies[index].placing.mapping();
            for which in 0..bodies[index].hulls.len() {
                hull.clear();
                hull.extend(bodies[index].hulls[which].iter().copied().map(&placed));
                if !Rect::from_points(hull.iter().copied()).is_some_and(|hull| reaches(&hull)) {
                    continue;
                }
                clip_convex_into(&region, &hull, &mut under, &mut spare);
                let Some((area, centre, spread)) = moments(&under) else {
                    continue;
                };
                let offset = minus(centre, bodies[index].placing.position);
                let held = minus(centre, bodies[carrier].placing.position);
                let lifted = scaled(lift, area * step);
                bodies[index].kick(offset, lifted);
                bodies[carrier].kick(held, scaled(lifted, -1.0));
                let relative = minus(
                    bodies[index].velocity_at(offset),
                    bodies[carrier].velocity_at(held),
                );
                let speed = length(relative);
                let direction =
                    scaled(relative, 1.0 / libm::fmaximum_num(speed, f64::MIN_POSITIVE));
                let weight = bodies[index].weight(offset, direction)
                    + bodies[carrier].weight(held, direction);
                debug_assert!(weight > 0.0, "a body lying in a liquid moves free");
                let impulse = speed * -libm::expm1(-drag * area * weight * step) / weight;
                let slowed = scaled(direction, impulse);
                bodies[index].kick(offset, scaled(slowed, -1.0));
                bodies[carrier].kick(held, slowed);
                let (low, high) = under
                    .iter()
                    .map(|corner| corner.x * self.along.x + corner.y * self.along.y)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
                        (libm::fminimum_num(low, at), libm::fmaximum_num(high, at))
                    });
                self.impulses
                    .push((centre, slowed, libm::fmaximum_num(high - low, 0.0)));
                let turning = bodies[index].spin - bodies[carrier].spin;
                let inverse = bodies[index].inverse_inertia() + bodies[carrier].inverse_inertia();
                debug_assert!(inverse > 0.0, "a body lying in a liquid turns free");
                let held_back = turning * -libm::expm1(-drag * spread * inverse * step) / inverse;
                bodies[index].spin -= held_back * bodies[index].inverse_inertia();
                bodies[carrier].spin += held_back * bodies[carrier].inverse_inertia();
            }
        }
    }
}
