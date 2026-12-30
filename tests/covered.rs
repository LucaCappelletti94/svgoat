//! A drawing over what the viewer must read of another raises `Covered`.

use core::time::Duration;
use svgoat_test_support::theme::MECHANICS;

use svgoat::asset::AssetError;
use svgoat::{
    Allowances, AnimError, Animation, AnimationContext, BuildError, Built, DiagnosticCode,
    InstanceSpec, Overlay, ParamSpec, Params, Point, Rect, Registry, Requirements, Scene,
    SceneBuilder, StandardScene, SvgAsset, TargetReq, Theme,
};

const TUBE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-24 -104 48 108">
<path d="M-20 -100L-20 -20Q-20 0 0 0Q20 0 20 -20L20 -100" fill="none" stroke="role:ink" stroke-width="4"/>
<g id="read-code"><rect x="-10" y="-70" width="20" height="20" fill="role:ink"/>
<rect x="-7" y="-67" width="6" height="6" fill="role:paper"/><rect x="1" y="-67" width="6" height="6" fill="role:paper"/></g>
<circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const ROD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-4 -120 8 120">
<rect x="-4" y="-120" width="8" height="120" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const PLATE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-60 -4 120 8">
<rect x="-60" y="-4" width="120" height="8" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const FRAME: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-16 -16 32 32">
<rect x="-14" y="-14" width="28" height="28" fill="none" stroke="role:ink" stroke-width="2"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#;

const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <defs><path id="inside" d="M4 -40H36V56H4Z"/></defs>
  <rect x="2" y="10" width="36" height="48" fill="role:paper" stroke="role:ink"/>
  <rect id="read-code" x="12" y="14" width="16" height="12" fill="role:ink"/>
  <g id="front"><rect x="2" y="30" width="36" height="28" fill="role:paper" stroke="role:ink"/></g>
  <circle id="anchor-inside" cx="20" cy="56" r="1"/>
</svg>"#;

const PEBBLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20">
  <rect width="10" height="20" fill="role:ink"/>
</svg>"#;

/// Where the foot of the tube stands, the code standing from 160 to 180 down and 110 to 130
/// across.
const FOOT: [f64; 2] = [120.0, 230.0];

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, drawing) in [
        ("tube", TUBE),
        ("rod", ROD),
        ("plate", PLATE),
        ("frame", FRAME),
        ("jar", JAR),
        ("pebble", PEBBLE),
        (
            "front-jar",
            &JAR.replace(
                r#"<rect id="read-code" x="12" y="14" width="16" height="12" fill="role:ink"/>
  <g id="front">"#,
                r#"<g id="front"><rect id="read-code" x="12" y="14" width="16" height="12" fill="role:ink"/>"#,
            ),
        ),
        (
            "filled-jar",
            &JAR.replace(
                r#"<g id="front">"#,
                r#"<g id="part-liquid"><rect x="4" y="20" width="32" height="36" fill="role:ink"/></g><g id="front">"#,
            ),
        ),
    ] {
        registry.register_asset(name, SvgAsset::parse(drawing).expect("The drawing parses."));
    }
    registry
}

/// A scene of 1.4 s in a frame of 240 units, the rod hanging over the mouth of the tube and
/// going down 60 units from 0.3 s to 1.0 s, its lower end passing the code, with `drawn` in the
/// order they are drawn.
fn coded<'a>(
    registry: &'a Registry,
    theme: &'a Theme,
    drawn: impl IntoIterator<Item = InstanceSpec>,
) -> SceneBuilder<'a> {
    let mut scene = SceneBuilder::new(
        "coded",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(1.4),
        registry,
        theme,
    );
    for instance in drawn {
        scene = scene.instance_spec(instance);
    }
    scene.step(
        "tween",
        &["rod"],
        0.3,
        1.0,
        Params::new().with("translate", [0.0, 60.0]),
    )
}

fn tube() -> InstanceSpec {
    InstanceSpec::scene("tube", "tube", FOOT)
}

fn rod() -> InstanceSpec {
    InstanceSpec::scene("rod", "rod", [FOOT[0], 124.0])
}

fn plate() -> InstanceSpec {
    InstanceSpec::scene("plate", "plate", [FOOT[0], FOOT[1] - 64.0])
}

