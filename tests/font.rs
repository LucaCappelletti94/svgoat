//! Font faces embedded in the SVG, cut to the characters its text draws.
#![cfg(feature = "render")]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use base64::Engine as _;
use read_fonts::{FontRef, TableProvider as _, types::Tag};
use resvg::usvg::fontdb;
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

/// `face` with the bytes of its `tag` table passed through `edit`.
fn edited(face: &[u8], tag: [u8; 4], edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let font = FontRef::new(face).unwrap();
    let record = font
        .table_directory()
        .table_records()
        .iter()
        .find(|record| record.tag() == Tag::new(&tag))
        .unwrap();
    let start = record.offset() as usize;
    let mut data = face.to_vec();
    edit(&mut data[start..start + record.length() as usize]);
    data
}

/// `face` stating `weight` and `italic` in its `OS/2` table.
fn restyled(face: &[u8], weight: u16, italic: bool) -> Vec<u8> {
    edited(face, *b"OS/2", |os2| {
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        let selection = u16::from_be_bytes([os2[62], os2[63]]) & !0x0201 | u16::from(italic);
        os2[62..64].copy_from_slice(&selection.to_be_bytes());
    })
}

/// `svg` with its `@font-face` rules and the characters each face maps, the rules without
/// their `src`.
fn held(svg: &str) -> Vec<(String, String)> {
    embedded(svg)
        .into_iter()
        .map(|(rule, characters)| {
            (
                rule[..rule.find(";src:").unwrap()].to_owned(),
                characters.into_iter().collect(),
            )
        })
        .collect()
}

/// A scene drawing `body` in the test family.
fn drawing(body: &str) -> StandardScene {
    scene(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><g font-family="{FAMILY}" font-size="30" fill="role:ink">{body}</g></svg>"#
    ))
}

fn fonts(faces: &[&[u8]]) -> RenderCtx {
    RenderCtx {
        fonts: faces
            .iter()
            .map(|face| Font::new(FAMILY, face.to_vec()).unwrap())
            .collect(),
        ..RenderCtx::default()
    }
}

#[test]
fn faces_state_their_weight_and_slant() {
    let bold = Font::new(FAMILY, BOLD).unwrap();
    assert_eq!(
        (bold.family(), bold.weight(), bold.is_italic()),
        (FAMILY, 700, false)
    );
    let oblique = Font::new(FAMILY, restyled(REGULAR, 300, true)).unwrap();
    assert_eq!((oblique.weight(), oblique.is_italic()), (300, true));
    assert!(format!("{bold:?}").len() < 100);
}

#[test]
fn text_draws_with_the_face_css_font_matching_picks() {
    let light = restyled(REGULAR, 300, false);
    let italic = restyled(REGULAR, 400, true);
    let svg = drawing(concat!(
        r#"<text font-weight="300">a</text>"#,
        r#"<text font-weight="450">b</text>"#,
        r#"<text font-weight="600">c</text>"#,
        r#"<text font-weight="1001">d</text>"#,
        r#"<g font-weight="100"><text font-weight="bolder">e</text></g>"#,
        r#"<text font-weight="bolder">f</text>"#,
        r#"<g font-weight="600"><text font-weight="bolder">g</text></g>"#,
        r#"<g font-weight="950"><text font-weight="bolder">h</text></g>"#,
        r#"<g font-weight="50"><text font-weight="lighter">i</text></g>"#,
        r#"<text font-weight="lighter">j</text>"#,
        r#"<g font-weight="600"><text font-weight="lighter">k</text></g>"#,
        r#"<g font-weight="800"><text font-weight="lighter">l</text></g>"#,
        r#"<g font-weight="bold"><text font-weight="normal">m</text></g>"#,
        r#"<text font-style="italic">n</text>"#,
        r#"<text font-style="oblique 10deg">o</text>"#,
        r#"<g font-style="italic"><text font-style="normal">p</text></g>"#,
        r#"<g font-style="italic"><text font-style="sideways">q</text></g>"#,
    ))
    .render(&fonts(&[&light, REGULAR, BOLD, &italic]))
    .into_string();
    let rule = |descriptors: &str| format!("font-family:\"{FAMILY}\"{descriptors}");
    assert_eq!(
        held(&svg),
        [
            (rule(";font-weight:300"), String::from("aij")),
            (rule(""), String::from("bdekmp")),
            (rule(";font-weight:700"), String::from("cfghl")),
            (rule(";font-style:italic"), String::from("noq")),
        ],
        "{svg}"
    );
}

#[test]
fn small_caps_text_holds_the_capitals_of_its_lowercase_letters() {
    let svg = drawing(concat!(
        r#"<text font-variant="small-caps">ab</text>"#,
        r#"<text font-variant="all-small-caps">c<tspan font-variant="normal">d</tspan></text>"#,
    ))
    .render(&fonts(&[REGULAR]))
    .into_string();
    assert_eq!(held(&svg)[0].1, "ABCabcd");
}

#[test]
fn text_holds_the_spaces_of_its_line_breaks_and_no_control_characters() {
    let svg = drawing("<text>a&#9;b&#10;c&#127;<title>x</title><desc>y</desc></text><g>z</g>")
        .render(&fonts(&[REGULAR]))
        .into_string();
    assert_eq!(held(&svg)[0].1, " abc");
}

