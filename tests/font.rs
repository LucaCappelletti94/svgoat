//! Font faces embedded in the SVG, cut to the characters its text draws.
#![cfg(feature = "render")]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use base64::Engine as _;
use read_fonts::{FontRef, TableProvider as _};
use svgoat::render::Renderer;
use svgoat::xml::Element;
use svgoat::{
    Font, Rect, Registry, RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
    ThemeSpec, theme::Role,
};
use svgoat_test_support::fonts::{BOLD, REGULAR};

const FAMILY: &str = "svgoat Test Face";

fn scene(label: &str) -> StandardScene {
    let mut registry = Registry::standard();
    registry.register_asset("label", SvgAsset::parse(label).unwrap());
    let role = |color: &str| Role {
        color: color.parse().unwrap(),
        pattern: None,
    };
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from([
            (String::from("ink"), role("#000000")),
            (String::from("paper"), role("#FFFFFF")),
        ]),
    })
    .unwrap();
    SceneBuilder::new(
        "label",
        Rect::new(0.0, 0.0, 200.0, 60.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .instance("label", "label", [100.0, 30.0])
    .build()
    .unwrap()
    .output
}

fn labelled() -> StandardScene {
    scene(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><text x="4" y="40" font-family="'{FAMILY}', sans-serif" font-size="30" fill="role:ink">Hello 12 <tspan font-weight="bold">Total</tspan></text><text x="4" y="56" font-family="{FAMILY}" font-size="12" fill="role:ink">Sum</text></svg>"#
    ))
}

fn options() -> RenderCtx {
    RenderCtx {
        fonts: vec![
            Font::new(FAMILY, REGULAR).unwrap(),
            Font::new(FAMILY, BOLD).unwrap(),
        ],
        ..RenderCtx::default()
    }
}

/// Text of the `<style>` element of `svg`, when it has one.
fn style(svg: &str) -> Option<&str> {
    let start = svg.find("<style>")? + "<style>".len();
    Some(&svg[start..start + svg[start..].find("</style>")?])
}

/// Each `@font-face` rule of `svg` with the characters its embedded face maps.
fn embedded(svg: &str) -> Vec<(String, BTreeSet<char>)> {
    style(svg)
        .unwrap_or_default()
        .split("@font-face{")
        .skip(1)
        .map(|rule| {
            let rule = &rule[..rule.find('}').unwrap()];
            let payload = rule.split_once("data:font/woff2;base64,").unwrap().1;
            let woff2 = base64::engine::general_purpose::STANDARD
                .decode(&payload[..payload.find(')').unwrap()])
                .unwrap();
            let data = wuff::decompress_woff2(&woff2).unwrap();
            let cmap = FontRef::new(&data).unwrap().cmap().unwrap();
            let mapped = cmap
                .encoding_records()
                .iter()
                .filter_map(|record| record.subtable(cmap.offset_data()).ok())
                .flat_map(|subtable| subtable.iter().collect::<Vec<_>>())
                .filter(|(_, glyph)| glyph.to_u32() != 0)
                .filter_map(|(codepoint, _)| char::from_u32(codepoint))
                .collect();
            (rule.to_owned(), mapped)
        })
        .collect()
}

#[test]
fn each_face_holds_exactly_the_characters_of_the_text_elements_it_draws_in() {
    let svg = labelled().render(&options()).into_string();
    let faces = embedded(&svg);
    assert_eq!(faces.len(), 2, "{svg}");
    let (regular, regular_held) = &faces[0];
    assert!(regular.starts_with(&format!("font-family:\"{FAMILY}\";src:")));
    assert_eq!(*regular_held, "Hello 12 TotalSum".chars().collect());
    let (bold, bold_held) = &faces[1];
    assert!(bold.starts_with(&format!("font-family:\"{FAMILY}\";font-weight:700;src:")));
    assert_eq!(*bold_held, "Hello 12 Total".chars().collect());
    assert!(!svg.contains("animation-duration"));
}

#[test]
fn text_not_naming_the_family_embeds_nothing() {
    let unnamed = scene(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><text x="4" y="44" font-family="sans-serif" font-size="30" fill="role:ink">Hello</text></svg>"#,
    );
    let svg = unnamed.render(&options()).into_string();
    assert_eq!(style(&svg), None, "{svg}");
    let frame = svgoat::compile::frame(unnamed.timeline(), 0.0, &options()).into_string();
    assert_eq!(style(&frame), None, "{frame}");
}

#[test]
fn rasterised_svg_draws_the_embedded_glyphs_of_the_png_frame() {
    let renderer = Renderer::new();
    let scene = labelled();
    let options = options();
    let svg = scene.render(&options);
    let drawn = renderer.rasterise(&svg, 400).unwrap();
    let frame = renderer
        .frame_png(scene.timeline(), 1.0, &options, 400)
        .unwrap();
    assert_eq!(drawn.encode_png().unwrap(), frame);

    let base64 = base64::engine::general_purpose::STANDARD;
    let whole = format!(
        "@font-face{{font-family:\"{FAMILY}\";src:url(data:font/ttf;base64,{})}}@font-face{{font-family:\"{FAMILY}\";font-weight:700;src:url(data:font/ttf;base64,{})}}",
        base64.encode(REGULAR),
        base64.encode(BOLD)
    );
    let subset = style(svg.as_str()).unwrap();
    let whole_faces = Element::parse(&svg.as_str().replace(subset, &whole)).unwrap();
    let unsubset = renderer
        .rasterise(&svgoat::Svg::from_root(whole_faces), 400)
        .unwrap();
    let fallback = renderer
        .rasterise(&scene.render(&RenderCtx::default()), 400)
        .unwrap();
    assert_eq!(
        svgoat::render::pixel_difference(&drawn, &unsubset).unwrap(),
        0.0
    );
    assert!(svgoat::render::pixel_difference(&drawn, &fallback).unwrap() > 0.001);
}
