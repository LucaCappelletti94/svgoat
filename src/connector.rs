//! Curves through points fixed in other elements, reshaped as those elements move.

use core::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::geom::Point;
use crate::time::fmt_num;

const CHORDS: u32 = 16;

const PIECES: u32 = 4;

/// A curve through points fixed in other elements of a timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Connector {
    /// Points it starts at, bends towards and ends at, in order.
    pub points: Vec<ControlPoint>,
    /// Holten's β, from 0 for a straight line to 1 for a curve following its control polygon.
    pub bundling: f64,
    /// Widths of the filled outline it draws, `None` for a centreline its element strokes.
    pub taper: Option<Taper>,
}

/// A point fixed in an element.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlPoint {
    /// Id of the element it is fixed in.
    pub element: String,
    /// Position in the units that element's content is drawn in.
    pub at: Point,
    /// Shift in the units the connector is drawn in.
    pub offset: Point,
}

/// Widths of a filled outline at its start and at its end, changing evenly along its length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Taper {
    /// Width at the first control point.
    pub start: f64,
    /// Width at the last control point.
    pub end: f64,
}

/// How a connector is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Width {
    /// A stroke of one width.
    Stroke(f64),
    /// A stroke of one width, dashed from its start.
    Dashed {
        /// Stroke width.
        width: f64,
        /// Length of each dash.
        dash: f64,
        /// Length of each gap.
        gap: f64,
    },
    /// A filled outline tapering from one width to another.
    Taper(Taper),
}

/// Path data of a move and cubic curves, with as many curves at every shape of one connector.
#[derive(Debug, Clone, PartialEq)]
pub struct Curves {
    /// The first point, then the two control points and the end of each curve.
    pub points: Vec<Point>,
    /// Whether the path closes back to its first point.
    pub closed: bool,
}

impl Connector {
    /// Its shape through `places`, its control points in the units it is drawn in, drawn along
    /// `draw` of its length, its widths times `stroke`.
    #[must_use]
    pub fn curves(&self, places: &[Point], draw: f64, stroke: f64) -> Curves {
        let segments = beziers(&straightened(places, self.bundling));
        let lengths: Vec<f64> = segments.iter().map(length).collect();
        let total: f64 = lengths.iter().sum();
        let drawn = cut(&segments, &lengths, draw * total);
        match self.taper {
            None => Curves {
                points: drawn
                    .first()
                    .map(|first| first[0])
                    .into_iter()
                    .chain(
                        drawn
                            .iter()
                            .flat_map(|segment| [segment[1], segment[2], segment[3]]),
                    )
                    .collect(),
                closed: false,
            },
            Some(taper) => outline(&drawn, taper, total, stroke),
        }
    }
}

impl Curves {
    /// SVG path data.
    #[must_use]
    pub fn data(&self) -> String {
        path_data(&self.points, self.closed, fmt_num)
    }

    /// Points along the path, `per_curve` on each curve.
    pub(crate) fn flattened(&self, per_curve: u32) -> Vec<Point> {
        let mut points: Vec<Point> = self.points.first().copied().into_iter().collect();
        for window in self.points.windows(4).step_by(3) {
            let segment = [window[0], window[1], window[2], window[3]];
            points.extend(
                (1..=per_curve).map(|step| at(&segment, f64::from(step) / f64::from(per_curve))),
            );
        }
        points
    }
}

/// SVG path data of the move to the first of `points` and the cubic curves through the rest,
/// every coordinate written by `number`.
pub(crate) fn path_data(points: &[Point], closed: bool, number: impl Fn(f64) -> String) -> String {
    let mut data = String::new();
    let Some((first, mut rest)) = points.split_first() else {
        return data;
    };
    let _ = write!(data, "M{} {}", number(first.x), number(first.y));
    while let [first, second, end, after @ ..] = rest {
        let _ = write!(
            data,
            "C{} {} {} {} {} {}",
            number(first.x),
            number(first.y),
            number(second.x),
            number(second.y),
            number(end.x),
            number(end.y)
        );
        rest = after;
    }
    if closed {
        data.push('Z');
    }
    data
}

