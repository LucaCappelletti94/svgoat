//! The curve the tension of a liquid's surface bends it into between the two walls it meets.
//!
//! The curve lies in a plane whose first axis runs along the straight surface from where it meets
//! its first wall and whose second points away from the liquid, both in scene units. It turns
//! along its length by its height over the square of the capillary length, as the Young–Laplace
//! equation under a pull asks, meets each wall at the contact angle through the liquid, and holds
//! as much area above the straight surface as it leaves below it.

use core::f64::consts::PI;

use crate::geom::Point;

use super::between;

/// Width in capillary lengths from which the curve at each wall flattens out before the middle,
/// so each is solved on its own.
const APART: f64 = 16.0;

/// Share of its turn the curve at one wall keeps from one point to the next.
const EASING: f64 = 0.9;

/// Largest turn in radians of the curve at one wall from one point to the next.
const TURN: f64 = 0.02;

/// Steps a curve spanning both walls takes across the lesser of the width and four capillary
/// lengths.
const STEPS: f64 = 96.0;

/// Rounds of raising or lowering the curve towards holding the area of the straight surface.
const ROUNDS: usize = 4;

/// Sine of the contact angle under which the curve runs so nearly along each wall that the
/// curve reaching the last wall only on turning past it counts as falling short of it.
const GRAZING: f64 = 1e-3;

/// Largest miss of the curve at the last wall left once the turning that gives it is pinned down,
/// past the steps along the curve rounding where it meets the wall.
const MISSED: f64 = 1e-4;

/// `count` points of the curve from its first wall to its last, closer together near both, for a
/// straight surface `width` long meeting the walls of unit directions `walls` out of the liquid
/// at a contact angle `contact` under a capillary length `capillary`. A wall lying so near along
/// the surface that no curve meets both walls leaves the surface straight.
pub(super) fn curve(
    width: f64,
    walls: (Point, Point),
    capillary: f64,
    contact: f64,
    count: u32,
) -> Vec<Point> {
    let straight = || spread(&[Point::default(), Point::new(width, 0.0)], count);
    if width <= 1e-9 {
        return straight();
    }
    let (first, last) = walls;
    let leaving = libm::atan2(-first.y, -first.x) + contact;
    let arriving = libm::atan2(-last.y, -last.x) - contact + PI;
    let solve: &dyn Fn(f64) -> Option<Vec<Point>> = if width >= APART * capillary {
        &|level| {
            let mut curve = hanging(first, leaving, level, capillary, width / 2.0)?;
            let mirrored = Point::new(-last.x, last.y);
            let far = hanging(mirrored, -arriving, level, capillary, width / 2.0)?;
            curve.extend(
                far.iter()
                    .rev()
                    .map(|point| Point::new(width - point.x, point.y)),
            );
            Some(curve)
        }
    } else {
        &|level| {
            Span {
                width,
                walls,
                leaving,
                arriving,
                bend: 1.0 / (capillary * capillary),
                step: libm::fminimum_num(width, 4.0 * capillary) / STEPS,
                contact: level,
                grazing: libm::sin(contact).abs() < GRAZING,
            }
            .curve()
        }
    };
    let mut level = 0.0;
    let Some(mut curve) = solve(level) else {
        return straight();
    };
    for _ in 1..ROUNDS {
        level -= (held(&curve, width) / width).clamp(-width / 4.0, width / 4.0);
        let Some(next) = solve(level) else {
            return straight();
        };
        curve = next;
    }
    spread(&curve, count)
}

/// Area the curve holds above the straight surface between the walls less what it leaves below.
fn held(curve: &[Point], width: f64) -> f64 {
    let corners = || {
        core::iter::once(Point::default())
            .chain(curve.iter().copied())
            .chain(core::iter::once(Point::new(width, 0.0)))
    };
    -corners()
        .zip(corners().skip(1).chain(core::iter::once(Point::default())))
        .map(|(from, to)| from.x * to.y - to.x * from.y)
        .sum::<f64>()
        / 2.0
}

