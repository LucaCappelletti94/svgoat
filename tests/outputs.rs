//! Consumer-facing inventories, storyboards and sequence diagnostics.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use svgoat::diagnostic::{Built, Diagnostic, DiagnosticCode, Location, Severity};
use svgoat::manifest::Manifest;
use svgoat::playlist::{Entrance, Playlist};
use svgoat::state::DifferenceKind;
use svgoat::storyboard::{StoryboardOptions, storyboard};
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    BuildError, Fade, Join, MismatchPolicy, Params, Rect, Registry, Scene, SceneBuilder, SvgAsset,
    Theme,
};

const VIEW: Rect = Rect::new(0.0, 0.0, 200.0, 100.0);
const MARKER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><defs><clipPath id="clip"><rect width="10" height="10"/></clipPath></defs><rect width="10" height="10" fill="role:ink" clip-path="url(#clip)"/></svg>"#;

/// Supplies a visible marker and the standard motions.
fn fixture() -> (Registry, Theme) {
    let mut registry = Registry::standard();
    registry.register_asset("marker", SvgAsset::parse(MARKER).unwrap());
    let roles = [("ink", "#202020"), ("paper", "#ffffff")].map(|(name, color)| {
        (
            name.to_owned(),
            Role {
                color: color.parse().unwrap(),
                pattern: None,
            },
        )
    });
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from(roles),
    })
    .unwrap();
    (registry, theme)
}

/// Moves a marker over two seconds.
fn moving(
    registry: &Registry,
    theme: &Theme,
    identity: &str,
    start: f64,
    end: f64,
) -> Arc<dyn Scene> {
    Arc::new(
        SceneBuilder::new(identity, VIEW, Duration::from_secs(2), registry, theme)
            .caption(identity, "Move <marker> & stop")
            .instance("marker", "marker", [start, 50.0])
            .step(
                "move",
                &["marker"],
                0.0,
                2.0,
                Params::new().with("to", [end, 50.0]),
            )
            .build()
            .unwrap()
            .output,
    )
}

#[test]
fn manifest_records_inventory_motion_and_join_fades() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let second = moving(&registry, &theme, "second", 60.0, 100.0);
    let third = moving(&registry, &theme, "third", 30.0, 80.0);
    let sequence = SequenceBuilder::new("procedure")
        .scene(first.clone())
        .scene(second.clone())
        .scene(third.clone())
        .build()
        .unwrap()
        .output;
    let mut manifest = Manifest::new(&registry);
    for scene in [&first, &second, &third] {
        manifest.add_scene(scene.as_ref());
    }
    manifest.add_scene(&sequence).add_playlist(&sequence);
    let value: serde_json::Value = serde_json::from_str(&manifest.to_json()).unwrap();
    assert_eq!(
        value["playlists"],
        json!([{ "id": "procedure", "scenes": ["first", "second", "third"], "fades": [null, 0.5], "cuts": [false, false], "cameras": [null, null], "reframes": [null, null] }])
    );
    assert_eq!(value["scenes"][0]["id"], "first");
    assert_eq!(value["scenes"][0]["duration"], 2.0);
    assert_eq!(
        value["scenes"][0]["entry"]["instances"]["marker"]["x"],
        20.0
    );
    assert_eq!(value["scenes"][0]["exit"]["instances"]["marker"]["x"], 60.0);
    assert_eq!(
        value["scenes"][0]["caption"]["text"],
        "Move <marker> & stop"
    );
    assert_eq!(value["scenes"][0]["assets_used"], json!(["marker"]));
    assert_eq!(value["scenes"][0]["steps"][0]["animation"], "move");
    assert_eq!(value["scenes"][3]["duration"], 6.5);
    assert_eq!(value["scenes"][3]["assets_used"], json!(["marker"]));
    assert!(value["scenes"][3].get("caption").is_none());
    assert_eq!(sequence.entry_state(), first.entry_state());
    assert_eq!(sequence.exit_state(), third.exit_state());
    assert_eq!(sequence.offsets(), [0.0, 2.0, 4.5]);
    let asset = value["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|asset| asset["id"] == "marker")
        .unwrap();
    assert_eq!(asset["view_box"]["width"], 10.0);
    let motion = value["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|animation| animation["id"] == "move")
        .unwrap();
    assert_eq!(motion["kind"], "motion");
    assert!(
        motion["params"]
            .as_array()
            .unwrap()
            .iter()
            .any(|parameter| parameter["name"] == "to")
    );
    let seal = value["composites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|composite| composite["id"] == "seal")
        .unwrap();
    assert_eq!(seal["roles"], json!(["container", "closure"]));
    assert_eq!(seal["steps"][0]["animation"], "cap-on");
}

#[test]
fn cut_joins_reach_the_manifest_and_the_player_playlist() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let third = moving(&registry, &theme, "third", 30.0, 80.0);
    let sequence = SequenceBuilder::new("procedure")
        .scene(first.clone())
        .cut(third)
        .cut(first)
        .deny_warnings()
        .build()
        .unwrap()
        .output;
    let mut manifest = Manifest::new(&registry);
    manifest.add_playlist(&sequence);
    let value: serde_json::Value = serde_json::from_str(&manifest.to_json()).unwrap();
    assert_eq!(
        value["playlists"],
        json!([{ "id": "procedure", "scenes": ["first", "third", "first"], "fades": [null, null], "cuts": [true, true], "cameras": [null, null], "reframes": [null, null] }])
    );
    let playlist = Playlist::from_sequence(&sequence);
    let cuts: Vec<bool> = playlist
        .scenes
        .iter()
        .map(|scene| scene.entrance == Entrance::Cut)
        .collect();
    assert_eq!(cuts, [false, true, true]);
    let encoded = serde_json::to_value(&playlist).unwrap();
    assert!(encoded["scenes"][0].get("entrance").is_none());
    assert_eq!(encoded["scenes"][1]["entrance"], json!({ "kind": "cut" }));
}

use svgoat::SequenceBuilder;

#[test]
fn playlist_renders_once_and_preserves_play_order_and_states() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let second = moving(&registry, &theme, "second", 60.0, 100.0);
    let playlist = Playlist::from_scenes("procedure", &[second.as_ref(), first.as_ref()]);
    let decoded: Playlist =
        serde_json::from_str(&serde_json::to_string(&playlist).unwrap()).unwrap();
    assert_eq!(decoded.id, "procedure");
    assert_eq!(
        decoded
            .scenes
            .iter()
            .map(|scene| scene.id.as_str())
            .collect::<Vec<_>>(),
        ["second", "first"]
    );
    assert_eq!(decoded.scenes[0].entry.instances["marker"].x, 60.0);
    assert_eq!(decoded.scenes[0].exit.instances["marker"].x, 100.0);
    assert_eq!(decoded.scenes[1].duration, 2.0);
    assert!(
        decoded.scenes[0]
            .svg
            .contains("animation-iteration-count:1;")
    );
    assert!(
        decoded.scenes[0]
            .svg
            .contains("Move &lt;marker&gt; &amp; stop")
    );
    assert_eq!(decoded.scenes[0].caption.as_ref().unwrap().step, "second");
}

