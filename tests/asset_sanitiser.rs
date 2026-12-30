//! Asset loading refuses active content and references outside the asset.

use svgoat::asset::{AssetError, Offence, OffenceKind};
use svgoat::xml::XmlError;
use svgoat::{Asset, SvgAsset};

#[test]
fn curved_assets_have_a_total_sampling_budget() {
    let curves = "C0 1e9 1e9 1e9 1e9 0C1e9 -1e9 0 -1e9 0 0".repeat(200);
    for body in [
        format!(r#"<path d="M0 0{curves}"/>"#),
        r#"<path d="M0 0A1e20 1e20 0 1 0 1e6 0"/>"#.to_owned(),
        r#"<circle r="1000"/>"#.repeat(200),
    ] {
        let started = std::time::Instant::now();
        assert!(matches!(
            SvgAsset::parse(&asset(&body)),
            Err(AssetError::Unsafe(_))
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }
}

#[test]
fn removed_spines_cannot_be_referenced() {
    for marker in ["spine", "spine-arm"] {
        let body = format!(
            r##"<g id="part-arm"><rect width="2" height="8"/></g><path id="{marker}" d="M1 0L1 8"/><use href="#{marker}"/>"##
        );
        assert!(matches!(
            SvgAsset::parse(&asset(&body)),
            Err(AssetError::Unsafe(_))
        ));
    }
}

/// Wraps `body` in an asset root with a gradient and a shape other content may reference.
fn asset(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100"><defs><linearGradient id="shade"><stop offset="0" stop-color="role:ink"/></linearGradient><circle id="dot" r="2"/></defs>{body}</svg>"#
    )
}

/// The offences `SvgAsset::parse` reports for `text`.
fn offences(text: &str) -> Vec<Offence> {
    match SvgAsset::parse(text) {
        Err(AssetError::Unsafe(offences)) => offences,
        other => panic!("expected unsafe content in {text}, got {other:?}"),
    }
}

/// One offence at `path`.
fn offence(path: &str, kind: OffenceKind) -> Offence {
    Offence {
        path: path.to_owned(),
        kind,
    }
}

#[test]
fn active_and_raster_elements_are_refused_at_their_paths() {
    for element in [
        "script",
        "style",
        "foreignObject",
        "a",
        "image",
        "animate",
        "set",
        "animateMotion",
        "animateTransform",
        "switch",
        "view",
        "cursor",
        "iframe",
    ] {
        assert_eq!(
            offences(&asset(&format!("<g><{element}/></g>"))),
            [offence(
                &format!("svg/g/{element}"),
                OffenceKind::Element(element.to_owned())
            )],
        );
    }
    assert_eq!(
        offences(&asset(
            r##"<filter id="glow"><feGaussianBlur stdDeviation="2"/><feImage href="#dot"/></filter>"##
        )),
        [offence(
            "svg/filter/feImage",
            OffenceKind::Element("feImage".to_owned())
        )],
    );
}

#[test]
fn event_handlers_classes_and_unknown_attributes_are_refused() {
    for attribute in [
        r#"onload="alert(1)""#,
        r#"onclick="alert(1)""#,
        r#"class="danger""#,
        r#"xml:base="https://example.com/""#,
        r#"xlink:title="hint""#,
        r#"requiredFeatures="x""#,
        r#"data-default-state="open""#,
        r#"data-closure="cap""#,
        r#"tabindex="0""#,
        r##"href="#a""##,
    ] {
        let name = attribute.split('=').next().unwrap();
        assert_eq!(
            offences(&asset(&format!(
                r#"<rect width="1" height="1" {attribute}/>"#
            ))),
            [offence("svg/rect", OffenceKind::Attribute(name.to_owned()))],
            "{attribute}",
        );
    }
}

#[test]
fn references_outside_the_asset_are_refused() {
    for (element, attribute, value) in [
        ("use", "href", "https://example.com/sprite.svg#dot"),
        ("use", "xlink:href", "javascript:alert(1)"),
        ("use", "href", "#missing"),
        ("use", "href", "dot"),
        ("rect", "fill", "url(https://example.com/paint.svg#p)"),
        ("rect", "fill", "URL(https://example.com/paint.svg#p)"),
        ("rect", "fill", "url('#shade')"),
        ("rect", "clip-path", "url(#missing)"),
        ("rect", "mask", "url(data:image/svg+xml,x)"),
        ("rect", "filter", "url(https://example.com/f.svg#f)"),
        ("path", "marker-end", "url(#missing)"),
        ("rect", "stroke", r"u\72l(https://example.com/p.svg#p)"),
    ] {
        assert_eq!(
            offences(&asset(&format!(
                r#"<{element} width="1" height="1" {attribute}="{value}"/>"#
            ))),
            [offence(
                &format!("svg/{element}"),
                OffenceKind::Reference {
                    attribute: attribute.to_owned(),
                    value: value.to_owned(),
                }
            )],
            "{attribute}={value}",
        );
    }
}

#[test]
fn style_declarations_are_limited_to_presentation_properties() {
    for (declaration, property, value) in [
        (
            "fill:url(https://example.com/p.svg#p)",
            "fill",
            "url(https://example.com/p.svg#p)",
        ),
        ("mask:url(#missing)", "mask", "url(#missing)"),
        (
            r"stroke:u\72l(https://example.com/p.svg#p)",
            "stroke",
            r"u\72l(https://example.com/p.svg#p)",
        ),
        ("behavior:url(script.htc)", "behavior", "url(script.htc)"),
        ("background-image:none", "background-image", "none"),
        (
            "width:expression(alert(1))",
            "width",
            "expression(alert(1))",
        ),
        (
            "@import url(https://example.com/x.css)",
            "@import url(https",
            "//example.com/x.css)",
        ),
    ] {
        assert_eq!(
            offences(&asset(&format!(
                r#"<rect width="1" height="1" style="opacity:0.5;{declaration}"/>"#
            ))),
            [offence(
                "svg/rect",
                OffenceKind::Style {
                    property: property.to_owned(),
                    value: value.to_owned(),
                }
            )],
            "{declaration}",
        );
    }
}

#[test]
fn unapproved_css_functions_are_refused_in_attributes_and_styles() {
    for value in [
        "image-set('https://example.com/beacon.png' 1x)",
        "-webkit-image-set('https://example.com/beacon.png' 1x)",
        "-moz-element(#dot)",
        "IMAGE-SET('https://example.com/beacon.png' 1x)",
        "rgb(image-set('https://example.com/beacon.png' 1x))",
        "/*'*/image-set('https://example.com/beacon.png' 1x)",
        "URL(#shade)",
        "uRl(#dot)",
    ] {
        assert_eq!(
            offences(&asset(&format!(
                r#"<rect width="1" height="1" mask="{value}"/>"#
            ))),
            [offence(
                "svg/rect",
                OffenceKind::Reference {
                    attribute: "mask".to_owned(),
                    value: value.to_owned(),
                }
            )],
        );
        assert_eq!(
            offences(&asset(&format!(
                r#"<rect width="1" height="1" style="mask:{value}"/>"#
            ))),
            [offence(
                "svg/rect",
                OffenceKind::Style {
                    property: "mask".to_owned(),
                    value: value.to_owned(),
                }
            )],
        );
    }
}

#[test]
fn quoted_external_urls_and_expressions_are_refused() {
    for value in [
        "'url(YY#p)'",
        "'x' 'URL(https://example.com/a.png)'",
        "'expression(alert(1))'",
        "'a' 'EXPRESSION(1)'",
    ] {
        assert_eq!(
            offences(&asset(&format!(
                r#"<rect width="1" height="1" style="font-family:{value}"/>"#
            ))),
            [offence(
                "svg/rect",
                OffenceKind::Style {
                    property: "font-family".to_owned(),
                    value: value.to_owned(),
                }
            )],
        );
    }
}

#[test]
fn inkscape_text_and_marker_properties_load() {
    let text = asset(
        r#"<text style="font-size:10.5833px;line-height:1.25;font-family:sans-serif;font-variant:normal;font-stretch:normal">x</text><marker id="tip" style="overflow:visible"><path d="M0 0 L4 2 L0 4z"/></marker>"#,
    );
    let rendered = SvgAsset::parse(&text).unwrap().render().to_string();
    assert!(rendered.contains("line-height:1.25"), "{rendered}");
    assert!(rendered.contains("overflow:visible"), "{rendered}");
}

#[test]
fn inkscape_style_declarations_are_dropped() {
    let text = asset(
        r#"<text style="font-size:10px;-inkscape-font-specification:'Sans';fill:red">x</text>"#,
    );
    let rendered = SvgAsset::parse(&text).unwrap().render().to_string();
    assert!(!rendered.contains("-inkscape-"), "{rendered}");
    assert!(rendered.contains("font-size:10px;fill:red"), "{rendered}");
}

#[test]
fn local_urls_colors_transforms_and_quoted_font_names_load() {
    let text = asset(
        r#"<g transform="translate(2 3) rotate(10) scale(2) skewX(5) skewY(4) matrix(1 0 0 1 0 0)"><rect width="1" height="1" fill="RGB(10 20 30)" stroke="rgba(10,20,30,0.5)" style="fill:hsl(10 20% 30%);stroke:hsla(10,20%,30%,0.5);filter:url(#shade)"/><text font-family="'Sans (Regular)'">x</text></g>"#,
    );
    let rendered = SvgAsset::parse(&text).unwrap().render().to_string();
    assert!(rendered.contains("RGB(10 20 30)"), "{rendered}");
    assert!(rendered.contains("url(#shade)"), "{rendered}");
    assert!(rendered.contains("Sans (Regular)"), "{rendered}");
}

#[test]
fn every_offence_is_listed_in_document_order_with_sibling_positions() {
    let text = asset(
        r#"<g><rect width="1" height="1"/><rect width="1" height="1" onclick="x()"/></g><g><script>alert(1)</script><use href="https://example.com/a.svg#b"/></g>"#,
    );
    let found = offences(&text);
    assert_eq!(
        found,
        [
            offence(
                "svg/g[1]/rect[2]",
                OffenceKind::Attribute("onclick".to_owned())
            ),
            offence("svg/g[2]/script", OffenceKind::Element("script".to_owned())),
            offence(
                "svg/g[2]/use",
                OffenceKind::Reference {
                    attribute: "href".to_owned(),
                    value: "https://example.com/a.svg#b".to_owned(),
                }
            ),
        ],
    );
    assert_eq!(
        SvgAsset::parse(&text).unwrap_err().to_string(),
        "asset content is not allowed:\n  svg/g[1]/rect[2]: attribute `onclick` is not allowed\n  svg/g[2]/script: element `script` is not allowed\n  svg/g[2]/use: `href` must be `#id` of an element in the asset, found `https://example.com/a.svg#b`",
    );
}

#[test]
fn drawings_with_internal_references_filters_and_conventions_load() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100" data-default-state="open">
  <defs>
    <linearGradient id="shade" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="10"><stop offset="0" stop-color="role:ink" stop-opacity="0.5"/></linearGradient>
    <linearGradient id="reshade" href="#shade"/>
    <clipPath id="inner"><rect x="4" y="12" width="32" height="46"/></clipPath>
    <filter id="soft" x="-1" y="-1" width="3" height="3"><feGaussianBlur in="SourceGraphic" stdDeviation="2" result="blur"/><feOffset dx="1" dy="1"/><feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge></filter>
    <marker id="tip" markerWidth="4" markerHeight="4" refX="2" refY="2" orient="auto"><path d="M0 0 L4 2 L0 4z" fill="role:ink"/></marker>
    <path id="curve" d="M0 50 Q50 0 100 50"/>
  </defs>
  <g id="part-body" clip-path="url(#inner)" filter="url(#soft)"><rect width="40" height="60" fill="url(#reshade)" stroke="slot:content" style="stroke-width:2;fill-opacity:0.9;font-family:'Noto Sans'"/></g>
  <path d="M0 0 L10 10" stroke="role:ink" marker-end="url(#tip)"/>
  <use xlink:href="#curve" x="1" y="1"/>
  <text font-size="8" text-anchor="middle"><textPath href="#curve" startOffset="10">{reading}</textPath><tspan dx="2">°C</tspan></text>
  <g id="state-open"><title>Open</title><desc>Lid off</desc></g><g id="state-closed"/>
  <circle id="anchor-mouth" cx="20" cy="10" r="1"/>
</svg>"##;
    let asset = SvgAsset::parse(text).unwrap();
    assert_eq!(asset.info().states, ["open", "closed"]);
    assert_eq!(asset.info().slots, ["content"]);
    let rendered = asset.render().to_string();
    assert!(rendered.contains(r#"filter="url(#soft)""#), "{rendered}");
    assert!(rendered.contains(r##"href="#curve""##), "{rendered}");
}

#[test]
fn editor_metadata_is_dropped_silently() {
    let text = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" viewBox="0 0 10 10" inkscape:version="1.3">
  <!-- drawn by hand -->
  <sodipodi:namedview pagecolor="white"/>
  <metadata><rdf:RDF><rdf:Description about="x"/></rdf:RDF></metadata>
  <g inkscape:label="Layer 1" inkscape:groupmode="layer"><rect width="10" height="10" fill="role:ink"/></g>
</svg>"#;
    let rendered = SvgAsset::parse(text).unwrap().render().to_string();
    assert_eq!(
        rendered,
        r#"<g><g><rect width="10" height="10" fill="role:ink"/></g></g>"#
    );
}

#[test]
fn oversized_documents_and_doctypes_are_refused() {
    let shapes = "<g/>".repeat(20_000);
    assert_eq!(
        SvgAsset::parse(&asset(&shapes)).unwrap_err(),
        AssetError::Xml(XmlError::TooManyNodes(20_000)),
    );
    let within = "<g/>".repeat(19_000);
    assert!(SvgAsset::parse(&asset(&within)).is_ok());
    let entity = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY payload "x">]><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><text>&payload;</text></svg>"#;
    assert!(matches!(
        SvgAsset::parse(entity),
        Err(AssetError::Xml(XmlError::Syntax(_)))
    ));
}

#[test]
fn arcs_too_large_to_flatten_are_refused() {
    let arc_to_far = "A1 1 0 0 0 1e40 1";
    for data in [
        "M48 1444444444444444444444444444444444444444444444444444444444444444444444444443A25 25 0 1 0,5 5l 30",
        "M0 0A1e40 1e40 0 1 0 1e40 0",
        "M0 0A1e-4 1 0 1 0 1e30 1e30",
        "M1e40 0a1 1 0 0 0 1e40 1",
        &format!("M0 0L1e40 0Z{arc_to_far}"),
        &format!("M0 0L1e40 0Zl0 0{arc_to_far}"),
    ] {
        assert_eq!(
            offences(&asset(&format!(r#"<path d="{data}"/>"#))),
            [offence("svg/path", OffenceKind::OversizedArc)],
            "{data}",
        );
    }
    for data in [
        "M0 0A1e9 1e9 0 1 0 5 5",
        "M5 50a45 45 0 1 1 90 0a45 45 0 1 1 -90 0Z",
        "M0 0A0 1e300 0 1 0 5 5",
        "M1e40 0a1 1 0 0 0 1 0",
        &format!("M1e40 0L0 0Zm0 0{arc_to_far}"),
        &format!("M0 0H1e40{arc_to_far}"),
        &format!("M0 0h1e40V0{arc_to_far}"),
        &format!("M0 0C1 1 2 2 1e40 0{arc_to_far}"),
        &format!("M0 0S1 1 1e40 0{arc_to_far}"),
        &format!("M0 0Q1 1 1e40 0{arc_to_far}"),
        &format!("M0 0T1e40 0{arc_to_far}"),
        &format!("M0 0A0 0 0 0 0 1e40 0{arc_to_far}"),
    ] {
        match SvgAsset::parse(&asset(&format!(r#"<path d="{data}"/>"#))) {
            Ok(_) => {}
            Err(AssetError::Unsafe(offences)) => assert!(
                offences
                    .iter()
                    .all(|offence| offence.kind == OffenceKind::GeometryBudget),
                "{data}"
            ),
            other => panic!("{data} {other:?}"),
        }
    }
}