/// Message, instance and seconds of every `Covered` diagnostic of `built`.
fn covered(built: &Built<StandardScene>) -> Vec<(&str, &str, (f64, f64))> {
    built
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == DiagnosticCode::Covered)
        .map(|diagnostic| {
            (
                diagnostic.message.as_str(),
                diagnostic.location.instance.as_deref().unwrap_or_default(),
                diagnostic.location.time.unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn a_rod_going_down_over_a_code_raises_covered_from_where_it_reaches_the_code() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(&registry, &theme, [tube(), rod()]).build().unwrap();
    let raised = covered(&built);
    let [(message, instance, (from, to))] = raised.as_slice() else {
        panic!("{raised:?}");
    };
    assert_eq!(
        (*message, *instance),
        (
            "rod covers up to 40 % of read mark `code` for 0.67 s, over the allowance of 5 % for 0.10 s",
            "tube"
        )
    );
    assert!(
        (from - 22.0 / 30.0).abs() < 1e-9 && (to - 1.4).abs() < 1e-9,
        "{raised:?}"
    );
}

#[test]
fn a_plate_standing_on_a_code_raises_covered_for_the_whole_scene() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(&registry, &theme, [rod(), tube(), plate()])
        .build()
        .unwrap();
    assert_eq!(
        covered(&built),
        [(
            "plate covers up to 40 % of read mark `code` for 1.40 s, over the allowance of 5 % for 0.10 s",
            "tube",
            (0.0, 1.4)
        )]
    );
}

#[test]
fn a_rod_drawn_under_the_code_raises_nothing() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(&registry, &theme, [rod(), tube()]).build().unwrap();
    assert_eq!(covered(&built), []);
}

#[test]
fn an_outline_whose_box_holds_the_code_raises_nothing() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(
        &registry,
        &theme,
        [
            rod(),
            tube(),
            InstanceSpec::scene("frame", "frame", [120.0, 170.0]),
        ],
    )
    .build()
    .unwrap();
    assert_eq!(covered(&built), []);
}

#[test]
fn an_instance_that_may_cover_the_code_raises_nothing() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(&registry, &theme, [rod(), tube(), plate().covers("tube")])
        .build()
        .unwrap();
    assert_eq!(covered(&built), []);
    let unknown = coded(&registry, &theme, [rod(), tube(), plate().covers("vial")]).build();
    assert!(
        matches!(
            &unknown,
            Err(BuildError::UnknownCovered { instance, covered, .. })
                if instance == "plate" && covered == "vial"
        ),
        "{:?}",
        unknown.err()
    );
}

#[test]
fn translucent_paint_covers_once_its_layers_stack_to_half() {
    let mut registry = registry();
    let faint = PLATE.replace(
        r#"fill="role:ink"/>"#,
        r#"fill="role:ink" fill-opacity="0.4"/>"#,
    );
    registry.register_asset("faint", SvgAsset::parse(&faint).unwrap());
    let doubled = faint.replace(
        "<circle",
        r#"<rect x="-60" y="-4" width="120" height="8" fill="role:ink" fill-opacity="0.4"/><circle"#,
    );
    registry.register_asset("doubled", SvgAsset::parse(&doubled).unwrap());
    let theme = MECHANICS.build();
    let laid = |asset: &str| {
        let built = coded(
            &registry,
            &theme,
            [
                rod(),
                tube(),
                InstanceSpec::scene("plate", asset, [FOOT[0], FOOT[1] - 64.0]),
            ],
        )
        .build()
        .unwrap();
        covered(&built).len()
    };
    assert_eq!(laid("faint"), 0);
    assert_eq!(laid("doubled"), 1);
}

#[test]
fn a_cover_raises_covered_only_past_the_allowed_share() {
    let mut registry = registry();
    let square = |side: f64| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}"><rect width="{side}" height="{side}" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#
        )
    };
    registry.register_asset("graze", SvgAsset::parse(&square(4.0)).unwrap());
    registry.register_asset("patch", SvgAsset::parse(&square(6.0)).unwrap());
    let theme = MECHANICS.build();
    let laid = |asset: &str| {
        let built = coded(
            &registry,
            &theme,
            [
                rod(),
                tube(),
                InstanceSpec::scene("square", asset, [110.0, 160.0]),
            ],
        )
        .build()
        .unwrap();
        covered(&built).len()
    };
    assert_eq!(laid("graze"), 0);
    assert_eq!(laid("patch"), 1);
}

#[test]
fn a_sweep_raises_covered_only_past_the_allowed_time() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let swept = |seconds: f64| {
        let built = SceneBuilder::new(
            "swept",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(3),
            &registry,
            &theme,
        )
        .instance_spec(tube())
        .instance_spec(InstanceSpec::scene("rod", "rod", [-10.0, 200.0]))
        .step(
            "tween",
            &["rod"],
            0.5,
            0.5 + seconds,
            Params::new()
                .with("translate", [260.0, 0.0])
                .with("easing", "linear"),
        )
        .build()
        .unwrap();
        covered(&built).len()
    };
    assert_eq!(swept(0.2), 0);
    assert_eq!(swept(2.0), 1);
}