#[test]
fn storyboard_clamps_time_lays_out_rows_and_namespaces_references() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let second = moving(&registry, &theme, "second", 60.0, 100.0);
    let options = StoryboardOptions {
        columns: 0,
        frame_width: 100.0,
        at: 2.0,
    };
    let output = storyboard(
        "Steps & results",
        &[first.as_ref(), second.as_ref()],
        &theme,
        &options,
    )
    .into_string();
    let document = roxmltree::Document::parse(&output).unwrap();
    assert_eq!(
        document.root_element().attribute("viewBox"),
        Some("0 0 116 164")
    );
    let frames: Vec<_> = document
        .root_element()
        .children()
        .filter(|node| node.has_tag_name("svg"))
        .collect();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].attribute("x"), Some("8"));
    assert_eq!(frames[0].attribute("y"), Some("16"));
    assert_eq!(frames[1].attribute("y"), Some("86"));
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(frame.attribute("width"), Some("100"));
        assert_eq!(frame.attribute("height"), Some("50"));
        let reference = format!("url(#f{index}-marker-clip)");
        assert!(
            frame
                .descendants()
                .any(|node| node.attribute("clip-path") == Some(reference.as_str())),
            "{output}"
        );
    }
    assert!(output.contains("Steps &amp; results"));
    assert!(
        output
            .contains("<tspan font-weight=\"bold\">second</tspan> Move &lt;marker&gt; &amp; stop")
    );
    let at_end = storyboard(
        "Steps & results",
        &[first.as_ref(), second.as_ref()],
        &theme,
        &StoryboardOptions {
            at: 1.0,
            ..options.clone()
        },
    )
    .into_string();
    assert_eq!(output, at_end);
    let at_start = storyboard(
        "start",
        &[first.as_ref()],
        &theme,
        &StoryboardOptions {
            at: -1.0,
            ..options.clone()
        },
    )
    .into_string();
    let at_zero = storyboard(
        "start",
        &[first.as_ref()],
        &theme,
        &StoryboardOptions { at: 0.0, ..options },
    )
    .into_string();
    assert_eq!(at_start, at_zero);
    let start_document = roxmltree::Document::parse(&at_start).unwrap();
    let marker = start_document
        .descendants()
        .find(|node| node.attribute("id") == Some("f0-marker"))
        .unwrap();
    assert_eq!(marker.attribute("transform"), None);
    assert!(at_start.contains("matrix(1 0 0 1 15 40)"));
    assert!(output.contains("translate(60 45) translate(-20 -45)"));
}

