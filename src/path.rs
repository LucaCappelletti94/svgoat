//! SVG path data as absolute lines and cubic Béziers, its arcs turned into cubics with `libm`, so
//! a drawing has one outline on every target and in every build.

use core::f64::consts::{FRAC_PI_2, TAU};

use svgtypes::PathSegment;

use crate::geom::Point;

/// One piece of a path in absolute coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Segment {
    /// Starts a subpath at the point.
    Move(Point),
    /// A straight line to the point.
    Line(Point),
    /// A cubic Bézier through two control points to the last point.
    Cubic(Point, Point, Point),
    /// Closes the subpath back to where it started.
    Close,
}

/// Greatest distance in drawing units by which the cubics drawing an arc may leave it.
const ARC_TOLERANCE: f64 = 0.1;

/// An elliptical arc held by its centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Arc {
    center: Point,
    radii: (f64, f64),
    rotation: f64,
    start: f64,
    sweep: f64,
}

impl Arc {
    /// The arc SVG `A` draws from `from` to `to` on radii `radii` turned by `rotation` degrees,
    /// none when it draws a straight line.
    pub(crate) fn new(
        from: Point,
        to: Point,
        radii: (f64, f64),
        rotation: f64,
        large: bool,
        sweep: bool,
    ) -> Option<Self> {
        if radii.0.abs() <= 1e-5 || radii.1.abs() <= 1e-5 || from == to {
            return None;
        }
        let (mut horizontal, mut vertical) = (radii.0.abs(), radii.1.abs());
        let rotation = rotation.to_radians() % TAU;
        let (sin, cos) = libm::sincos(rotation);
        let (half_x, half_y) = ((from.x - to.x) * 0.5, (from.y - to.y) * 0.5);
        let turned = Point::new(cos * half_x + sin * half_y, -sin * half_x + cos * half_y);
        let reach = turned.x * turned.x / (horizontal * horizontal)
            + turned.y * turned.y / (vertical * vertical);
        if reach > 1.0 {
            horizontal *= reach.sqrt();
            vertical *= reach.sqrt();
        }
        let (across, down) = (horizontal * turned.y, vertical * turned.x);
        let spread = across * across + down * down;
        let side = if large == sweep { -1.0 } else { 1.0 };
        let product = horizontal * vertical;
        let lever = side * ((product * product - spread) / spread).abs().sqrt();
        let (centre_x, centre_y) = (lever * across / vertical, -lever * down / horizontal);
        let start = libm::atan2(
            (turned.y - centre_y) / vertical,
            (turned.x - centre_x) / horizontal,
        );
        let end = libm::atan2(
            (-turned.y - centre_y) / vertical,
            (-turned.x - centre_x) / horizontal,
        );
        let mut swept = (end - start) % TAU;
        if sweep && swept < 0.0 {
            swept += TAU;
        } else if !sweep && swept > 0.0 {
            swept -= TAU;
        }
        Some(Self {
            center: Point::new(
                cos * centre_x - sin * centre_y + f64::midpoint(from.x, to.x),
                sin * centre_x + cos * centre_y + f64::midpoint(from.y, to.y),
            ),
            radii: (horizontal, vertical),
            rotation,
            start,
            sweep: swept,
        })
    }

    /// Cubics the arc is drawn with, as many as keep each within [`ARC_TOLERANCE`] of it.
    pub(crate) fn pieces(&self) -> f64 {
        let per_turn = libm::fmaximum_num(
            libm::pow(
                1.1163 * libm::fmaximum_num(self.radii.0, self.radii.1) / ARC_TOLERANCE,
                1.0 / 6.0,
            ),
            3.999_999,
        );
        (per_turn * self.sweep.abs() / TAU).ceil()
    }

    /// Offset from the centre of the point at `angle` on the ellipse.
    fn at(&self, angle: f64) -> Point {
        let (sin, cos) = libm::sincos(angle);
        let (across, down) = (self.radii.0 * cos, self.radii.1 * sin);
        let (turn_sin, turn_cos) = libm::sincos(self.rotation);
        Point::new(
            turn_cos * across - turn_sin * down,
            turn_sin * across + turn_cos * down,
        )
    }

