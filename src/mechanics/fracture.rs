//! Pieces a struck body breaks into: the cells around seeds scattered from where it was struck,
//! as many as the energy of the blow pays the cracks between them for, and the cracks that cut a
//! piece too small to halve into grains.

use core::f64::consts::TAU;

use crate::geom::{Point, convex_hull};
use crate::mechanics::Fracture;
use crate::mechanics::rig::real;
use crate::mechanics::world::{area, clipped, intersection};

/// Uniform draws from `[0, 1)`, the same for the same seed.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> f64 {
        let mixed = splitmix64(&mut self.0);
        f64::from_bits(0x3ff0_0000_0000_0000 | (mixed >> 12)) - 1.0
    }
}

/// Advances a seed and mixes its bits with `SplitMix64`.
pub(crate) fn splitmix64(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *seed;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// Seed of the draws that break the body of instance `name`.
pub(crate) fn seed(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The pieces a blow breaks a body into.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Break {
    /// Convex outline of each piece that paints anything, in the units of the hulls broken.
    pub(crate) cells: Vec<Vec<Point>>,
    /// Energy the cracks between the pieces take.
    pub(crate) consumed: f64,
}

/// Length around `polygon`.
fn perimeter(polygon: &[Point]) -> f64 {
    (0..polygon.len())
        .map(|index| polygon[index].distance(polygon[(index + 1) % polygon.len()]))
        .sum()
}

/// Area the convex `hulls` paint, each counted whole.
pub(crate) fn painted(hulls: &[Vec<Point>]) -> f64 {
    hulls.iter().map(|hull| area(hull)).sum()
}

/// Area the convex `hulls` paint within the convex `cell`, each counted whole.
pub(crate) fn painted_within(hulls: &[Vec<Point>], cell: &[Point]) -> f64 {
    hulls
        .iter()
        .map(|hull| area(&intersection(hull, cell)))
        .sum()
}

/// Energy the cracks take that cut a body painting the convex `hulls` into discs of `radii`, half
/// of how far the rims of the discs run beyond the rim of the convex outline of the hulls, at
/// `toughness` per scene unit.
pub(crate) fn ground(
    hulls: &[Vec<Point>],
    radii: impl IntoIterator<Item = f64>,
    toughness: f64,
) -> f64 {
    let mut outline: Vec<Point> = hulls.iter().flatten().copied().collect();
    convex_hull(&mut outline);
    let rims: f64 = radii.into_iter().map(|radius| TAU * radius).sum();
    toughness * libm::fmaximum_num((rims - perimeter(&outline)) / 2.0, 0.0)
}

/// The cell of `outline` nearer `seeds[own]` than any other seed.
fn cell(seeds: &[Point], own: usize, outline: &[Point]) -> Vec<Point> {
    let centre = seeds[own];
    let mut kept = outline.to_vec();
    for (other, seed) in seeds.iter().enumerate() {
        clip_cell(&mut kept, centre, *seed, other == own);
    }
    kept
}

/// Clips a cell against the next seed in seed order.
fn clip_cell(kept: &mut Vec<Point>, centre: Point, seed: Point, own: bool) {
    let normal = Point::new(centre.x - seed.x, centre.y - seed.y);
    if own || libm::hypot(normal.x, normal.y) < 1e-12 || kept.len() < 3 {
        return;
    }
    let middle = Point::new(
        f64::midpoint(centre.x, seed.x),
        f64::midpoint(centre.y, seed.y),
    );
    *kept = clipped(kept, middle, normal);
}

/// How a body painting the convex `hulls` breaks under a blow of `energy` struck at `impact`,
/// its seeds drawn from `seed`, absent when the energy cannot pay for the crack that halves it
/// into two pieces each painting at least `smallest` squared.
///
/// The first seed lies at `impact` and the others are drawn over the convex outline of the hulls,
/// each pulled towards `impact` so the pieces there come out smallest. Seeds are added while the
/// cracks between their cells cost no more than `energy` and every piece paints at least the
/// least a piece paints.
pub(crate) fn split(
    hulls: &[Vec<Point>],
    impact: Point,
    energy: f64,
    fracture: &Fracture,
    seed: u64,
) -> Option<Break> {
    let mut outline: Vec<Point> = hulls.iter().flatten().copied().collect();
    convex_hull(&mut outline);
    if outline.len() < 3 {
        return None;
    }
    let painted = |cell: &[Point]| painted_within(hulls, cell);
    let total = painted(&outline);
    let (toughness, smallest) = fracture
        .settled()
        .expect("a checked fracture states its settings");
    let least = smallest * smallest;
    let reach = libm::fmaximum_num(
        outline
            .iter()
            .map(|corner| corner.distance(impact))
            .fold(0.0, libm::fmaximum_num),
        1e-12,
    );
    let fan: Vec<[Point; 3]> = (1..outline.len() - 1)
        .map(|index| [outline[0], outline[index], outline[index + 1]])
        .collect();
    let reached: Vec<f64> = fan
        .iter()
        .scan(0.0, |sum, triangle| {
            *sum += area(triangle);
            Some(*sum)
        })
        .collect();
    let spread = reached[reached.len() - 1];
    let mut draws = Draws(seed);
    let mut scattered = || {
        let reaching = spread * draws.next();
        let [first, second, third] = fan[reached
            .partition_point(|&sum| sum <= reaching)
            .min(fan.len() - 1)];
        let (along, across) = (draws.next().sqrt(), draws.next());
        let candidate = Point::new(
            first.x + along * (second.x - first.x + across * (third.x - second.x)),
            first.y + along * (second.y - first.y + across * (third.y - second.y)),
        );
        let pull = (candidate.distance(impact) / reach).sqrt();
        Point::new(
            impact.x + (candidate.x - impact.x) * pull,
            impact.y + (candidate.y - impact.y) * pull,
        )
    };
    let mut seeds = vec![impact];
    let mut cached = vec![outline.clone()];
    let mut best = None;
    while total >= least * real(seeds.len() + 1) {
        let next = scattered();
        for (kept, &centre) in cached.iter_mut().zip(&seeds) {
            clip_cell(kept, centre, next, false);
        }
        seeds.push(next);
        cached.push(cell(&seeds, seeds.len() - 1, &outline));
        let cells = cached.iter().filter(|cell| cell.len() >= 3);
        let crack =
            (cells.clone().map(|cell| perimeter(cell)).sum::<f64>() - perimeter(&outline)) / 2.0;
        let consumed = toughness * crack;
        let shown: Vec<(&[Point], f64)> = cells
            .map(|cell| {
                let paint = painted(cell);
                (cell.as_slice(), paint)
            })
            .filter(|(_, paint)| *paint > total * 1e-9)
            .collect();
        if consumed > energy || shown.iter().any(|(_, paint)| *paint < least) {
            break;
        }
        if shown.len() < 2 {
            continue;
        }
        best = Some(Break {
            cells: shown.into_iter().map(|(cell, _)| cell.to_vec()).collect(),
            consumed,
        });
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_cells_keep_rebuilt_corner_bits() {
        let outline = [
            Point::new(-7.3, -2.1),
            Point::new(31.7, -2.1),
            Point::new(31.7, 23.9),
            Point::new(-7.3, 23.9),
        ];
        let seeds = [
            Point::new(0.1, 0.3),
            Point::new(17.3, 4.7),
            Point::new(17.3, 4.7),
            Point::new(-2.9, 21.3),
            Point::new(50.7, 21.3),
        ];
        let mut cells = vec![outline.to_vec()];
        for added in 1..seeds.len() {
            for (own, kept) in cells.iter_mut().enumerate() {
                clip_cell(kept, seeds[own], seeds[added], false);
            }
            cells.push(cell(&seeds[..=added], added, &outline));
            for (own, kept) in cells.iter().enumerate() {
                let rebuilt = cell(&seeds[..=added], own, &outline);
                let bits = |points: &[Point]| {
                    points
                        .iter()
                        .map(|point| (point.x.to_bits(), point.y.to_bits()))
                        .collect::<Vec<_>>()
                };
                assert_eq!(bits(kept), bits(&rebuilt));
            }
        }
    }

    fn chip() -> Vec<Vec<Point>> {
        vec![
            [(0.0, 0.0), (40.0, 0.0), (40.0, 6.0), (0.0, 6.0)]
                .map(|(x, y)| Point::new(x, y))
                .to_vec(),
        ]
    }

    #[test]
    fn the_pieces_paint_what_the_body_paints() {
        let broken = split(
            &chip(),
            Point::new(20.0, 0.0),
            1e6,
            &Fracture::new(10.0, 1.5),
            seed("chip"),
        )
        .expect("The blow breaks the chip.");
        assert!(broken.cells.len() > 2, "{}", broken.cells.len());
        let painted: f64 = broken.cells.iter().map(|cell| area(cell)).sum();
        assert!((painted - 240.0).abs() < 1e-6, "{painted}");
    }

    #[test]
    fn a_harder_blow_makes_more_pieces_and_spends_more() {
        let pieces = |energy: f64| {
            split(
                &chip(),
                Point::new(20.0, 0.0),
                energy,
                &Fracture::new(10.0, 1.0),
                seed("chip"),
            )
            .expect("The blow breaks the chip.")
        };
        let (soft, hard) = (pieces(200.0), pieces(2000.0));
        assert!(soft.cells.len() < hard.cells.len());
        assert!(soft.consumed <= 200.0 && hard.consumed <= 2000.0);
        assert!(soft.consumed < hard.consumed);
    }

    #[test]
    fn a_blow_short_of_one_crack_breaks_nothing() {
        let crack = 6.0 * 10.0;
        let broken = split(
            &chip(),
            Point::new(20.0, 0.0),
            crack * 0.5,
            &Fracture::new(10.0, 1.0),
            seed("chip"),
        );
        assert_eq!(broken, None);
    }

    #[test]
    fn a_body_painting_less_than_two_smallest_pieces_never_breaks() {
        let broken = split(
            &chip(),
            Point::new(20.0, 0.0),
            f64::MAX,
            &Fracture::new(10.0, 11.0),
            seed("chip"),
        );
        assert_eq!(broken, None);
    }

    #[test]
    fn a_body_painting_no_area_never_breaks() {
        let line = vec![
            [(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)]
                .map(|(x, y)| Point::new(x, y))
                .to_vec(),
        ];
        let broken = split(
            &line,
            Point::new(10.0, 0.0),
            f64::MAX,
            &Fracture::new(1.0, 0.1),
            seed("line"),
        );
        assert_eq!(broken, None);
    }

    #[test]
    fn no_piece_paints_less_than_the_smallest() {
        let broken = split(
            &chip(),
            Point::new(20.0, 0.0),
            f64::MAX,
            &Fracture::new(1.0, 3.0),
            seed("chip"),
        )
        .expect("The blow breaks the chip.");
        assert!(broken.cells.iter().all(|cell| area(cell) >= 9.0));
    }

    #[test]
    fn the_same_blow_breaks_alike() {
        let blow = || {
            split(
                &chip(),
                Point::new(12.0, 6.0),
                900.0,
                &Fracture::new(10.0, 1.0),
                seed("chip-2"),
            )
        };
        assert_eq!(blow(), blow());
    }

    #[test]
    fn a_slanted_rod_breaks_into_about_as_many_pieces_as_the_same_rod_lying_flat() {
        let pieces = |corners: [(f64, f64); 4], impact: Point| {
            (0..10)
                .map(|draw| {
                    split(
                        &[corners.map(|(x, y)| Point::new(x, y)).to_vec()],
                        impact,
                        f64::MAX,
                        &Fracture::new(1.0, 1.0),
                        seed(&format!("rod-{draw}")),
                    )
                    .expect("The blow breaks the rod.")
                    .cells
                    .len()
                })
                .sum::<usize>()
        };
        let side = 2.0_f64.sqrt();
        let flat = pieces(
            [
                (0.0, 0.0),
                (100.0 * side, 0.0),
                (100.0 * side, side),
                (0.0, side),
            ],
            Point::new(50.0 * side, side / 2.0),
        );
        let slanted = pieces(
            [(0.0, 0.0), (2.0, 0.0), (102.0, 100.0), (100.0, 100.0)],
            Point::new(51.0, 50.0),
        );
        assert!(slanted * 2 >= flat, "slanted {slanted}, flat {flat}");
    }

    #[test]
    fn the_pieces_of_a_body_painting_two_apart_squares_paint_only_the_squares() {
        let square = |left: f64| {
            [
                (left, 0.0),
                (left + 4.0, 0.0),
                (left + 4.0, 4.0),
                (left, 4.0),
            ]
            .map(|(x, y)| Point::new(x, y))
            .to_vec()
        };
        let hulls = vec![square(0.0), square(40.0)];
        let broken = split(
            &hulls,
            Point::new(2.0, 2.0),
            f64::MAX,
            &Fracture::new(1.0, 1.0),
            seed("pair"),
        )
        .expect("The blow breaks the pair.");
        let paints: Vec<f64> = broken
            .cells
            .iter()
            .map(|cell| {
                hulls
                    .iter()
                    .map(|hull| area(&intersection(hull, cell)))
                    .sum()
            })
            .collect();
        assert!(paints.iter().all(|paint| *paint >= 1.0), "{paints:?}");
        let painted: f64 = paints.iter().sum();
        assert!((painted - 32.0).abs() < 1e-6, "{painted}");
    }
}