#[test]
fn storyboard_handles_empty_sheets_and_uncaptioned_scenes() {
    let (registry, theme) = fixture();
    let options = StoryboardOptions {
        columns: 2,
        frame_width: 100.0,
        ..StoryboardOptions::default()
    };
    let empty = storyboard("Empty", &[], &theme, &options).into_string();
    let document = roxmltree::Document::parse(&empty).unwrap();
    assert_eq!(
        document.root_element().attribute("viewBox"),
        Some("0 0 224 24")
    );
    let scene = SceneBuilder::new(
        "uncaptioned",
        VIEW,
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .build()
    .unwrap()
    .output;
    let output = storyboard("One", &[&scene], &theme, &options).into_string();
    assert!(output.contains("<tspan font-weight=\"bold\">uncaptioned</tspan>"));
}

#[test]
fn sequence_errors_identify_empty_mismatched_and_denied_joins() {
    let (registry, theme) = fixture();
    let Err(error) = SequenceBuilder::new("empty").build() else {
        panic!("empty sequence accepted")
    };
    assert_eq!(error, BuildError::EmptySequence("empty".into()));
    assert_eq!(error.to_string(), "sequence `empty` has no scenes");
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let other: Arc<dyn Scene> = Arc::new(
        SceneBuilder::new(
            "wide",
            Rect::new(0.0, 0.0, 400.0, 100.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .build()
        .unwrap()
        .output,
    );
    let Err(error) = SequenceBuilder::new("dimensions")
        .scene(first.clone())
        .scene(other)
        .build()
    else {
        panic!("different view boxes accepted")
    };
    assert_eq!(
        error,
        BuildError::ViewBoxMismatch {
            first: "first".into(),
            scene: "wide".into()
        }
    );
    assert_eq!(
        error.to_string(),
        "`wide` uses a different viewBox than `first`"
    );
    let second = moving(&registry, &theme, "second", 61.0, 100.0);
    let chain = || {
        SequenceBuilder::new("joined")
            .scene(first.clone())
            .scene(second.clone())
    };
    let Err(error) = chain().on_mismatch(MismatchPolicy::Error).build() else {
        panic!("mismatch accepted")
    };
    assert_eq!(
        error.to_string(),
        "`first` → `second`: exit and entry states differ (1 difference(s))"
    );
    let BuildError::StateMismatch {
        from,
        to,
        differences,
    } = error
    else {
        panic!("wrong error")
    };
    assert_eq!((from.as_str(), to.as_str()), ("first", "second"));
    assert_eq!(differences[0].instance, "marker");
    assert_eq!(differences[0].kind, DifferenceKind::Position);
    let Err(BuildError::DeniedWarnings(warnings)) = chain().deny_warnings().build() else {
        panic!("warnings accepted")
    };
    assert_eq!(warnings[0].code, DiagnosticCode::StateMismatch);
    assert_eq!(warnings[0].location.scene.as_deref(), Some("first→second"));
    let joined = chain()
        .tolerance(1.0)
        .on_mismatch(MismatchPolicy::Error)
        .build()
        .unwrap();
    assert_eq!(joined.diagnostics, []);
    assert_eq!(joined.output.duration(), Duration::from_secs(4));
    assert_eq!(joined.output.joins(), [Join::Matched]);
    let faded = chain()
        .on_mismatch(MismatchPolicy::Fade(Fade {
            duration: Duration::from_millis(250),
            ..Fade::default()
        }))
        .build()
        .unwrap();
    assert_eq!(faded.output.offsets(), [0.0, 2.25]);
    assert_eq!(faded.output.duration(), Duration::from_millis(4250));
}

#[test]
fn diagnostics_format_locations_and_filter_severity() {
    let warning = Diagnostic {
        code: DiagnosticCode::PropertyConflict,
        severity: Severity::Warning,
        message: "Overlapping motion".into(),
        location: Location {
            scene: Some("pour".into()),
            instance: Some("vessel".into()),
            asset: Some("jar".into()),
            time: Some((0.125, 1.5)),
        },
    };
    let note = Diagnostic {
        code: DiagnosticCode::Animation,
        severity: Severity::Note,
        message: "Motion completed".into(),
        location: Location::default(),
    };
    assert_eq!(
        warning.to_string(),
        "warning[PropertyConflict] pour vessel jar @0.12–1.50s: Overlapping motion"
    );
    assert_eq!(note.to_string(), "note[Animation]: Motion completed");
    let built = Built {
        output: (),
        diagnostics: vec![note.clone(), warning.clone()],
    };
    assert_eq!(
        built.with_severity(Severity::Warning).collect::<Vec<_>>(),
        [&warning]
    );
    assert_eq!(
        built.with_severity(Severity::Note).collect::<Vec<_>>(),
        [&note]
    );
    let encoded = serde_json::to_value(&warning).unwrap();
    assert_eq!(encoded["code"], "property-conflict");
    assert_eq!(encoded["severity"], "warning");
    assert_eq!(serde_json::to_value(&note).unwrap()["location"], json!({}));
}

#[test]
fn registry_replacement_and_sorted_inventory_resolve_current_assets() {
    let mut registry = Registry::empty();
    assert!(registry.asset("missing").is_none());
    assert!(registry.animation("missing").is_none());
    registry.register_asset("zebra", SvgAsset::parse(MARKER).unwrap());
    registry.register_asset("alpha", SvgAsset::parse(MARKER).unwrap());
    registry.register_asset(
        "zebra",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 20"><circle r="5"/></svg>"#,
        )
        .unwrap(),
    );
    let assets: Vec<_> = registry
        .assets()
        .map(|(name, asset)| (name, asset.info().view_box.width))
        .collect();
    assert_eq!(assets, [("alpha", 10.0), ("zebra", 30.0)]);
    assert_eq!(
        registry.asset("zebra").unwrap().info().view_box.height,
        20.0
    );
    let standard = Registry::standard();
    let animations: Vec<_> = standard.animations().map(|(name, _)| name).collect();
    assert!(animations.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(animations.contains(&"move"));
    assert!(
        standard
            .animation("move")
            .unwrap()
            .params()
            .iter()
            .any(|parameter| parameter.name == "to")
    );
}

#[test]
fn sequence_frames_switch_joined_scenes_and_crossfade_mismatches() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let second = moving(&registry, &theme, "second", 60.0, 100.0);
    let third = moving(&registry, &theme, "third", 30.0, 80.0);
    let sequence = SequenceBuilder::new("procedure")
        .scene(first)
        .scene(second)
        .scene(third)
        .on_mismatch(MismatchPolicy::Fade(Fade {
            duration: Duration::from_millis(500),
            easing: svgoat::Easing::Linear,
        }))
        .build()
        .unwrap()
        .output;
    for (time, opacities) in [
        (0.0, ["1", "0", "0"]),
        (1.9, ["1", "0", "0"]),
        (2.0, ["0", "1", "0"]),
        (4.25, ["0", "0.5", "0.5"]),
        (4.5, ["0", "0", "1"]),
        (6.5, ["0", "0", "1"]),
    ] {
        let output =
            svgoat::compile::frame(sequence.timeline(), time, &svgoat::RenderCtx::default())
                .into_string();
        let document = roxmltree::Document::parse(&output).unwrap();
        for (index, expected) in opacities.into_iter().enumerate() {
            let identity = format!("svgoat-s{index}");
            let group = document
                .descendants()
                .find(|node| node.attribute("id") == Some(identity.as_str()))
                .unwrap();
            assert_eq!(
                group.attribute("opacity").unwrap_or("1"),
                expected,
                "scene {index} at {time}"
            );
        }
    }
}

#[test]
fn sequence_preserves_pattern_definitions_and_their_references() {
    let (registry, theme) = fixture();
    let mut specification = theme.spec().clone();
    specification.roles.get_mut("ink").unwrap().pattern = Some(svgoat::theme::Pattern::Dots);
    let theme = Theme::new(specification).unwrap();
    let sequence = SequenceBuilder::new("patterned")
        .scene(moving(&registry, &theme, "first", 20.0, 60.0))
        .scene(moving(&registry, &theme, "second", 60.0, 100.0))
        .build()
        .unwrap()
        .output;
    let output = sequence.render(&svgoat::RenderCtx::default()).into_string();
    let document = roxmltree::Document::parse(&output).unwrap();
    let patterns: Vec<_> = document
        .descendants()
        .filter(|node| node.has_tag_name("pattern"))
        .collect();
    assert_eq!(patterns.len(), 2);
    for index in 0..2 {
        let identity = format!("svgoat-patterned--s{index}-{}", Theme::pattern_id("ink"));
        assert_eq!(
            patterns
                .iter()
                .filter(|pattern| pattern.attribute("id") == Some(identity.as_str()))
                .count(),
            1
        );
        let reference = format!("url(#{identity})");
        let marker_identity = format!("svgoat-patterned--s{index}-marker");
        let marker = document
            .descendants()
            .find(|node| node.attribute("id") == Some(marker_identity.as_str()))
            .unwrap();
        assert!(
            marker
                .descendants()
                .any(|node| node.attribute("fill") == Some(reference.as_str()))
        );
    }
}