    /// The cubics drawing the arc.
    fn cubics(self) -> Cubics {
        let count = self.pieces();
        let step = self.sweep / count;
        Cubics {
            arc: self,
            arm: 4.0 / 3.0 * libm::tan((0.25 * step).abs()) * self.sweep.signum(),
            step,
            left: count,
            angle: self.start,
            from: self.at(self.start),
        }
    }
}

/// The cubics drawing an arc, one at a time.
struct Cubics {
    arc: Arc,
    arm: f64,
    step: f64,
    left: f64,
    angle: f64,
    from: Point,
}

impl Iterator for Cubics {
    type Item = Segment;

    fn next(&mut self) -> Option<Segment> {
        if self.left < 1.0 {
            return None;
        }
        self.left -= 1.0;
        let next = self.angle + self.step;
        let to = self.arc.at(next);
        let leaving = self.arc.at(self.angle + FRAC_PI_2);
        let arriving = self.arc.at(next + FRAC_PI_2);
        let centre = self.arc.center;
        let segment = Segment::Cubic(
            Point::new(
                centre.x + self.from.x + self.arm * leaving.x,
                centre.y + self.from.y + self.arm * leaving.y,
            ),
            Point::new(
                centre.x + to.x - self.arm * arriving.x,
                centre.y + to.y - self.arm * arriving.y,
            ),
            Point::new(centre.x + to.x, centre.y + to.y),
        );
        self.angle = next;
        self.from = to;
        Some(segment)
    }
}

/// What one command of path data draws.
enum Drawn {
    Segment(Segment),
    Arc(Arc),
}

/// The control point a following `S` or `T` reflects.
#[derive(Clone, Copy)]
enum Reflected {
    None,
    Cubic(Point),
    Quadratic(Point),
}

/// Commands of path data in absolute coordinates, stopping at the first error.
struct Commands<'a> {
    parser: svgtypes::PathParser<'a>,
    current: Point,
    start: Point,
    closed: bool,
    reflected: Reflected,
    pending: Option<Drawn>,
}

impl<'a> Commands<'a> {
    fn new(data: &'a str) -> Self {
        Self {
            parser: svgtypes::PathParser::from(data),
            current: Point::default(),
            start: Point::default(),
            closed: false,
            reflected: Reflected::None,
            pending: None,
        }
    }

