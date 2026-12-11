//! Mechanical assets and timeline sampling.

use svgoat::geom::Affine;
use svgoat::timeline::Timeline;
use svgoat::{Hinge, Mechanics, Point, SvgAsset};

/// A branching plant with a round load.
///
/// # Panics
/// Panics if the fixture is invalid.
#[must_use]
pub fn plant(radius: f64) -> SvgAsset {
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-load" cx="190" cy="110" r="1"/>
<g id="part-stem"><path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>
<path id="spine-stem" d="M120 220L120 80" fill="none"/>
<g id="part-branch"><path d="M120 117L190 107L190 113L120 123Z" fill="role:ink"/>
<path id="spine-branch" d="M120 120L190 110" fill="none"/>
<g id="part-load"><circle cx="190" cy="{}" r="{radius}" fill="role:ink"/></g></g></g>
</svg>"#,
        110.0 + radius
    );
    SvgAsset::parse(&drawing).expect("The plant parses.")
}

/// A flat tray 100 units wide with its top six units above its origin.
///
/// # Panics
/// Panics if the fixture is invalid.
#[must_use]
pub fn tray() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20">
<circle id="anchor-origin" cx="50" cy="10" r="1"/><rect x="0" y="4" width="100" height="12" fill="role:ink"/></svg>"#,
    )
    .expect("The tray parses.")
}

/// The plant with a swinging load.
#[must_use]
pub fn hinged() -> Mechanics {
    Mechanics::default().hinge("load", Hinge::new(1.5))
}

/// Maps an outermost-first element chain into scene coordinates.
#[must_use]
pub fn posed(timeline: &Timeline, chain: &[&str], time: f64) -> Affine {
    chain.iter().fold(Affine::default(), |map, identifier| {
        timeline.tracks.get(*identifier).map_or(map, |track| {
            map.then(&track.to_parent)
                .then(&track.pose_at(time).affine(track.pivot))
        })
    })
}

/// Finds the branch outline corner furthest right at the start.
///
/// # Panics
/// Panics if the branch track or outline is missing.
#[must_use]
pub fn tip(timeline: &Timeline, time: f64) -> Point {
    let track = &timeline.tracks["plant--bend-1"];
    let start = track.outline_at(0.0).expect("The branch bends.");
    let furthest = (0..start.len())
        .max_by(|first, second| {
            let along = |index: usize| start[index].x - 0.01 * start[index].y;
            along(*first).total_cmp(&along(*second))
        })
        .expect("The outline has corners.");
    let outline = track.outline_at(time).expect("The branch bends.");
    posed(
        timeline,
        &["plant", "plant--part-stem", "plant--part-branch"],
        time,
    )
    .apply(outline[furthest])
}

/// Returns the largest distance between corresponding outline corners.
///
/// # Panics
/// Panics if the outlines have different lengths.
#[must_use]
pub fn apart(first: &[Point], second: &[Point]) -> f64 {
    assert_eq!(first.len(), second.len());
    first
        .iter()
        .zip(second)
        .map(|(one, other)| one.distance(*other))
        .fold(0.0, libm::fmaximum_num)
}

/// A disc of the given radius about its origin.
///
/// # Panics
/// Panics if the fixture is invalid.
#[must_use]
pub fn disc(radius: f64) -> SvgAsset {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="{radius}" fill="role:ink"/></svg>"#
    ))
    .expect("The disc parses.")
}

/// Samples an inclusive interval at the given spacing.
pub fn instants(from: f64, to: f64, interval: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |step| from + interval * f64::from(step))
        .take_while(move |instant| *instant <= to + 1e-9)
}