/// `index` over `count`, both below 2³².
fn ratio(index: usize, count: usize) -> f64 {
    let whole = |value: usize| f64::from(u32::try_from(value).expect("fewer than 2³² points"));
    whole(index) / whole(count)
}

fn lerp(from: Point, to: Point, share: f64) -> Point {
    Point::new(
        from.x + (to.x - from.x) * share,
        from.y + (to.y - from.y) * share,
    )
}

/// `places` drawn towards the line from the first to the last by `1 - bundling`, as Holten
/// straightens a bundled edge.
fn straightened(places: &[Point], bundling: f64) -> Vec<Point> {
    let (Some(&first), Some(&last)) = (places.first(), places.last()) else {
        return Vec::new();
    };
    let last_index = places.len() - 1;
    places
        .iter()
        .enumerate()
        .map(|(index, &place)| {
            if last_index == 0 {
                return place;
            }
            lerp(lerp(first, last, ratio(index, last_index)), place, bundling)
        })
        .collect()
}

/// Cubic Bézier curves of the clamped uniform B-spline through `points`, of degree three or one
/// less than the number of points.
fn beziers(points: &[Point]) -> Vec<[Point; 4]> {
    match *points {
        [] => Vec::new(),
        [only] => vec![[only; 4]],
        [first, last] => vec![[
            first,
            lerp(first, last, 1.0 / 3.0),
            lerp(first, last, 2.0 / 3.0),
            last,
        ]],
        [first, middle, last] => vec![[
            first,
            lerp(first, middle, 2.0 / 3.0),
            lerp(last, middle, 2.0 / 3.0),
            last,
        ]],
        _ => spline(points),
    }
}

/// Bézier curves of the clamped uniform cubic B-spline through four or more `points`, each inner
/// knot inserted until it is threefold.
fn spline(points: &[Point]) -> Vec<[Point; 4]> {
    let spans = points.len() - 3;
    let end = ratio(spans, 1);
    let mut knots: Vec<f64> = core::iter::repeat_n(0.0, 4)
        .chain((1..spans).map(|knot| ratio(knot, 1)))
        .chain(core::iter::repeat_n(end, 4))
        .collect();
    let mut points = points.to_vec();
    for knot in 1..spans {
        for _ in 0..2 {
            insert(&mut knots, &mut points, ratio(knot, 1));
        }
    }
    points
        .windows(4)
        .step_by(3)
        .map(|window| [window[0], window[1], window[2], window[3]])
        .collect()
}

/// Inserts `knot`, a whole number inside the knot vector, into the cubic B-spline `points` by
/// Boehm's rule.
fn insert(knots: &mut Vec<f64>, points: &mut Vec<Point>, knot: f64) {
    let span = knots
        .iter()
        .rposition(|&value| value <= knot)
        .expect("an inner knot follows the clamped start");
    let multiplicity = knots
        .iter()
        .filter(|&&value| (value - knot).abs() < 0.5)
        .count();
    let inserted = (0..=points.len())
        .map(|index| {
            if index + 3 <= span {
                points[index]
            } else if index + multiplicity > span {
                points[index - 1]
            } else {
                let share = (knot - knots[index]) / (knots[index + 3] - knots[index]);
                lerp(points[index - 1], points[index], share)
            }
        })
        .collect();
    knots.insert(span + 1, knot);
    *points = inserted;
}

/// Point at `share` along `segment`.
fn at(segment: &[Point; 4], share: f64) -> Point {
    let [first, second, third, fourth] = *segment;
    let (near, middle, far) = (
        lerp(first, second, share),
        lerp(second, third, share),
        lerp(third, fourth, share),
    );
    lerp(lerp(near, middle, share), lerp(middle, far, share), share)
}

