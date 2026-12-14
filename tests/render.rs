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
        .frames(&scene, &svgoat::RenderCtx::default(), 2, 100)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(frames.len(), 2);
    assert!(
        frames
            .iter()
            .all(|frame| frame.starts_with(b"\x89PNG\r\n\x1a\n"))
    );
    assert!(
        renderer
            .frames(&scene, &svgoat::RenderCtx::default(), 0, 100)
            .is_err()
    );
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

#[test]
fn draw_on_rasterises_each_shape_at_its_drawn_fraction() {
    let renderer = Renderer::new();
    for shape in [
        r#"<path d="M10 50 C10 10 90 10 90 50"/>"#,
        r#"<line x1="10" y1="50" x2="90" y2="50"/>"#,
        r#"<polyline points="10,70 50,10 90,70"/>"#,
        r#"<polygon points="10,70 50,10 90,70"/>"#,
        r#"<rect x="10" y="20" width="80" height="60" rx="8"/>"#,
        r#"<circle cx="50" cy="50" r="35"/>"#,
        r#"<ellipse cx="50" cy="50" rx="40" ry="25"/>"#,
        r#"<line x1="10" y1="50" x2="90" y2="50" stroke-linecap="round"/>"#,
        r#"<path id="curve" style="stroke-linecap:square" d="M10 50 Q50 10 90 50"/>"#,
        r#"<rect x="10" y="20" width="80" height="60" fill="white"/>"#,
        r#"<g transform="translate(10 10) scale(0.7 0.9)"><line x1="10" y1="10" x2="90" y2="10"/><circle cx="50" cy="50" r="25"/></g>"#,
    ] {
        let build = |stroke: &str, animate: bool| {
            let mut registry = Registry::standard();
            registry.register_asset(
                "drawing",
                SvgAsset::parse(&format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><g id="part-stroke" fill="none" stroke="{stroke}" stroke-width="2">{shape}</g></svg>"#
                ))
                .unwrap(),
            );
            let theme = Theme::new(ThemeSpec {
                min_delta_e: 0.0,
                roles: BTreeMap::from([
                    (
                        "ink".into(),
                        Role {
                            color: "#000000".parse().unwrap(),
                            pattern: None,
                        },
                    ),
                    (
                        "paper".into(),
                        Role {
                            color: "#FFFFFF".parse().unwrap(),
                            pattern: None,
                        },
                    ),
                ]),
            })
            .unwrap();
            let mut builder = SceneBuilder::new(
                "drawing",
                Rect::new(0.0, 0.0, 100.0, 100.0),
                Duration::from_secs(4),
                &registry,
                &theme,
            )
            .instance("drawing", "drawing", [50.0, 100.0]);
            if animate {
                builder = builder.step(
                    "draw-on",
                    &["drawing"],
                    1.0,
                    3.0,
                    Params::new().with("part", "stroke"),
                );
            }
            builder.build().unwrap().output
        };
        let animated = build("black", true);
        let plain = build("black", false);
        let empty = build("none", false);
        let raster = |scene: &StandardScene, time| {
            renderer
                .rasterise(
                    &svgoat::compile::frame(scene.timeline(), time, &svgoat::RenderCtx::default()),
                    400,
                )
                .unwrap()
        };
        let full = raster(&plain, 0.0);
        let empty = raster(&empty, 0.0);
        for (time, expected) in [(0.0, &empty), (4.0, &full)] {
            let difference =
                svgoat::render::pixel_difference(&raster(&animated, time), expected).unwrap();
            assert!(
                difference < 0.00001,
                "{shape} at {time} differs by {difference}"
            );
        }
        let coverage = |pixels: &resvg::tiny_skia::Pixmap| {
            pixels
                .pixels()
                .iter()
                .map(|pixel| f64::from(pixel.alpha()))
                .sum::<f64>()
        };
        let fraction = (coverage(&raster(&animated, 2.0)) - coverage(&empty))
            / (coverage(&full) - coverage(&empty));
        assert!((fraction - 0.5).abs() < 0.02, "{shape} covers {fraction}");
    }
}

#[test]
fn measured_dashes_skip_unstroked_shapes_and_keep_existing_ids() {
    let renderer = Renderer::new();
    let raster = |body: &str| {
        renderer
            .rasterise(
                &svgoat::xml::Svg::from_root(
                    svgoat::xml::Element::parse(&format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{body}</svg>"#
                    ))
                    .unwrap(),
                ),
                200,
            )
            .unwrap()
    };
    let difference = |first: &str, second: &str| {
        svgoat::render::pixel_difference(&raster(first), &raster(second)).unwrap()
    };
    let filled = r#"<rect x="20" y="20" width="60" height="50" fill="blue" stroke-dasharray="1" pathLength="1"/>"#;
    assert!(difference(filled, &filled.replace(r#" pathLength="1""#, "")) < 0.00001);
    let empty = r#"<rect x="20" y="20" width="0" height="50" stroke="black" stroke-dasharray="1" pathLength="1"/>"#;
    assert!(difference(&format!("{filled}{empty}"), filled) < 0.00001);
    let drawn = format!(
        r#"<rect id="svgoat-measure-0" width="10" height="10" fill="red"/><g stroke-dasharray="1" stroke-dashoffset="0.5"><line x1="10" y1="90" x2="90" y2="90" stroke="black" stroke-width="4" pathLength="1"/>{filled}</g>"#
    );
    let half = format!(
        r#"<rect id="svgoat-measure-0" width="10" height="10" fill="red"/><line x1="10" y1="90" x2="50" y2="90" stroke="black" stroke-width="4"/>{filled}"#
    );
    let gap = difference(&drawn, &half);
    assert!(gap < 0.001, "half drawn line differs by {gap}");
    let named = r#"<line id="own" x1="10" y1="90" x2="90" y2="90" stroke="black" stroke-width="4" stroke-dasharray="1" stroke-dashoffset="0.5" pathLength="1"/>"#;
    let gap = difference(
        named,
        r#"<line x1="10" y1="90" x2="50" y2="90" stroke="black" stroke-width="4"/>"#,
    );
    assert!(gap < 0.001, "half drawn named line differs by {gap}");
}