/// The curve at a wall through the origin of unit direction `up` out of the liquid, leaving it at
/// the angle `leaving` from level and flattening out at the height `level`, up to `reach` along
/// the surface, absent when it meets the wall beyond that.
fn hanging(up: Point, leaving: f64, level: f64, capillary: f64, reach: f64) -> Option<Vec<Point>> {
    let height = |turn: f64| level - 2.0 * capillary * libm::sin(turn / 2.0);
    let start = height(leaving);
    let start = Point::new(start * up.x / up.y, start);
    if start.x >= reach {
        return None;
    }
    let mut curve = vec![start];
    if leaving.abs() > 1e-9 {
        let quarter = libm::tan(leaving / 4.0);
        let mut turn = leaving;
        loop {
            turn -= (turn * (1.0 - EASING)).clamp(-TURN, TURN);
            if libm::sin(turn / 2.0).abs() < 1e-9 {
                break;
            }
            let along = start.x
                - capillary * libm::log(libm::tan(turn / 4.0) / quarter)
                - 2.0 * capillary * (libm::cos(turn / 2.0) - libm::cos(leaving / 2.0));
            if along >= reach {
                break;
            }
            curve.push(Point::new(along, height(turn)));
        }
    }
    curve.push(Point::new(reach, level));
    Some(curve)
}

/// One curve from the first wall to the last, for a surface too narrow to flatten between them.
struct Span {
    width: f64,
    walls: (Point, Point),
    /// Angle from level at which the curve leaves the first wall.
    leaving: f64,
    /// Angle from level at which the curve reaches the last wall.
    arriving: f64,
    /// Turn per unit of length per unit of height, one over the capillary length squared.
    bend: f64,
    /// Length of each step along the curve.
    step: f64,
    /// Height at which the curve meets the first wall.
    contact: f64,
    /// Whether the curve meets the walls along them.
    grazing: bool,
}

/// Position along the surface, height and angle from level of a point of a curve.
type Heading = (f64, f64, f64);

impl Span {
    /// Position along the surface at which the curve meets the first wall.
    fn start(&self) -> f64 {
        let first = self.walls.0;
        self.contact * first.x / first.y
    }

    /// How far the point at `along` and `height` lies short of the last wall, negative beyond
    /// it.
    fn short_of_last(&self, along: f64, height: f64) -> f64 {
        let last = self.walls.1;
        last.x * height - last.y * (along - self.width)
    }

    /// The curve meeting both walls at their contact angle, absent when none does.
    fn curve(&self) -> Option<Vec<Point>> {
        if self.short_of_last(self.start(), self.contact) <= 0.0 {
            return None;
        }
        let miss = |turning: f64| self.shot(turning, None);
        let mut reach = 8.0 / self.width + 4.0 * self.bend.sqrt();
        let (mut below, mut above) = (miss(-reach), miss(reach));
        for _ in 0..30 {
            if below < 0.0 && above > 0.0 {
                break;
            }
            reach *= 2.0;
            (below, above) = (miss(-reach), miss(reach));
        }
        let (mut low, mut high) = (-reach, reach);
        let mut best = (f64::INFINITY, 0.0);
        let mut kept = 0_i8;
        for _ in 0..64 {
            let turning = (low * above - high * below) / (above - below);
            let missed = miss(turning);
            if missed.abs() < best.0 {
                best = (missed.abs(), turning);
            }
            if missed.abs() < 1e-10 || high - low < 1e-12 * reach {
                break;
            }
            if missed < 0.0 {
                (low, below) = (turning, missed);
                if kept < 0 {
                    above /= 2.0;
                }
                kept = -1;
            } else {
                (high, above) = (turning, missed);
                if kept > 0 {
                    below /= 2.0;
                }
                kept = 1;
            }
        }
        let mut curve = Vec::new();
        (self.shot(best.1, Some(&mut curve)).abs() < MISSED).then_some(curve)
    }