#[test]
fn stated_allowances_replace_the_cover_defaults() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = coded(&registry, &theme, [rod(), tube(), plate()])
        .allowances(Allowances {
            cover_share: 0.5,
            ..Allowances::default()
        })
        .build()
        .unwrap();
    assert_eq!(covered(&built), []);
    let built = coded(&registry, &theme, [rod(), tube(), plate()])
        .allowances(Allowances {
            cover_time: Duration::from_secs(2),
            ..Allowances::default()
        })
        .build()
        .unwrap();
    assert_eq!(covered(&built), []);
}

#[test]
fn the_line_reading_a_code_raises_nothing_and_the_same_motion_otherwise_does() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let read = |animation: &str, targets: &[&str], params: Params| {
        let built = SceneBuilder::new(
            "read",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(2),
            &registry,
            &theme,
        )
        .instance_spec(tube())
        .scene("line", "scan-line", [120.0, 162.0])
        .scene("bracket", "scan-bracket", [104.0, 154.0])
        .step(animation, targets, 0.2, 1.6, params)
        .build()
        .unwrap();
        covered(&built)
            .into_iter()
            .map(|(message, ..)| message.split_once(" covers").unwrap().0.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        read(
            "read-code",
            &["line", "bracket"],
            Params::new().with("travel", 16.0)
        ),
        [] as [&str; 0]
    );
    assert_eq!(
        read(
            "tween",
            &["line"],
            Params::new().with("translate", [0.0, 16.0])
        ),
        ["line"]
    );
}