    /// The command `segment` draws from the current point, leaving the current point at its end.
    fn absolute(&mut self, segment: PathSegment) -> Option<Drawn> {
        let place = |abs: bool, x: f64, y: f64, current: Point| {
            if abs {
                Point::new(x, y)
            } else {
                Point::new(current.x + x, current.y + y)
            }
        };
        let current = self.current;
        let (segment, reflected) = match segment {
            PathSegment::MoveTo { abs, x, y } => {
                let to = place(abs, x, y, current);
                self.start = to;
                (Segment::Move(to), Reflected::None)
            }
            PathSegment::LineTo { abs, x, y } => {
                (Segment::Line(place(abs, x, y, current)), Reflected::None)
            }
            PathSegment::HorizontalLineTo { abs, x } => {
                let x = if abs { x } else { current.x + x };
                (Segment::Line(Point::new(x, current.y)), Reflected::None)
            }
            PathSegment::VerticalLineTo { abs, y } => {
                let y = if abs { y } else { current.y + y };
                (Segment::Line(Point::new(current.x, y)), Reflected::None)
            }
            PathSegment::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let second = place(abs, x2, y2, current);
                let segment = Segment::Cubic(
                    place(abs, x1, y1, current),
                    second,
                    place(abs, x, y, current),
                );
                (segment, Reflected::Cubic(second))
            }
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                let first = match self.reflected {
                    Reflected::Cubic(control) => reflection(control, current),
                    _ => current,
                };
                let second = place(abs, x2, y2, current);
                let segment = Segment::Cubic(first, second, place(abs, x, y, current));
                (segment, Reflected::Cubic(second))
            }
            PathSegment::Quadratic { abs, x1, y1, x, y } => {
                let control = place(abs, x1, y1, current);
                let segment = raised(current, control, place(abs, x, y, current));
                (segment, Reflected::Quadratic(control))
            }
            PathSegment::SmoothQuadratic { abs, x, y } => {
                let control = match self.reflected {
                    Reflected::Quadratic(control) => reflection(control, current),
                    _ => current,
                };
                let segment = raised(current, control, place(abs, x, y, current));
                (segment, Reflected::Quadratic(control))
            }
            PathSegment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                let to = place(abs, x, y, current);
                let drawn = Arc::new(current, to, (rx, ry), x_axis_rotation, large_arc, sweep)
                    .map_or(Drawn::Segment(Segment::Line(to)), Drawn::Arc);
                self.current = to;
                self.closed = false;
                self.reflected = Reflected::None;
                return Some(drawn);
            }
            PathSegment::ClosePath { .. } => {
                if self.closed {
                    return None;
                }
                (Segment::Close, Reflected::None)
            }
        };
        self.reflected = reflected;
        self.closed = segment == Segment::Close;
        self.current = match segment {
            Segment::Move(to) | Segment::Line(to) | Segment::Cubic(_, _, to) => to,
            Segment::Close => self.start,
        };
        Some(Drawn::Segment(segment))
    }
}

impl Iterator for Commands<'_> {
    type Item = Drawn;

    fn next(&mut self) -> Option<Drawn> {
        if let Some(pending) = self.pending.take() {
            return Some(pending);
        }
        loop {
            let segment = self.parser.next()?.ok()?;
            let reopens = self.closed
                && !matches!(
                    segment,
                    PathSegment::MoveTo { .. } | PathSegment::ClosePath { .. }
                );
            let Some(drawn) = self.absolute(segment) else {
                continue;
            };
            if reopens {
                self.pending = Some(drawn);
                return Some(Drawn::Segment(Segment::Move(self.start)));
            }
            return Some(drawn);
        }
    }
}

/// `control` reflected through `about`.
fn reflection(control: Point, about: Point) -> Point {
    Point::new(about.x * 2.0 - control.x, about.y * 2.0 - control.y)
}

/// The quadratic from `start` through `control` to `end`, drawn as the cubic it equals.
fn raised(start: Point, control: Point, end: Point) -> Segment {
    Segment::Cubic(
        Point::new(
            start.x + (control.x - start.x) * 2.0 / 3.0,
            start.y + (control.y - start.y) * 2.0 / 3.0,
        ),
        Point::new(
            end.x + (control.x - end.x) * 2.0 / 3.0,
            end.y + (control.y - end.y) * 2.0 / 3.0,
        ),
        end,
    )
}

/// The segments SVG path data `data` draws, up to its first error.
pub(crate) fn segments(data: &str) -> impl Iterator<Item = Segment> + '_ {
    let mut arc: Option<Cubics> = None;
    let mut commands = Commands::new(data);
    core::iter::from_fn(move || {
        loop {
            if let Some(segment) = arc.as_mut().and_then(Iterator::next) {
                return Some(segment);
            }
            arc = None;
            match commands.next()? {
                Drawn::Segment(segment) => return Some(segment),
                Drawn::Arc(drawn) => arc = Some(drawn.cubics()),
            }
        }
    })
}

/// The arcs SVG path data `data` draws, up to its first error.
pub(crate) fn arcs(data: &str) -> impl Iterator<Item = Arc> + '_ {
    Commands::new(data).filter_map(|drawn| match drawn {
        Drawn::Arc(arc) => Some(arc),
        Drawn::Segment(_) => None,
    })
}