/// `segment` split at `share` into the curve before and the curve after.
fn split(segment: &[Point; 4], share: f64) -> ([Point; 4], [Point; 4]) {
    let [first, second, third, fourth] = *segment;
    let (near, middle, far) = (
        lerp(first, second, share),
        lerp(second, third, share),
        lerp(third, fourth, share),
    );
    let (inner, outer) = (lerp(near, middle, share), lerp(middle, far, share));
    let point = lerp(inner, outer, share);
    ([first, near, inner, point], [point, outer, far, fourth])
}

/// Length of `segment`, measured along [`CHORDS`] chords.
fn length(segment: &[Point; 4]) -> f64 {
    let mut previous = segment[0];
    (1..=CHORDS)
        .map(|chord| {
            let point = at(segment, f64::from(chord) / f64::from(CHORDS));
            let step = previous.distance(point);
            previous = point;
            step
        })
        .sum()
}

/// Share of `segment` at which `distance` along it is reached.
fn share_at(segment: &[Point; 4], distance: f64) -> f64 {
    let mut previous = segment[0];
    let mut travelled = 0.0;
    for chord in 1..=CHORDS {
        let point = at(segment, f64::from(chord) / f64::from(CHORDS));
        let step = previous.distance(point);
        if step > 0.0 && travelled + step >= distance {
            return (f64::from(chord - 1) + (distance - travelled) / step) / f64::from(CHORDS);
        }
        travelled += step;
        previous = point;
    }
    1.0
}

/// `segments` drawn along `distance` of their `lengths`, each curve past it shrunk onto the end of
/// what is drawn.
fn cut(segments: &[[Point; 4]], lengths: &[f64], distance: f64) -> Vec<[Point; 4]> {
    let total: f64 = lengths.iter().sum();
    if distance >= total {
        return segments.to_vec();
    }
    let mut remaining = libm::fmaximum_num(distance, 0.0);
    let mut tip = None;
    segments
        .iter()
        .zip(lengths)
        .map(|(segment, &length)| {
            if let Some(tip) = tip {
                return [tip; 4];
            }
            if remaining > length {
                remaining -= length;
                return *segment;
            }
            let (before, _) = split(segment, share_at(segment, remaining));
            tip = Some(before[3]);
            before
        })
        .collect()
}

/// Unit normal of the first nonzero direction among `directions`.
fn normal(directions: [Point; 3]) -> Option<Point> {
    directions.into_iter().find_map(|direction| {
        let size = libm::hypot(direction.x, direction.y);
        (size > 1e-12).then(|| Point::new(-direction.y / size, direction.x / size))
    })
}

fn shifted(point: Point, normal: Point, distance: f64) -> Point {
    Point::new(point.x + normal.x * distance, point.y + normal.y * distance)
}

