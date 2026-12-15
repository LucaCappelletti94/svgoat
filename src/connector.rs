//! Curves through points fixed in other elements, reshaped as those elements move.

use core::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::geom::Point;
use crate::time::fmt_num;

const CHORDS: u32 = 16;

const PIECES: u32 = 4;

const DASH_PIECES: usize = 2;

const MOST_DASHES: f64 = 10_000.0;

/// A curve through points fixed in other elements of a timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Connector {
    /// Points it starts at, bends towards and ends at, in order.
    pub points: Vec<ControlPoint>,
    /// Holten's β, from 0 for a straight line to 1 for a curve following its control polygon.
    pub bundling: f64,
    /// Filled outline it draws, `None` for a centreline its element strokes.
    pub fill: Option<Fill>,
}

/// A filled outline along a connector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    /// Its widths.
    pub taper: Taper,
    /// Dashes it is cut into, `None` for one whole outline.
    pub dashes: Option<Dashes>,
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

/// Lengths of the dashes a connector is cut into and of the gaps between them, laid from its
/// start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dashes {
    /// Length of each dash.
    pub dash: f64,
    /// Length of each gap.
    pub gap: f64,
}

/// How wide a connector is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Width {
    /// A stroke of one width.
    Stroke(f64),
    /// A filled outline tapering from one width to another.
    Taper(Taper),
}

/// Path data of paths of a move and cubic curves, every path as many curves long.
#[derive(Debug, Clone, PartialEq)]
pub struct Curves {
    /// For each path in turn, its first point, then the two control points and the end of each of
    /// its curves.
    pub points: Vec<Point>,
    /// Number of paths.
    pub paths: usize,
    /// Whether each path closes back to its first point.
    pub closed: bool,
}

impl Connector {
    /// Its shape through `places`, its control points in the units it is drawn in, drawn along
    /// `draw` of its length, its widths and dashes times `stroke`. A dashed outline is cut into at
    /// least `dashes` dashes, those past what is drawn collapsed onto its tip.
    #[must_use]
    pub fn curves(&self, places: &[Point], draw: f64, stroke: f64, dashes: usize) -> Curves {
        let segments = beziers(&straightened(places, self.bundling));
        let lengths: Vec<f64> = segments.iter().map(length).collect();
        let total: f64 = lengths.iter().sum();
        let Some(Fill {
            taper,
            dashes: pattern,
        }) = self.fill
        else {
            let drawn = cut(&segments, &lengths, draw * total);
            return Curves {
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
                paths: 1,
                closed: false,
            };
        };
        let half = |travelled: f64| {
            let share = if total > 0.0 { travelled / total } else { 0.0 };
            (taper.start + (taper.end - taper.start) * share) * stroke / 2.0
        };
        let mut points = Vec::new();
        let period = pattern.map_or(0.0, |pattern| (pattern.dash + pattern.gap) * stroke);
        let Some(pattern) = pattern.filter(|_| period > 0.0 && !segments.is_empty()) else {
            let drawn = cut(&segments, &lengths, draw * total);
            outline(&pieces(&drawn), 0.0, half, &mut points);
            return Curves {
                points,
                paths: 1,
                closed: true,
            };
        };
        let natural = (total / period).ceil().clamp(1.0, MOST_DASHES);
        debug_assert!(natural.is_finite(), "a finite curve with a positive period");
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number clamped to 1..=MOST_DASHES"
        )]
        let count = (natural as usize).max(dashes);
        let drawn = (draw * total).clamp(0.0, total);
        let (tip, _) = along(&segments, &lengths, drawn);
        let dash = pattern.dash * stroke;
        points.reserve(count * (6 * DASH_PIECES + 4));
        let mut start = 0.0;
        for _ in 0..count {
            let end = libm::fminimum_num(start + dash, drawn);
            let ends: [(Point, Point, f64); DASH_PIECES + 1] = core::array::from_fn(|step| {
                if start >= drawn {
                    return (tip, Point::default(), drawn);
                }
                let distance = start + (end - start) * ratio(step, DASH_PIECES);
                let (point, direction) = along(&segments, &lengths, distance);
                (point, direction.unwrap_or_default(), distance)
            });
            let stretches: [[Point; 4]; DASH_PIECES] = core::array::from_fn(|index| {
                let ((from, leaving, near), (to, arriving, far)) = (ends[index], ends[index + 1]);
                let reach = (far - near) / 3.0;
                [
                    from,
                    shifted(from, leaving, reach),
                    shifted(to, arriving, -reach),
                    to,
                ]
            });
            outline(&stretches, ends[0].2, half, &mut points);
            start += period;
        }
        Curves {
            points,
            paths: count,
            closed: true,
        }
    }
}

impl Curves {
    /// SVG path data.
    #[must_use]
    pub fn data(&self) -> String {
        path_data(&self.points, self.paths, self.closed, fmt_num)
    }

