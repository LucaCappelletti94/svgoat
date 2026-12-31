//! A drawing made as if its author had drawn it at another size.

use std::sync::Arc;

use super::{Asset, AssetInfo, PaintedHull, Part, SvgAsset, divide_strokes, mark_on};
use crate::geom::{Affine, Point, Rect};
use crate::light::Lamp;
use crate::time::fmt_num;
use crate::xml::Element;

/// What becomes of the stroke widths of a drawing made at another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Widths {
    /// They stay as wide as drawn.
    Kept,
    /// They grow and shrink with the drawing.
    Sized,
}

/// `asset` drawn `ratio` times as large about the origin of its units, everything it states in
/// asset units being so too.
pub(crate) fn sized(asset: &dyn Asset, ratio: f64, widths: Widths) -> SvgAsset {
    let resize = Resize {
        ratio,
        affine: Affine::scale(ratio, ratio),
        widths,
    };
    let mut drawing = asset.render();
    if widths == Widths::Kept {
        divide_strokes(&mut drawing, ratio);
    }
    let own = drawing.remove("transform").unwrap_or_default();
    drawing.set("transform", format!("scale({ratio}) {own}").trim_end());
    let root = Element::new("g").child(drawing);
    SvgAsset {
        info: resize.info(asset.info()),
        root,
    }
}

/// How a drawing is made at another size.
struct Resize {
    ratio: f64,
    /// The drawn units to the units of the drawing at its new size.
    affine: Affine,
    widths: Widths,
}

impl Resize {
    fn point(&self, point: Point) -> Point {
        self.affine.apply(point)
    }

    fn points(&self, points: &[Point]) -> Vec<Point> {
        points.iter().map(|&point| self.point(point)).collect()
    }

    fn rect(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.x * self.ratio,
            rect.y * self.ratio,
            rect.width * self.ratio,
            rect.height * self.ratio,
        )
    }

    fn info(&self, info: &AssetInfo) -> AssetInfo {
        let painted_hulls = self.hulls(&info.painted_hulls);
        AssetInfo {
            view_box: self.rect(info.view_box),
            origin: self.point(info.origin),
            pivot: self.point(info.pivot),
            parts: info.parts.iter().map(|part| self.part(part)).collect(),
            anchors: info
                .anchors
                .iter()
                .map(|(name, &at)| (name.clone(), self.point(at)))
                .collect(),
            inside: info.inside.as_ref().map(|shape| self.inside(shape)),
            spine: info.spine.as_deref().map(|spine| self.points(spine)),
            marks: info
                .marks
                .iter()
                .filter_map(|mark| mark_on(mark.sized(self.ratio, self.widths), &painted_hulls))
                .collect(),
            lamps: info
                .lamps
                .iter()
                .map(|lamp| Lamp {
                    at: self.point(lamp.at),
                    ..lamp.clone()
                })
                .collect(),
            painted_hulls,
            ..info.clone()
        }
    }

    fn part(&self, part: &Part) -> Part {
        Part {
            bounds: self.rect(part.bounds),
            pivot: self.point(part.pivot),
            spine: part.spine.as_deref().map(|spine| self.points(spine)),
            frame: self.affine.then(&part.frame),
            ..part.clone()
        }
    }

    fn hulls(&self, hulls: &[PaintedHull]) -> Vec<PaintedHull> {
        hulls.iter().map(|hull| self.hull(hull)).collect()
    }

    fn hull(&self, hull: &PaintedHull) -> PaintedHull {
        let kept = self.widths == Widths::Kept;
        let points = match hull.stroke_origin.filter(|_| kept) {
            // Such points lie off their origin by what the stroke paints alone.
            Some(origin) => {
                let at = self.point(origin);
                hull.points
                    .iter()
                    .map(|point| Point::new(at.x + point.x - origin.x, at.y + point.y - origin.y))
                    .collect()
            }
            None => self.points(&hull.points),
        };
        PaintedHull {
            part: hull.part.clone(),
            points,
            stroke: if kept {
                hull.stroke
            } else {
                hull.stroke.mapped(self.affine)
            },
            stroke_origin: hull.stroke_origin.map(|origin| self.point(origin)),
            clips: hull
                .clips
                .iter()
                .map(|clip| Arc::from(self.hulls(clip)))
                .collect(),
        }
    }

    fn inside(&self, shape: &Element) -> Element {
        let own = shape
            .get("transform")
            .and_then(Affine::parse)
            .unwrap_or_default();
        let sized = self.affine.then(&own).matrix().map(fmt_num).join(" ");
        shape.clone().with("transform", format!("matrix({sized})"))
    }
}
