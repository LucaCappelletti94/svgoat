//! What a body that follows its keys paints, to tell where another such body passes through it.

use std::rc::Rc;

use super::rig::{Spine, inside, near};
use super::world::{Placing, turned};
use crate::geom::{Affine, Point, minus, plus};

/// What one shape of a drawing paints, in asset units.
#[derive(Debug)]
pub(crate) struct Paint {
    /// Its runs, each closing when it says so.
    runs: Vec<(Vec<Point>, bool)>,
    /// Whether it paints what its runs enclose by the even-odd rule.
    filled: bool,
    /// Half the width its stroke paints along its runs.
    half: f64,
}

impl Paint {
    pub(crate) fn new(runs: Vec<(Vec<Point>, bool)>, filled: bool, half: f64) -> Self {
        Self { runs, filled, half }
    }

    /// Its runs, each closing when it says so.
    pub(crate) fn runs(&self) -> &[(Vec<Point>, bool)] {
        &self.runs
    }

    /// Whether it paints `point`.
    pub(crate) fn covers(&self, point: Point) -> bool {
        (self.filled && inside(self.runs.iter().map(|(run, _)| run.as_slice()), point))
            || (self.half > 0.0 && near(&self.runs, point, self.half))
    }

    /// Whether it paints every point within `depth` of `point`.
    pub(crate) fn covers_deep(&self, point: Point, depth: f64) -> bool {
        (self.filled
            && inside(self.runs.iter().map(|(run, _)| run.as_slice()), point)
            && !near(&self.runs, point, depth))
            || (self.half > depth && near(&self.runs, point, self.half - depth))
    }
}

/// Which of the points a shape paints a body carries.
#[derive(Debug, Clone)]
pub(crate) enum Share {
    /// Every one.
    All,
    /// Those the segment of this index of the spine draws.
    Segment(Rc<Spine>, usize),
}

impl Share {
    fn carries(&self, point: Point) -> bool {
        match self {
            Self::All => true,
            Self::Segment(spine, segment) => spine.segment(spine.arc(point)) == *segment,
        }
    }
}

/// What a body paints.
#[derive(Debug, Clone)]
pub(crate) struct Solid {
    /// Scene units as the drawing is placed to asset units.
    unplaced: Affine,
    /// Shapes it paints some of, with the share of each it carries.
    shapes: Vec<(Rc<Paint>, Share)>,
    /// Convex outline in asset units of the piece of the drawing it shows, the whole drawing
    /// when absent.
    piece: Option<Rc<[Point]>>,
    /// Insides of containers in asset units, where it paints nothing.
    hollows: Vec<Vec<Point>>,
    /// Points it paints at least a sample depth inside its outline, as offsets from its centre
    /// of mass as drawn, so a body it only touches paints none of them.
    samples: Vec<Point>,
    /// Distance in scene units from its centre of mass beyond which it paints nothing.
    reach: f64,
}

impl Solid {
    /// What a body drawn with its centre of mass at `drawn` paints of `shapes`, the drawing
    /// placed by `placement` and cut to `piece`, sampled at `samples` in scene units. Absent
    /// when the placement flattens the drawing.
    pub(crate) fn new(
        placement: Affine,
        drawn: Point,
        shapes: Vec<(Rc<Paint>, Share)>,
        piece: Option<Rc<[Point]>>,
        samples: Vec<Point>,
    ) -> Option<Self> {
        let unplaced = placement.inverse()?;
        let stretch = placement.stretch();
        let reach = shapes
            .iter()
            .map(|(paint, _)| {
                paint
                    .runs
                    .iter()
                    .flat_map(|(run, _)| run)
                    .map(|point| placement.apply(*point).distance(drawn))
                    .fold(0.0, libm::fmaximum_num)
                    + paint.half * stretch
            })
            .fold(0.0, libm::fmaximum_num);
        Some(Self {
            unplaced,
            shapes,
            piece,
            hollows: Vec::new(),
            samples: samples
                .into_iter()
                .map(|point| minus(point, drawn))
                .collect(),
            reach,
        })
    }

    /// Asset point of the offset `offset` from the centre of mass of a body drawn with it at
    /// `drawn`.
    fn asset(&self, drawn: Point, offset: Point) -> Point {
        self.unplaced.apply(plus(drawn, offset))
    }

    /// Paints nothing in `hollow`, in asset units, for a body drawn with its centre of mass at
    /// `drawn`.
    pub(crate) fn hollow(&mut self, drawn: Point, hollow: Vec<Point>) {
        let samples = std::mem::take(&mut self.samples);
        self.samples = samples
            .into_iter()
            .filter(|offset| !inside([hollow.as_slice()], self.asset(drawn, *offset)))
            .collect();
        self.hollows.push(hollow);
    }

    /// Whether a body drawn with its centre of mass at `drawn` and lying at `placing` paints
    /// `point`.
    fn paints(&self, drawn: Point, placing: Placing, point: Point) -> bool {
        let at = self.asset(
            drawn,
            turned(minus(point, placing.position), -placing.angle),
        );
        self.piece
            .as_ref()
            .is_none_or(|piece| inside([&piece[..]], at))
            && !self
                .hollows
                .iter()
                .any(|hollow| inside([hollow.as_slice()], at))
            && self
                .shapes
                .iter()
                .any(|(paint, share)| share.carries(at) && paint.covers(at))
    }

    /// Whether this solid, of a body drawn with its centre of mass at `drawn` lying at
    /// `placing`, and `other`, of one drawn at `other_drawn` lying at `other_placing`, paint
    /// some point alike past the depth of their samples.
    pub(crate) fn passes_through(
        &self,
        (drawn, placing): (Point, Placing),
        other: &Self,
        (other_drawn, other_placing): (Point, Placing),
    ) -> bool {
        if placing.position.distance(other_placing.position) > self.reach + other.reach {
            return false;
        }
        let into = |sampled: &Self, from: Placing, solid: &Self, drawn: Point, to: Placing| {
            sampled.samples.iter().any(|offset| {
                let point = from.apply(*offset);
                point.distance(to.position) <= solid.reach && solid.paints(drawn, to, point)
            })
        };
        into(self, placing, other, other_drawn, other_placing)
            || into(other, other_placing, self, drawn, placing)
    }
}
