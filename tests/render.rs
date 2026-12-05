//! Raster pixels and visual scene boundaries.
#![cfg(feature = "render")]

use std::{collections::BTreeMap, time::Duration};
use svgoat::{
    Params, Rect, Registry, Scene, SceneBuilder, StandardScene, SvgAsset, Theme, ThemeSpec,
    render::Renderer, theme::Role,
};

fn scene(horizontal: f64, destination: Option<f64>, caption: &str) -> StandardScene {
    let mut registry = Registry::standard();
    registry.register_asset("square", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20" fill="role:ink"/></svg>"#).unwrap());
    let roles = BTreeMap::from([
        (
            String::from("ink"),
            Role {
                color: "#000000".parse().unwrap(),
                pattern: None,
            },
        ),
        (
            String::from("paper"),
            Role {
                color: "#FFFFFF".parse().unwrap(),
                pattern: None,
            },
        ),
    ]);
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles,
    })
    .unwrap();
    let mut builder = SceneBuilder::new(
        "square",
        Rect::new(0.0, 0.0, 100.0, 100.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .caption("step", caption)
    .instance("subject", "square", [horizontal, 40.0]);
    if let Some(destination) = destination {
        builder = builder.step(
            "move",
            &["subject"],
            0.0,
            1.0,
            Params::new().with("to", [destination, 40.0]),
        );
    }
    builder.build().unwrap().output
}

#[test]
fn known_scene_has_expected_pixels() {
    use svgoat::Scene;
    let scene = scene(30.0, None, "");
    let renderer = Renderer::new();
    let svg = svgoat::compile::frame(scene.timeline(), 0.0, &svgoat::RenderCtx::default());
    let pixels = renderer.rasterise(&svg, 100).unwrap();
    assert_eq!(pixels.pixel(25, 25).unwrap().red(), 0);
    assert_eq!(pixels.pixel(25, 25).unwrap().alpha(), 255);
    assert_eq!(pixels.pixel(5, 5).unwrap().alpha(), 0);
    assert_eq!(pixels.pixel(80, 40).unwrap().alpha(), 0);
    assert!(matches!(
        renderer.rasterise(&svg, 0),
        Err(svgoat::render::RenderError::Dimensions)
    ));
}

#[test]
fn seams_compare_terminal_motion_and_ignore_captions() {
    let renderer = Renderer::new();
    let first = scene(30.0, Some(60.0), "Outgoing caption");
    let joined = scene(60.0, None, "Incoming caption");
    let mismatch = scene(20.0, None, "Incoming caption");
    assert!(renderer.seam_difference(&first, &joined, 100).unwrap() < 1e-8);
    assert!(renderer.seam_difference(&first, &mismatch, 100).unwrap() > 0.015);
}

#[test]
fn frame_iterator_excludes_endpoint_and_encodes_png() {
    let renderer = Renderer::new();
    let scene = scene(30.0, None, "");
    let frames = renderer
        .frames(&scene, 2, 100)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(frames.len(), 2);
    assert!(
        frames
            .iter()
            .all(|frame| frame.starts_with(b"\x89PNG\r\n\x1a\n"))
    );
    assert!(renderer.frames(&scene, 0, 100).is_err());
}

#[test]
fn raster_frames_paint_theme_colours() {
    let mut registry = Registry::empty();
    registry.register_asset("swatch", SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20" fill="role:fluid" stroke="role:ink" stroke-width="4" style="fill-opacity:1"/></svg>"#).unwrap());
    let roles = BTreeMap::from([
        (
            String::from("ink"),
            Role {
                color: "#1A1A1A".parse().unwrap(),
                pattern: None,
            },
        ),
        (
            String::from("paper"),
            Role {
                color: "#FFFFFF".parse().unwrap(),
                pattern: None,
            },
        ),
        (
            String::from("fluid"),
            Role {
                color: "#56B4E9".parse().unwrap(),
                pattern: None,
            },
        ),
    ]);
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles,
    })
    .unwrap();
    let scene = SceneBuilder::new(
        "swatch",
        Rect::new(0.0, 0.0, 100.0, 100.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance("chip", "swatch", [50.0, 60.0])
    .build()
    .unwrap()
    .output;
    let renderer = Renderer::new();
    let pixels = renderer
        .rasterise(
            &svgoat::compile::frame(scene.timeline(), 0.0, &svgoat::RenderCtx::default()),
            100,
        )
        .unwrap();
    let inside = pixels.pixel(50, 50).unwrap();
    assert_eq!(
        (inside.red(), inside.green(), inside.blue()),
        (0x56, 0xB4, 0xE9)
    );
    let edge = pixels.pixel(40, 50).unwrap();
    assert_eq!((edge.red(), edge.green(), edge.blue()), (0x1A, 0x1A, 0x1A));
}