/// The outline SVG draws for a `rect` at `corner` of `size`, its corners rounded on `radii`.
pub(crate) fn rectangle(corner: Point, size: (f64, f64), radii: (f64, f64)) -> Vec<Segment> {
    let (left, top) = (corner.x, corner.y);
    let (right, bottom) = (left + size.0, top + size.1);
    if radii.0 <= 0.0 || radii.1 <= 0.0 {
        return vec![
            Segment::Move(Point::new(left, top)),
            Segment::Line(Point::new(right, top)),
            Segment::Line(Point::new(right, bottom)),
            Segment::Line(Point::new(left, bottom)),
            Segment::Close,
        ];
    }
    let (across, down) = radii;
    let sides = [
        (
            Point::new(right - across, top),
            Point::new(right, top + down),
        ),
        (
            Point::new(right, bottom - down),
            Point::new(right - across, bottom),
        ),
        (
            Point::new(left + across, bottom),
            Point::new(left, bottom - down),
        ),
        (Point::new(left, top + down), Point::new(left + across, top)),
    ];
    let mut segments = vec![Segment::Move(Point::new(left + across, top))];
    for (from, to) in sides {
        segments.push(Segment::Line(from));
        match Arc::new(from, to, radii, 0.0, false, true) {
            Some(arc) => segments.extend(arc.cubics()),
            None => segments.push(Segment::Line(to)),
        }
    }
    segments.push(Segment::Close);
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(data: &str) -> Vec<Segment> {
        segments(data).collect()
    }

    fn end(segment: Segment) -> Option<Point> {
        match segment {
            Segment::Move(to) | Segment::Line(to) | Segment::Cubic(_, _, to) => Some(to),
            Segment::Close => None,
        }
    }

    #[test]
    fn relative_and_shorthand_commands_draw_absolute_segments() {
        assert_eq!(
            all("m1 2 h3 v4 l-1 1 z l1 0"),
            [
                Segment::Move(Point::new(1.0, 2.0)),
                Segment::Line(Point::new(4.0, 2.0)),
                Segment::Line(Point::new(4.0, 6.0)),
                Segment::Line(Point::new(3.0, 7.0)),
                Segment::Close,
                Segment::Move(Point::new(1.0, 2.0)),
                Segment::Line(Point::new(2.0, 2.0)),
            ]
        );
    }

    #[test]
    fn repeated_closes_close_once() {
        assert_eq!(
            all("M0 0L1 0ZZ"),
            [
                Segment::Move(Point::new(0.0, 0.0)),
                Segment::Line(Point::new(1.0, 0.0)),
                Segment::Close,
            ]
        );
    }

    #[test]
    fn smooth_curves_reflect_the_control_of_the_curve_before_only() {
        assert_eq!(
            all("M0 0C0 1 2 1 2 0S4 -1 4 0L5 0S6 1 6 0"),
            [
                Segment::Move(Point::new(0.0, 0.0)),
                Segment::Cubic(
                    Point::new(0.0, 1.0),
                    Point::new(2.0, 1.0),
                    Point::new(2.0, 0.0)
                ),
                Segment::Cubic(
                    Point::new(2.0, -1.0),
                    Point::new(4.0, -1.0),
                    Point::new(4.0, 0.0)
                ),
                Segment::Line(Point::new(5.0, 0.0)),
                Segment::Cubic(
                    Point::new(5.0, 0.0),
                    Point::new(6.0, 1.0),
                    Point::new(6.0, 0.0)
                ),
            ]
        );
    }

    #[test]
    fn smooth_quadratics_chain_their_reflected_controls() {
        let drawn = all("M0 0Q1 3 3 0T6 0T9 0");
        let raised = |start: Point, control: Point, to: Point| raised(start, control, to);
        assert_eq!(
            drawn,
            [
                Segment::Move(Point::new(0.0, 0.0)),
                raised(
                    Point::new(0.0, 0.0),
                    Point::new(1.0, 3.0),
                    Point::new(3.0, 0.0)
                ),
                raised(
                    Point::new(3.0, 0.0),
                    Point::new(5.0, -3.0),
                    Point::new(6.0, 0.0)
                ),
                raised(
                    Point::new(6.0, 0.0),
                    Point::new(7.0, 3.0),
                    Point::new(9.0, 0.0)
                ),
            ]
        );
    }

    #[test]
    fn data_is_drawn_up_to_its_first_error() {
        assert_eq!(
            all("M0 0L1 1L2 x L3 3"),
            [
                Segment::Move(Point::new(0.0, 0.0)),
                Segment::Line(Point::new(1.0, 1.0)),
            ]
        );
    }

    #[test]
    fn a_half_turn_arc_ends_where_it_is_aimed_and_stays_on_its_circle() {
        let drawn = all("M0 0A5 5 0 0 1 10 0");
        assert_eq!(drawn.len(), 3);
        let last = end(drawn[2]).unwrap();
        assert!(
            (last.x - 10.0).abs() < 1e-12 && last.y.abs() < 1e-12,
            "{last:?}"
        );
        let middle = end(drawn[1]).unwrap();
        assert!(
            (middle.x - 5.0).abs() < 1e-12 && (middle.y + 5.0).abs() < 1e-12,
            "{middle:?}"
        );
    }

    #[test]
    fn an_arc_on_radii_too_short_grows_them_to_reach_its_end() {
        let drawn = all("M0 0A1 1 0 0 0 10 0");
        let middle = end(drawn[drawn.len() / 2]).unwrap();
        assert!(
            libm::hypot(middle.x - 5.0, middle.y) - 5.0 < 1e-9,
            "{drawn:?}"
        );
        let last = end(*drawn.last().unwrap()).unwrap();
        assert!((last.x - 10.0).abs() < 1e-12 && last.y.abs() < 1e-12);
    }

    #[test]
    fn an_arc_without_radius_or_length_draws_a_line() {
        assert_eq!(
            all("M0 0A0 5 0 0 1 10 0A5 5 0 0 1 10 0"),
            [
                Segment::Move(Point::new(0.0, 0.0)),
                Segment::Line(Point::new(10.0, 0.0)),
                Segment::Line(Point::new(10.0, 0.0)),
            ]
        );
    }

    #[test]
    fn wide_arcs_take_more_cubics_than_narrow_ones() {
        let narrow = arcs("M0 0A5 5 0 0 1 10 0").next().unwrap();
        let wide = arcs("M0 0A5000 5000 0 0 1 10000 0").next().unwrap();
        assert_eq!(narrow.pieces(), 2.0);
        assert!(wide.pieces() > 2.0);
        let cubics = all("M0 0A5000 5000 0 0 1 10000 0").len() - 1;
        assert_eq!(f64::from(u32::try_from(cubics).unwrap()), wide.pieces());
    }

    #[test]
    fn a_rounded_rectangle_runs_through_the_ends_of_its_corners() {
        let drawn = rectangle(Point::new(0.0, 0.0), (80.0, 40.0), (20.0, 10.0));
        let ends: Vec<Point> = drawn.iter().filter_map(|segment| end(*segment)).collect();
        for corner in [
            Point::new(20.0, 0.0),
            Point::new(60.0, 0.0),
            Point::new(80.0, 10.0),
            Point::new(80.0, 30.0),
            Point::new(0.0, 10.0),
        ] {
            assert!(
                ends.iter().any(|point| point.distance(corner) < 1e-12),
                "{corner:?} {ends:?}"
            );
        }
        assert_eq!(drawn.last(), Some(&Segment::Close));
    }

    #[test]
    fn corners_too_small_to_bend_are_drawn_straight() {
        let drawn = rectangle(Point::new(0.0, 0.0), (8.0, 4.0), (1e-6, 1e-6));
        assert!(
            drawn
                .iter()
                .all(|segment| !matches!(segment, Segment::Cubic(..))),
            "{drawn:?}"
        );
        assert_eq!(drawn.len(), 10);
    }
}