#[test]
fn used_text_draws_with_the_font_of_the_use() {
    let svg = scene(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 200 60"><defs><text id="used" fill="role:ink">a</text><text id="linked" fill="role:ink">c</text><g id="loop"><use href="#loop"/><text>b</text></g></defs><use href="#used" font-family="{FAMILY}"/><use xlink:href="#linked" font-family="{FAMILY}"/><use href="#loop" font-family="{FAMILY}"/></svg>"##
    ))
    .render(&fonts(&[REGULAR]))
    .into_string();
    assert_eq!(held(&svg)[0].1, "abc", "{svg}");
}

#[test]
fn faces_that_cannot_be_cut_are_embedded_whole() {
    let damaged = edited(REGULAR, *b"GSUB", |table| table.fill(0xff));
    let mut retagged = damaged.clone();
    retagged[..4].copy_from_slice(b"OTTO");
    for (face, media) in [(damaged, "font/ttf"), (retagged, "font/otf")] {
        let svg = drawing("<text>a</text>").render(&fonts(&[&face]));
        let base64 = base64::engine::general_purpose::STANDARD;
        assert!(
            style(svg.as_str())
                .unwrap()
                .contains(&format!("data:{media};base64,{}", base64.encode(&face))),
            "{media}"
        );
    }
}

#[test]
fn rasterised_text_draws_with_the_embedded_face_of_its_slant() {
    let renderer = Renderer::new();
    let slanted = restyled(BOLD, 400, true);
    let italic = drawing(r#"<text x="4" y="40" font-style="italic">Hello</text>"#)
        .render(&fonts(&[REGULAR, &slanted]));
    let bold = drawing(r#"<text x="4" y="40" font-weight="bold">Hello</text>"#)
        .render(&fonts(&[REGULAR, BOLD]));
    let regular =
        drawing(r#"<text x="4" y="40">Hello</text>"#).render(&fonts(&[REGULAR, &slanted]));
    let italic = renderer.rasterise(&italic, 400).unwrap();
    assert_eq!(
        svgoat::render::pixel_difference(&italic, &renderer.rasterise(&bold, 400).unwrap())
            .unwrap(),
        0.0
    );
    assert!(
        svgoat::render::pixel_difference(&italic, &renderer.rasterise(&regular, 400).unwrap())
            .unwrap()
            > 0.001
    );
}

/// Pixels of `Hello` in `family`, drawn with the `@font-face` rules of `css`.
fn hand_written(family: &str, css: &str) -> resvg::tiny_skia::Pixmap {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><style>{css}</style><text x="4" y="40" font-family="{family}" font-size="30">Hello</text></svg>"#
    );
    Renderer::new()
        .rasterise(&svgoat::Svg::from_root(Element::parse(&svg).unwrap()), 400)
        .unwrap()
}

#[test]
fn hand_written_font_face_rules_draw_their_face() {
    let source = format!(
        "url(data:font/ttf;base64,{})",
        base64::engine::general_purpose::STANDARD.encode(BOLD)
    );
    let plain = hand_written(
        FAMILY,
        &format!("@font-face{{font-family:'{FAMILY}';src:{source}}}"),
    );
    let described = hand_written(
        FAMILY,
        &format!("@font-face{{font-display:swap;font-family:'{FAMILY}';src:{source}}}@font-face"),
    );
    let without = hand_written(FAMILY, "");
    assert_eq!(
        svgoat::render::pixel_difference(&plain, &described).unwrap(),
        0.0
    );
    assert!(svgoat::render::pixel_difference(&plain, &without).unwrap() > 0.001);
}

#[test]
fn embedded_faces_hide_the_system_faces_of_their_family() {
    let mut system = fontdb::Database::new();
    system.load_system_fonts();
    let family = system
        .faces()
        .find(|face| face.style == fontdb::Style::Normal && face.weight == fontdb::Weight::NORMAL)
        .expect("a system face to shadow")
        .families[0]
        .0
        .clone();
    let source = format!(
        "src:url(data:font/ttf;base64,{})",
        base64::engine::general_purpose::STANDARD.encode(BOLD)
    );
    assert_eq!(
        svgoat::render::pixel_difference(
            &hand_written(
                &format!("'{family}'"),
                &format!("@font-face{{font-family:'{family}';{source}}}")
            ),
            &hand_written(
                FAMILY,
                &format!("@font-face{{font-family:'{FAMILY}';{source}}}")
            ),
        )
        .unwrap(),
        0.0
    );
}

#[test]
fn rasterised_text_finds_faces_whose_family_needs_css_escapes() {
    let svg = scene(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><text x="4" y="40" font-family="'Say &quot;Hi&quot;'" font-size="30" fill="role:ink">Hello</text></svg>"#,
    )
    .render(&RenderCtx {
        fonts: vec![Font::new("Say \"Hi\"", BOLD).unwrap()],
        ..RenderCtx::default()
    });
    let renderer = Renderer::new();
    let named = drawing(r#"<text x="4" y="40">Hello</text>"#).render(&fonts(&[BOLD]));
    assert_eq!(
        svgoat::render::pixel_difference(
            &renderer.rasterise(&svg, 400).unwrap(),
            &renderer.rasterise(&named, 400).unwrap()
        )
        .unwrap(),
        0.0
    );
}

#[test]
fn bytes_without_a_maximum_profile_are_no_font() {
    for signature in [[0, 1, 0, 0], *b"OTTO"] {
        let mut header = signature.to_vec();
        header.resize(12, 0);
        assert!(Font::new(FAMILY, header).is_err());
    }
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
