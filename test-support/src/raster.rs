//! Readers of the pixels a scene renders.

use svgoat::render::Renderer;
use svgoat::{Rect, RenderCtx, Scene, StandardScene};

/// Square units of `region` of `scene` painted in `paint` at `time`, rasterised `width` pixels
/// across, each pixel within 12 of `paint` in every channel counting its opacity.
///
/// # Panics
/// Panics if the frame does not rasterise.
#[must_use]
pub fn painted_in(
    renderer: &Renderer,
    scene: &StandardScene,
    (time, width): (f64, u32),
    region: Rect,
    paint: [f64; 3],
) -> f64 {
    let frame = svgoat::compile::frame(scene.timeline(), time, &RenderCtx::default());
    let pixels = renderer
        .rasterise(&frame, width)
        .expect("The frame rasterises.");
    let view = scene.view_box();
    let per = f64::from(width) / view.width;
    let across = pixels.width();
    let painted: f64 = pixels
        .pixels()
        .iter()
        .zip(0_u32..)
        .filter(|&(_, index)| {
            let x = view.x + (f64::from(index % across) + 0.5) / per;
            let y = view.y + (f64::from(index / across) + 0.5) / per;
            (region.x..region.right()).contains(&x) && (region.y..region.bottom()).contains(&y)
        })
        .filter_map(|(pixel, _)| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue()]
                .iter()
                .zip(paint)
                .all(|(&channel, wanted)| (f64::from(channel) - wanted).abs() < 12.0)
                .then(|| f64::from(color.alpha()) / 255.0)
        })
        .sum();
    painted / (per * per)
}

/// `share` of `paint` laid over the rest of `base`.
#[must_use]
pub fn mixed_colour(base: [f64; 3], paint: [f64; 3], share: f64) -> [f64; 3] {
    [0, 1, 2].map(|channel| base[channel] + (paint[channel] - base[channel]) * share)
}