    /// Angle by which the curve leaving the first wall turning by `turning` per unit of length
    /// reaches the last wall short of its contact angle, a full turn either way when it never
    /// does, each point it passes pushed to `curve`. A grazing curve gives that angle times its
    /// size, and on turning to its contact angle short of the last wall how far short, in widths,
    /// signed as the turn it takes from the first wall to the last, either growing as evenly as
    /// the turning near where it meets the wall along it.
    fn shot(&self, turning: f64, mut curve: Option<&mut Vec<Point>>) -> f64 {
        let first = self.walls.0;
        let across = self.arriving - self.leaving;
        let inside_first = |(along, height, _): Heading| first.y * along - first.x * height;
        let inside_last = |(along, height, _): Heading| self.short_of_last(along, height);
        let slope = |(_, height, angle): Heading| -> Heading {
            (
                libm::cos(angle),
                libm::sin(angle),
                turning + (height - self.contact) * self.bend,
            )
        };
        let moved = |(along, height, angle): Heading, by: Heading, share: f64| -> Heading {
            (
                along + by.0 * share,
                height + by.1 * share,
                angle + by.2 * share,
            )
        };
        let mut heading = (self.start(), self.contact, self.leaving);
        let mut push = |heading: Heading| {
            if let Some(curve) = curve.as_deref_mut() {
                curve.push(Point::new(heading.0, heading.1));
            }
        };
        push(heading);
        let steps = libm::fminimum_num((4.0 * self.width / self.step).ceil(), 1e5);
        let mut taken = 0.0;
        loop {
            taken += 1.0;
            let step = self.step;
            let one = slope(heading);
            let two = slope(moved(heading, one, step / 2.0));
            let three = slope(moved(heading, two, step / 2.0));
            let four = slope(moved(heading, three, step));
            let next = (
                heading.0 + step * (one.0 + 2.0 * two.0 + 2.0 * three.0 + four.0) / 6.0,
                heading.1 + step * (one.1 + 2.0 * two.1 + 2.0 * three.1 + four.1) / 6.0,
                heading.2 + step * (one.2 + 2.0 * two.2 + 2.0 * three.2 + four.2) / 6.0,
            );
            let (before, after) = (inside_last(heading), inside_last(next));
            let reached = if after <= 0.0 {
                before / (before - after)
            } else {
                f64::INFINITY
            };
            let turned = if self.grazing && (next.2 - self.arriving) * across > 0.0 {
                (self.arriving - heading.2) / (next.2 - heading.2)
            } else {
                f64::INFINITY
            };
            let share = libm::fminimum_num(reached, turned);
            if share.is_finite() {
                let by = (next.0 - heading.0, next.1 - heading.1, next.2 - heading.2);
                let at = moved(heading, by, share);
                push(at);
                let missed = at.2 - self.arriving;
                return if turned < reached {
                    across.signum() * inside_last(at) / self.width
                } else if self.grazing {
                    missed * missed.abs()
                } else {
                    missed
                };
            }
            if inside_first(next) < -1e-9 * self.width || next.2.abs() >= PI || taken >= steps {
                return 2.0 * PI * next.2.signum();
            }
            heading = next;
            push(heading);
        }
    }
}

/// `count` points along `curve` from its first point to its last, spaced by its length closer
/// together near both ends.
fn spread(curve: &[Point], count: u32) -> Vec<Point> {
    let mut lengths = Vec::with_capacity(curve.len());
    let mut length = 0.0;
    lengths.push(length);
    for pair in curve.windows(2) {
        length += libm::hypot(pair[1].x - pair[0].x, pair[1].y - pair[0].y);
        lengths.push(length);
    }
    let last = f64::from(count.saturating_sub(1).max(1));
    let mut segment = 0;
    (0..count)
        .map(|index| {
            let at = length * (1.0 - libm::cos(PI * f64::from(index) / last)) / 2.0;
            while segment + 2 < curve.len() && lengths[segment + 1] < at {
                segment += 1;
            }
            let span = lengths[segment + 1] - lengths[segment];
            let fraction = if span > 0.0 {
                ((at - lengths[segment]) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            between(curve[segment], curve[segment + 1], fraction)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use core::f64::consts::FRAC_PI_2;

    use super::*;

    /// Whether every point of `curve` lies on the straight surface.
    fn straight(curve: &[Point]) -> bool {
        curve.iter().all(|point| point.y.abs() < 1e-9)
    }

    #[test]
    fn a_surface_of_no_width_stays_at_its_wall() {
        let upright = (Point::new(0.0, 1.0), Point::new(0.0, 1.0));
        let point = curve(0.0, upright, 13.0, 0.0, 5);
        assert_eq!(point.len(), 5);
        assert!(
            point
                .iter()
                .all(|at| at.x.abs() < 1e-12 && at.y.abs() < 1e-12),
            "{point:?}"
        );
    }

    #[test]
    fn a_wide_surface_meeting_upright_walls_square_stays_flat() {
        let upright = (Point::new(0.0, 1.0), Point::new(0.0, 1.0));
        let flat = curve(400.0, upright, 13.0, FRAC_PI_2, 9);
        assert!(straight(&flat), "{flat:?}");
        assert!((flat[8].x - 400.0).abs() < 1e-9, "{flat:?}");
    }

    #[test]
    fn a_wall_leaning_nearly_along_the_surface_leaves_it_straight() {
        for (lean, side, width) in [
            (0.01_f64, 1.0, 40.0),
            (0.01, 1.0, 400.0),
            (0.001, -1.0, 40.0),
        ] {
            let leaning = (
                Point::new(side * libm::cos(lean), libm::sin(lean)),
                Point::new(-side * libm::cos(lean), libm::sin(lean)),
            );
            let surface = curve(width, leaning, 13.0, 0.0, 9);
            assert!(straight(&surface), "{side} {width}: {surface:?}");
        }
    }
}