/// The filled outline of `segments` tapering as `taper` sets along a curve `total` long, its
/// widths times `stroke`, each curve in [`PIECES`] pieces offset to both sides.
fn outline(segments: &[[Point; 4]], taper: Taper, total: f64, stroke: f64) -> Curves {
    let pieces: Vec<[Point; 4]> = segments
        .iter()
        .flat_map(|segment| {
            (0..PIECES).map(move |piece| {
                let (_, rest) = split(segment, f64::from(piece) / f64::from(PIECES));
                split(&rest, 1.0 / f64::from(PIECES - piece)).0
            })
        })
        .collect();
    let mut travelled = 0.0;
    let half = |travelled: f64| {
        let share = if total > 0.0 { travelled / total } else { 0.0 };
        (taper.start + (taper.end - taper.start) * share) * stroke / 2.0
    };
    let mut ends: Vec<(Point, Option<Point>, f64)> = Vec::with_capacity(pieces.len() + 1);
    for piece in &pieces {
        let [first, second, third, fourth] = *piece;
        ends.push((
            first,
            normal([
                Point::new(second.x - first.x, second.y - first.y),
                Point::new(third.x - first.x, third.y - first.y),
                Point::new(fourth.x - first.x, fourth.y - first.y),
            ]),
            half(travelled),
        ));
        travelled += length(piece);
    }
    if let Some(&[first, second, third, fourth]) = pieces.last() {
        ends.push((
            fourth,
            normal([
                Point::new(fourth.x - third.x, fourth.y - third.y),
                Point::new(fourth.x - second.x, fourth.y - second.y),
                Point::new(fourth.x - first.x, fourth.y - first.y),
            ]),
            half(travelled),
        ));
    }
    let mut carried = ends
        .iter()
        .find_map(|(_, normal, _)| *normal)
        .unwrap_or_default();
    let offsets: Vec<(Point, f64)> = ends
        .iter()
        .map(|&(_, normal, half)| {
            carried = normal.unwrap_or(carried);
            (carried, half)
        })
        .collect();
    let side = |sign: f64, index: usize, point: Point| {
        let (normal, half) = offsets[index];
        shifted(point, normal, sign * half)
    };
    let mut points = Vec::with_capacity(6 * pieces.len() + 4);
    if let Some(first) = pieces.first() {
        points.push(side(1.0, 0, first[0]));
    }
    for (index, piece) in pieces.iter().enumerate() {
        points.extend([
            side(1.0, index, piece[1]),
            side(1.0, index + 1, piece[2]),
            side(1.0, index + 1, piece[3]),
        ]);
    }
    if let Some(last) = pieces.last() {
        let (left, right) = (
            side(1.0, pieces.len(), last[3]),
            side(-1.0, pieces.len(), last[3]),
        );
        points.extend([left, right, right]);
    }
    for (index, piece) in pieces.iter().enumerate().rev() {
        points.extend([
            side(-1.0, index + 1, piece[2]),
            side(-1.0, index, piece[1]),
            side(-1.0, index, piece[0]),
        ]);
    }
    Curves {
        points,
        closed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connector(bundling: f64, taper: Option<Taper>) -> Connector {
        Connector {
            points: Vec::new(),
            bundling,
            taper,
        }
    }

    fn close(first: Point, second: Point) -> bool {
        first.distance(second) < 1e-9
    }

    #[test]
    fn two_points_draw_a_straight_segment() {
        let curves =
            connector(0.85, None).curves(&[Point::new(0.0, 0.0), Point::new(30.0, 0.0)], 1.0, 1.0);
        assert_eq!(curves.data(), "M0 0C10 0 20 0 30 0");
    }

    #[test]
    fn four_points_at_full_bundling_are_one_bezier_curve() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(0.0, 40.0),
            Point::new(100.0, 40.0),
            Point::new(100.0, 80.0),
        ];
        assert_eq!(
            connector(1.0, None).curves(&places, 1.0, 1.0).points,
            places
        );
    }

    #[test]
    fn no_bundling_lays_every_control_point_on_the_line() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(-50.0, 90.0),
            Point::new(70.0, -20.0),
            Point::new(10.0, 40.0),
            Point::new(30.0, 30.0),
        ];
        for point in connector(0.0, None).curves(&places, 1.0, 1.0).points {
            assert!((point.x - point.y).abs() < 1e-9, "{point:?}");
        }
    }

    #[test]
    fn spline_curves_join_smoothly_and_keep_their_ends() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(20.0, 60.0),
            Point::new(80.0, 70.0),
            Point::new(120.0, 10.0),
            Point::new(160.0, 50.0),
            Point::new(200.0, 0.0),
        ];
        let points = connector(1.0, None).curves(&places, 1.0, 1.0).points;
        assert_eq!(points.len(), 1 + 3 * 3);
        assert!(close(points[0], places[0]) && close(points[9], places[5]));
        for joint in [3, 6] {
            let (before, here, after) = (points[joint - 1], points[joint], points[joint + 1]);
            assert!(
                close(
                    Point::new(here.x - before.x, here.y - before.y),
                    Point::new(after.x - here.x, after.y - here.y)
                ),
                "joint {joint}"
            );
        }
    }

    #[test]
    fn a_drawn_fraction_cuts_the_curve_along_its_length() {
        let places = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let half = connector(1.0, None).curves(&places, 0.5, 1.0);
        assert!(close(*half.points.last().unwrap(), Point::new(50.0, 0.0)));
        let none = connector(1.0, None).curves(&places, 0.0, 1.0);
        assert!(none.points.iter().all(|point| close(*point, places[0])));
    }

    #[test]
    fn three_points_draw_the_quadratic_b_spline() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(40.0, 80.0),
            Point::new(100.0, 0.0),
        ];
        let points = connector(1.0, None).curves(&places, 1.0, 1.0).points;
        assert_eq!(points.len(), 4);
        assert!(close(points[0], places[0]) && close(points[3], places[2]));
        assert!(close(
            at(&[points[0], points[1], points[2], points[3]], 0.5),
            Point::new(45.0, 40.0)
        ));
    }

    #[test]
    fn a_drawn_fraction_of_a_spline_collapses_the_curves_past_its_tip() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(20.0, 60.0),
            Point::new(80.0, 70.0),
            Point::new(120.0, 10.0),
            Point::new(160.0, 50.0),
            Point::new(200.0, 0.0),
        ];
        let travelled = |curves: &Curves| {
            curves
                .flattened(64)
                .windows(2)
                .map(|pair| pair[0].distance(pair[1]))
                .sum::<f64>()
        };
        let whole = connector(1.0, None).curves(&places, 1.0, 1.0);
        let half = connector(1.0, None).curves(&places, 0.5, 1.0);
        assert_eq!(half.points.len(), whole.points.len());
        assert!(close(half.points[0], places[0]));
        let tip = *half.points.last().unwrap();
        assert!(close(half.points[half.points.len() - 4], tip));
        assert!((travelled(&half) / travelled(&whole) - 0.5).abs() < 1e-2);
    }

    #[test]
    fn one_place_draws_a_point_and_none_draws_nothing() {
        let tapered = connector(
            1.0,
            Some(Taper {
                start: 2.0,
                end: 2.0,
            }),
        );
        for shape in [connector(1.0, None), tapered] {
            assert_eq!(shape.curves(&[], 1.0, 1.0).data(), "");
            let point = shape.curves(&[Point::new(5.0, 5.0)], 0.5, 1.0);
            assert_ne!(point.points, Vec::new());
            assert!(
                point
                    .points
                    .iter()
                    .all(|corner| corner.distance(Point::new(5.0, 5.0)) <= 1.0)
            );
        }
    }

    #[test]
    fn a_taper_keeps_its_commands_and_its_widths_at_both_ends() {
        let tapered = connector(
            1.0,
            Some(Taper {
                start: 6.0,
                end: 2.0,
            }),
        );
        let places = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let whole = tapered.curves(&places, 1.0, 1.0);
        let pieces = usize::try_from(PIECES).unwrap();
        assert_eq!(whole.points.len(), 1 + 3 * (2 * pieces + 1));
        assert!(whole.closed);
        assert!(close(whole.points[0], Point::new(0.0, 3.0)));
        let tip = 3 * pieces;
        assert!(close(whole.points[tip], Point::new(100.0, 1.0)));
        assert!(close(whole.points[tip + 3], Point::new(100.0, -1.0)));
        assert!(close(*whole.points.last().unwrap(), Point::new(0.0, -3.0)));
        let doubled = tapered.curves(&places, 1.0, 2.0);
        assert!(close(doubled.points[0], Point::new(0.0, 6.0)));
        let started = tapered.curves(&places, 0.25, 1.0);
        assert_eq!(started.points.len(), whole.points.len());
        assert!(close(started.points[tip], Point::new(25.0, 2.5)));
    }
}