#[test]
fn contents_cover_a_code_behind_the_front_of_their_container_and_never_one_in_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let held = |jar: &str| {
        let built = SceneBuilder::new(
            "held",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .scene("jar", jar, [120.0, 200.0])
        .instance_spec(InstanceSpec::scene("pebble", "pebble", [0.0, -30.0]).inside("jar"))
        .build()
        .unwrap();
        covered(&built)
            .into_iter()
            .map(|(message, instance, _)| (message.to_owned(), instance.to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        held("jar"),
        [(
            "pebble covers up to 60 % of read mark `code` for 1.00 s, over the allowance of 5 % for 0.10 s"
                .to_owned(),
            "jar".to_owned()
        )]
    );
    assert_eq!(held("front-jar"), []);
}

#[test]
fn the_liquid_of_its_own_container_covers_a_code_behind_it() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let built = SceneBuilder::new(
        "filled",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .scene("jar", "filled-jar", [120.0, 200.0])
    .build()
    .unwrap();
    let raised = covered(&built);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert!(
        raised[0].0.starts_with("jar covers up to 50 %"),
        "{raised:?}"
    );
}

#[test]
fn a_shipped_code_label_raises_covered_while_coded_and_never_while_blank() {
    let (registry, theme) = (registry(), MECHANICS.build());
    for label in ["qr-label", "barcode-label", "data-matrix-label"] {
        let laid = |state: &str| {
            let built = SceneBuilder::new(
                "labelled",
                Rect::new(0.0, 0.0, 240.0, 240.0),
                Duration::from_secs(1),
                &registry,
                &theme,
            )
            .instance_spec(
                InstanceSpec::scene("label", label, [120.0, 120.0])
                    .scale(4.0)
                    .state(state),
            )
            .scene("plate", "plate", [120.0, 120.0])
            .build()
            .unwrap();
            covered(&built)
                .into_iter()
                .map(|(message, instance, _)| {
                    (
                        message.split_once(" of read mark").unwrap().0.to_owned(),
                        instance.to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(laid("blank"), [], "{label}");
        let raised = laid("coded");
        assert_eq!(raised.len(), 1, "{label} {raised:?}");
        assert!(raised[0].0.starts_with("plate covers up to "), "{label}");
        assert_eq!(raised[0].1, "label", "{label}");
    }
}

#[test]
fn a_read_mark_that_draws_nothing_raises_nothing() {
    for mark in [
        r#"<g id="read-code"/>"#,
        r#"<line id="read-code" x1="-10" y1="-60" x2="10" y2="-60" stroke="role:ink"/>"#,
    ] {
        let mut registry = registry();
        let drawing = TUBE.replace(r#"<g id="read-code">"#, &format!(r#"{mark}<g id="code">"#));
        registry.register_asset("tube", SvgAsset::parse(&drawing).unwrap());
        let theme = MECHANICS.build();
        let built = coded(&registry, &theme, [tube(), plate(), rod()])
            .build()
            .unwrap();
        assert_eq!(covered(&built), [], "{mark}");
    }
}

#[test]
fn a_sloshing_liquid_covers_a_code_behind_it() {
    let drawing = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="32" height="52"/></clipPath></defs>
<rect x="2" y="2" width="36" height="56"/>
<rect id="read-code" x="12" y="36" width="16" height="12" fill="role:ink" stroke="none"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="30" width="32" height="26" fill="slot:liquid" stroke="none"/></g></g>
</svg>"#;
    let mut registry = Registry::standard();
    registry.register_asset("sloshing", SvgAsset::parse(drawing).unwrap());
    let theme = MECHANICS.build();
    let built = SceneBuilder::new(
        "sloshing",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(InstanceSpec::scene("jar", "sloshing", [120.0, 200.0]).slot("liquid", "ink"))
    .step(
        "move",
        &["jar"],
        0.2,
        0.4,
        Params::new().with("by", [30.0, 0.0]),
    )
    .build()
    .unwrap();
    assert!(built.output.timeline().tracks["jar--surface-liquid"].reshapes());
    let raised = covered(&built);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert!(
        raised[0].0.starts_with("jar covers up to 100 %"),
        "{raised:?}"
    );
}

#[test]
fn a_clip_the_check_cannot_read_leaves_the_paint_it_confines_whole() {
    let sliver = |clip: &str| {
        PLATE.replace(
            r#"<rect x="-60""#,
            &format!(r#"<defs><clipPath id="sliver"{clip}</clipPath></defs><rect clip-path="url(#sliver)" x="-60""#),
        )
    };
    let raised = |drawing: &str| {
        let mut registry = registry();
        registry.register_asset("plate", SvgAsset::parse(drawing).unwrap());
        let theme = MECHANICS.build();
        let built = coded(&registry, &theme, [rod(), tube(), plate()])
            .build()
            .unwrap();
        covered(&built)
            .into_iter()
            .map(|(message, _, _)| message.split_once(" of read mark").unwrap().0.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        raised(&sliver(r#"><rect x="-60" y="-4" width="10" height="8"/>"#)),
        Vec::<String>::new()
    );
    for unread in [
        r#" clipPathUnits="objectBoundingBox"><rect width="0.08" height="1"/>"#,
        r#"><text x="-60" y="4">a</text>"#,
    ] {
        assert_eq!(
            raised(&sliver(unread)),
            ["plate covers up to 40 %"],
            "{unread}"
        );
    }
}

struct Cover;

impl Animation for Cover {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("item")])
    }
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        context.overlay(Overlay::asset("plate", Point::new(0.0, -60.0)).on(0));
        Ok(())
    }
}

#[test]
fn a_connector_across_a_code_raises_covered() {
    let (registry, theme) = (registry(), MECHANICS.build());
    let joined = |height: f64| {
        let built = coded(
            &registry,
            &theme,
            [
                rod(),
                tube(),
                InstanceSpec::scene("west", "frame", [20.0, height]),
                InstanceSpec::scene("east", "frame", [220.0, height]),
            ],
        )
        .step(
            "connect",
            &["west", "east"],
            0.0,
            1.4,
            Params::new()
                .with("start-width", 24.0)
                .with("end-width", 24.0)
                .with("draw", 0.0)
                .with("fade", 0.0),
        )
        .build()
        .unwrap();
        covered(&built)
            .into_iter()
            .map(|(message, instance, time)| (message.to_owned(), instance.to_owned(), time))
            .collect::<Vec<_>>()
    };
    let raised = joined(170.0);
    let [(message, instance, (from, to))] = raised.as_slice() else {
        panic!("{raised:?}");
    };
    assert!(message.contains("read mark `code`"), "{message}");
    assert_eq!(instance, "tube");
    assert!(*from < 1e-9 && (to - 1.4).abs() < 1e-9, "{raised:?}");
    assert_eq!(joined(40.0), []);
}

#[test]
fn an_overlay_over_a_code_raises_covered_naming_the_overlay() {
    let mut registry = registry();
    registry.register_animation("cover", Cover);
    let theme = MECHANICS.build();
    let built = coded(&registry, &theme, [rod(), tube()])
        .step("cover", &["tube"], 0.0, 1.4, Params::new())
        .build()
        .unwrap();
    let raised = covered(&built);
    let [(message, "tube", _)] = raised.as_slice() else {
        panic!("{raised:?}");
    };
    assert!(
        message.starts_with("overlay `cover:tube:1` covers up to 40 %"),
        "{message}"
    );
}

#[test]
fn a_drawing_lists_its_read_marks_and_refuses_a_repeated_one() {
    let tube = SvgAsset::parse(TUBE).unwrap();
    assert_eq!(svgoat::Asset::info(&tube).reads, ["code"]);
    let repeated = TUBE.replace(
        r#"<circle id="anchor-origin""#,
        r#"<rect id="read-code" width="2" height="2"/><circle id="anchor-origin""#,
    );
    assert_eq!(
        SvgAsset::parse(&repeated).err(),
        Some(AssetError::Duplicate {
            kind: "read",
            name: "code".to_owned()
        })
    );
}