    /// Points along each path, `per_curve` on each curve.
    pub(crate) fn flattened(&self, per_curve: u32) -> Vec<Vec<Point>> {
        each_path(&self.points, self.paths)
            .map(|path| {
                let mut points: Vec<Point> = path.first().copied().into_iter().collect();
                for window in path.windows(4).step_by(3) {
                    let segment = [window[0], window[1], window[2], window[3]];
                    points.extend(
                        (1..=per_curve)
                            .map(|step| at(&segment, f64::from(step) / f64::from(per_curve))),
                    );
                }
                points
            })
            .collect()
    }
}

/// `points` split into `paths` paths as long as each other.
fn each_path(points: &[Point], paths: usize) -> core::slice::Chunks<'_, Point> {
    points.chunks(points.len().checked_div(paths).unwrap_or(0).max(1))
}

/// SVG path data of `paths` paths as long as each other, each the move to its first point and the
/// cubic curves through the rest, every coordinate written by `number`.
pub(crate) fn path_data(
    points: &[Point],
    paths: usize,
    closed: bool,
    number: impl Fn(f64) -> String,
) -> String {
    let mut data = String::new();
    for (first, mut rest) in each_path(points, paths).filter_map(<[Point]>::split_first) {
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

/// Point `distance` along `segments` of `lengths`, with the unit direction the curve takes there
/// when it has one.
fn along(segments: &[[Point; 4]], lengths: &[f64], distance: f64) -> (Point, Option<Point>) {
    let mut remaining = distance;
    let index = lengths[..lengths.len() - 1]
        .iter()
        .position(|&length| {
            let within = remaining <= length;
            if !within {
                remaining -= length;
            }
            within
        })
        .unwrap_or(lengths.len() - 1);
    let (before, after) = split(&segments[index], share_at(&segments[index], remaining));
    let leaving = |from: Point, to: Point| Point::new(to.x - from.x, to.y - from.y);
    (
        after[0],
        unit([
            leaving(after[0], after[1]),
            leaving(after[0], after[2]),
            leaving(after[0], after[3]),
            leaving(before[2], before[3]),
            leaving(before[1], before[3]),
            leaving(before[0], before[3]),
        ]),
    )
}

/// Unit vector of the first nonzero one among `directions`.
fn unit<const N: usize>(directions: [Point; N]) -> Option<Point> {
    directions.into_iter().find_map(|direction| {
        let size = libm::hypot(direction.x, direction.y);
        (size > 1e-12).then(|| Point::new(direction.x / size, direction.y / size))
    })
}

/// Unit normal of the first nonzero direction among `directions`.
fn normal(directions: [Point; 3]) -> Option<Point> {
    unit(directions).map(|direction| Point::new(-direction.y, direction.x))
}

fn shifted(point: Point, normal: Point, distance: f64) -> Point {
    Point::new(point.x + normal.x * distance, point.y + normal.y * distance)
}

/// `segments` each in [`PIECES`] pieces.
fn pieces(segments: &[[Point; 4]]) -> Vec<[Point; 4]> {
    segments
        .iter()
        .flat_map(|segment| {
            (0..PIECES).map(move |piece| {
                let (_, rest) = split(segment, f64::from(piece) / f64::from(PIECES));
                split(&rest, 1.0 / f64::from(PIECES - piece)).0
            })
        })
        .collect()
}

/// Appends to `points` the closed outline of `pieces` of a curve, starting `from` along it, its
/// half width at each length along the curve as `half` sets, each piece offset to both sides.
fn outline(pieces: &[[Point; 4]], from: f64, half: impl Fn(f64) -> f64, points: &mut Vec<Point>) {
    let mut travelled = from;
    let mut ends: Vec<(Point, Option<Point>, f64)> = Vec::with_capacity(pieces.len() + 1);
    for piece in pieces {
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
    points.reserve(6 * pieces.len() + 4);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connector(bundling: f64, taper: Option<Taper>) -> Connector {
        Connector {
            points: Vec::new(),
            bundling,
            fill: taper.map(|taper| Fill {
                taper,
                dashes: None,
            }),
        }
    }

    fn close(first: Point, second: Point) -> bool {
        first.distance(second) < 1e-9
    }

    #[test]
    fn two_points_draw_a_straight_segment() {
        let curves = connector(0.85, None).curves(
            &[Point::new(0.0, 0.0), Point::new(30.0, 0.0)],
            1.0,
            1.0,
            0,
        );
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
            connector(1.0, None).curves(&places, 1.0, 1.0, 0).points,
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
        for point in connector(0.0, None).curves(&places, 1.0, 1.0, 0).points {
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
        let points = connector(1.0, None).curves(&places, 1.0, 1.0, 0).points;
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
        let half = connector(1.0, None).curves(&places, 0.5, 1.0, 0);
        assert!(close(*half.points.last().unwrap(), Point::new(50.0, 0.0)));
        let none = connector(1.0, None).curves(&places, 0.0, 1.0, 0);
        assert!(none.points.iter().all(|point| close(*point, places[0])));
    }

    #[test]
    fn three_points_draw_the_quadratic_b_spline() {
        let places = [
            Point::new(0.0, 0.0),
            Point::new(40.0, 80.0),
            Point::new(100.0, 0.0),
        ];
        let points = connector(1.0, None).curves(&places, 1.0, 1.0, 0).points;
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
            curves.flattened(64)[0]
                .windows(2)
                .map(|pair| pair[0].distance(pair[1]))
                .sum::<f64>()
        };
        let whole = connector(1.0, None).curves(&places, 1.0, 1.0, 0);
        let half = connector(1.0, None).curves(&places, 0.5, 1.0, 0);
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
            assert_eq!(shape.curves(&[], 1.0, 1.0, 0).data(), "");
            let point = shape.curves(&[Point::new(5.0, 5.0)], 0.5, 1.0, 0);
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
        let whole = tapered.curves(&places, 1.0, 1.0, 0);
        let pieces = usize::try_from(PIECES).unwrap();
        assert_eq!(whole.points.len(), 1 + 3 * (2 * pieces + 1));
        assert!(whole.closed);
        assert!(close(whole.points[0], Point::new(0.0, 3.0)));
        let tip = 3 * pieces;
        assert!(close(whole.points[tip], Point::new(100.0, 1.0)));
        assert!(close(whole.points[tip + 3], Point::new(100.0, -1.0)));
        assert!(close(*whole.points.last().unwrap(), Point::new(0.0, -3.0)));
        let doubled = tapered.curves(&places, 1.0, 2.0, 0);
        assert!(close(doubled.points[0], Point::new(0.0, 6.0)));
        let started = tapered.curves(&places, 0.25, 1.0, 0);
        assert_eq!(started.points.len(), whole.points.len());
        assert!(close(started.points[tip], Point::new(25.0, 2.5)));
    }

    #[test]
    fn dashes_cut_the_taper_from_its_start_and_collapse_past_its_tip() {
        let dashed = Connector {
            points: Vec::new(),
            bundling: 1.0,
            fill: Some(Fill {
                taper: Taper {
                    start: 6.0,
                    end: 2.0,
                },
                dashes: Some(Dashes {
                    dash: 10.0,
                    gap: 15.0,
                }),
            }),
        };
        let places = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let whole = dashed.curves(&places, 1.0, 1.0, 0);
        let per_dash = 6 * DASH_PIECES + 4;
        assert_eq!((whole.paths, whole.points.len()), (4, 4 * per_dash));
        assert!(whole.closed);
        let tip = 3 * DASH_PIECES;
        for (index, dash) in whole.points.chunks(per_dash).enumerate() {
            let start = 25.0 * ratio(index, 1);
            let half = |at: f64| 3.0 - 2.0 * at / 100.0;
            assert!(close(dash[0], Point::new(start, half(start))), "{dash:?}");
            let end = start + 10.0;
            assert!(close(dash[tip], Point::new(end, half(end))), "{dash:?}");
            assert!(
                close(dash[tip + 3], Point::new(end, -half(end))),
                "{dash:?}"
            );
        }
        let halved = dashed.curves(&places, 1.0, 0.5, 0);
        assert_eq!(halved.paths, 8);
        assert!(close(halved.points[per_dash], Point::new(12.5, 1.375)));
        let spline = Connector {
            fill: dashed.fill,
            ..connector(1.0, None)
        };
        let bends = [
            Point::new(0.0, 0.0),
            Point::new(20.0, 60.0),
            Point::new(80.0, 70.0),
            Point::new(120.0, 10.0),
            Point::new(160.0, 50.0),
            Point::new(200.0, 0.0),
        ];
        let centreline = connector(1.0, None)
            .curves(&bends, 1.0, 1.0, 0)
            .flattened(256);
        let total: f64 = centreline[0]
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum();
        let on_curve = |distance: f64| {
            let mut travelled = 0.0;
            centreline[0]
                .windows(2)
                .find_map(|pair| {
                    let step = pair[0].distance(pair[1]);
                    let share = (distance - travelled) / step;
                    travelled += step;
                    (travelled >= distance).then(|| lerp(pair[0], pair[1], share))
                })
                .unwrap()
        };
        let cut = spline.curves(&bends, 1.0, 1.0, 0);
        let last = 25.0 * ratio(cut.paths - 1, 1);
        assert!(last < total && last + 25.0 >= total, "{} dashes", cut.paths);
        for (index, dash) in cut.points.chunks(per_dash).enumerate() {
            let start = 25.0 * ratio(index, 1);
            let (left, right) = (dash[0], dash[per_dash - 1]);
            assert!(
                lerp(left, right, 0.5).distance(on_curve(start)) < 0.25,
                "dash {index}"
            );
            let width = 6.0 - 4.0 * start / total;
            assert!((left.distance(right) - width).abs() < 0.01, "dash {index}");
        }
        let started = dashed.curves(&places, 0.3, 1.0, 6);
        assert_eq!(started.paths, 6);
        assert!(close(started.points[per_dash + tip], Point::new(30.0, 2.4)));
        assert!(
            started.points[2 * per_dash..]
                .iter()
                .all(|point| close(*point, Point::new(30.0, 0.0)))
        );
    }
}
