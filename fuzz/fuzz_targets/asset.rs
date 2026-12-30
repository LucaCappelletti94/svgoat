//! Any text `SvgAsset::parse` accepts renders, alone and composed into a scene, to SVG that
//! stays inside the allow-list and references only elements of the same document.
//!
//! The lists below are an independent copy of the plan's allow-list, so a change to either side
//! fails here until both agree.

#![no_main]

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::xml::Element;
use svgoat::{
    Asset, InstanceSpec, Rect, Registry, RenderCtx, Scene, SceneBuilder, Svg, SvgAsset, Theme,
};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

const ELEMENTS: &[&str] = &[
    "g",
    "defs",
    "use",
    "symbol",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "title",
    "desc",
    "clipPath",
    "mask",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "marker",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feFuncR",
    "feFuncG",
    "feFuncB",
    "feFuncA",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
];

const ATTRIBUTES: &[&str] = &[
    "id",
    "version",
    "x",
    "y",
    "width",
    "height",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "fx",
    "fy",
    "fr",
    "d",
    "points",
    "pathLength",
    "viewBox",
    "preserveAspectRatio",
    "offset",
    "refX",
    "refY",
    "markerWidth",
    "markerHeight",
    "orient",
    "transform",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "patternUnits",
    "patternContentUnits",
    "patternTransform",
    "clipPathUnits",
    "maskUnits",
    "maskContentUnits",
    "markerUnits",
    "filterUnits",
    "primitiveUnits",
    "dx",
    "dy",
    "rotate",
    "textLength",
    "lengthAdjust",
    "startOffset",
    "xml:space",
    "in",
    "in2",
    "result",
    "stdDeviation",
    "operator",
    "k1",
    "k2",
    "k3",
    "k4",
    "mode",
    "type",
    "values",
    "tableValues",
    "slope",
    "intercept",
    "amplitude",
    "exponent",
    "baseFrequency",
    "numOctaves",
    "seed",
    "stitchTiles",
    "scale",
    "xChannelSelector",
    "yChannelSelector",
    "radius",
    "kernelMatrix",
    "order",
    "divisor",
    "bias",
    "targetX",
    "targetY",
    "edgeMode",
    "preserveAlpha",
    "surfaceScale",
    "specularConstant",
    "specularExponent",
    "diffuseConstant",
    "kernelUnitLength",
    "azimuth",
    "elevation",
    "z",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "limitingConeAngle",
];

const PROPERTIES: &[&str] = &[
    "fill",
    "stroke",
    "stop-color",
    "flood-color",
    "lighting-color",
    "color",
    "opacity",
    "fill-opacity",
    "fill-rule",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-opacity",
    "stop-opacity",
    "flood-opacity",
    "clip-path",
    "clip-rule",
    "mask",
    "filter",
    "marker-start",
    "marker-mid",
    "marker-end",
    "display",
    "visibility",
    "overflow",
    "paint-order",
    "vector-effect",
    "shape-rendering",
    "mix-blend-mode",
    "color-interpolation-filters",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-variant",
    "font-stretch",
    "line-height",
    "text-anchor",
    "dominant-baseline",
    "letter-spacing",
    "word-spacing",
];

const REFERRING: &[&str] = &[
    "use",
    "textPath",
    "linearGradient",
    "radialGradient",
    "pattern",
];

static THEME: LazyLock<Theme> = LazyLock::new(|| {
    let role = |hex: &str| Role {
        color: hex.parse().expect("theme colour"),
        pattern: None,
    };
    Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from([
            ("ink".to_owned(), role("#1A1A1A")),
            ("paper".to_owned(), role("#FFFFFF")),
        ]),
    })
    .expect("fuzz theme")
});

fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(asset) = SvgAsset::parse(text) else {
        return;
    };
    contained(Svg::from_root(Element::new("svg").child(asset.render())).as_str());
    if let Some(scene) = composed(asset) {
        contained(&scene);
    }
});

/// The asset placed once in a static scene, every slot bound to `ink`, when the theme accepts its paints.
fn composed(asset: SvgAsset) -> Option<String> {
    let mut instance = InstanceSpec::scene("item", "drawing", [50.0, 50.0]);
    for slot in &asset.info().slots {
        instance = instance.slot(slot.as_str(), "ink");
    }
    let mut registry = Registry::empty();
    registry.register_asset("drawing", asset);
    let built = SceneBuilder::new(
        "fuzz",
        Rect::new(0.0, 0.0, 100.0, 100.0),
        Duration::from_secs(1),
        &registry,
        &THEME,
    )
    .instance_spec(instance)
    .build()
    .ok()?;
    Some(built.output.render(&RenderCtx::default()).into_string())
}

/// Panics unless `svg` is well-formed, every element and attribute is allowed, and every reference names an element of `svg`.
fn contained(svg: &str) {
    let document = roxmltree::Document::parse(svg)
        .unwrap_or_else(|error| panic!("rendered SVG is not well-formed ({error}): {svg}"));
    let ids: HashSet<&str> = document
        .descendants()
        .filter_map(|node| node.attribute("id"))
        .collect();
    for element in document.descendants().filter(roxmltree::Node::is_element) {
        let tag = element.tag_name();
        let root = element.parent_element().is_none();
        assert!(
            tag.namespace() == Some(SVG_NS)
                && (ELEMENTS.contains(&tag.name()) || root && tag.name() == "svg"),
            "element {tag:?} escaped the allow-list: {svg}"
        );
        for attribute in element.attributes() {
            let name = match attribute.namespace() {
                None => attribute.name().to_owned(),
                Some(XLINK_NS) => format!("xlink:{}", attribute.name()),
                Some(XML_NS) => format!("xml:{}", attribute.name()),
                Some(other) => panic!("attribute in namespace {other} escaped: {svg}"),
            };
            let value = attribute.value();
            assert!(!value.contains('\\'), "escape in {name}={value:?}: {svg}");
            if name == "href" || name == "xlink:href" {
                assert!(
                    REFERRING.contains(&tag.name())
                        && value.strip_prefix('#').is_some_and(|id| ids.contains(id)),
                    "{name}={value:?} on {tag:?} leaves the document: {svg}"
                );
            } else if name == "style" {
                for declaration in value.split(';').filter(|text| !text.trim().is_empty()) {
                    let (property, declared) =
                        declaration.split_once(':').unwrap_or((declaration, ""));
                    assert!(
                        PROPERTIES.contains(&property.trim())
                            && !declared.contains('@')
                            && !declared.to_ascii_lowercase().contains("expression("),
                        "style declaration {declaration:?} escaped: {svg}"
                    );
                }
            } else {
                assert!(
                    ATTRIBUTES.contains(&name.as_str()) || PROPERTIES.contains(&name.as_str()),
                    "attribute {name} on {tag:?} escaped the allow-list: {svg}"
                );
            }
            // an id names its element and is never resolved as a reference
            if name != "id" {
                urls_resolve(value, &ids, svg);
            }
        }
    }
}

/// Panics unless every `url(`, in any letter case, is a lowercase `url(#id)` naming an element of
/// the document.
fn urls_resolve(value: &str, ids: &HashSet<&str>, svg: &str) {
    for (start, _) in value.to_ascii_lowercase().match_indices("url(") {
        let target = value[start..]
            .strip_prefix("url(#")
            .and_then(|rest| rest.split_once(')'))
            .map(|(target, _)| target);
        assert!(
            target.is_some_and(|id| ids.contains(id)),
            "reference {:?} leaves the document: {svg}",
            &value[start..]
        );
    }
}
