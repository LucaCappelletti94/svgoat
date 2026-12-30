//! Placeholders fitted to their room, and places given by the anchors of other instances.

use std::time::Duration;
use svgoat_test_support::theme::DEFAULT as THEME;

use serde_json::json;
use svgoat::{
    AnchorPoint, Bodies, BuildError, CameraError, Cast, Composite, CompositeStep, Fill, Fit,
    FitError, Fracture, Grains, InstanceSpec, Lack, Light, Measured, Mechanics, ParamValue, Params,
    Placeholder, PlacingError, Point, Position, Rect, Registry, RenderCtx, Scene, SceneBuilder,
    SceneSpec, StandardScene, StepSpec, SvgAsset,
};

/// A vial `height` high standing on its origin, its hinge at the right end of its rim, with a
/// `lid` part carrying a `knob`.
fn vial(height: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -{height} 40 {height}">
  <rect x="-20" y="-{height}" width="40" height="{height}" fill="role:ink"/>
  <g id="part-lid"><rect x="-10" y="-{height}" width="20" height="10" fill="role:paper"/>
    <circle id="anchor-knob" cx="0" cy="-{height}" r="1"/></g>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
  <circle id="anchor-hinge" cx="20" cy="-{height}" r="1"/>
</svg>"#
    )
}

const CAP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-40 -10 40 10">
  <rect x="-40" y="-10" width="40" height="10" fill="role:ink"/>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
  <circle id="anchor-tip" cx="-40" cy="-10" r="1"/>
</svg>"#;

const PLAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <rect x="0" y="0" width="40" height="60" fill="role:ink"/>
</svg>"#;

/// A box with a mouth, an inside and an anchor on its floor away from the middle.
const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
  <path d="M0 0V60H60V0" fill="none" stroke="role:ink"/>
  <rect id="inside" x="2" y="2" width="56" height="56"/>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
  <circle id="anchor-mouth" cx="30" cy="0" r="1"/>
  <circle id="anchor-inside" cx="30" cy="30" r="1"/>
  <circle id="anchor-corner" cx="45" cy="50" r="1"/>
</svg>"#;

const GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-2 -2 4 4">
  <circle cx="0" cy="0" r="2" fill="role:ink"/>
  <circle id="anchor-origin" cx="0" cy="0" r="1"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, svg) in [
        ("short-vial", vial(60)),
        ("tall-vial", vial(90)),
        ("cap", CAP.to_owned()),
        ("plain", PLAIN.to_owned()),
        ("box", BOX.to_owned()),
        ("grain", GRAIN.to_owned()),
    ] {
        registry.register_asset(name, SvgAsset::parse(&svg).unwrap());
    }
    registry
}

fn hinge() -> AnchorPoint {
    AnchorPoint::new("vial", "hinge")
}

fn cast(vial: &str) -> Cast {
    Cast::new().fill("vial", vial).fill("cap", "cap")
}

fn open_vial() -> InstanceSpec {
    InstanceSpec::placeholder("vial", "vial", [120.0, 200.0])
}

fn step(animation: &str, target: &str, (start, end): (f64, f64), params: Params) -> StepSpec {
    StepSpec {
        animation: animation.to_owned(),
        targets: vec![target.to_owned()],
        params,
        start,
        end,
        aesthetic: false,
        characters: None,
    }
}

fn build_with(
    registry: &Registry,
    instances: Vec<InstanceSpec>,
    steps: Vec<StepSpec>,
    cast: &Cast,
) -> Result<StandardScene, BuildError> {
    let theme = THEME.build();
    let mut builder =
        SceneBuilder::new("close", VIEW, Duration::from_secs(2), registry, &theme).cast(cast);
    for instance in instances {
        builder = builder.instance_spec(instance);
    }
    for step in steps {
        builder = builder.step_spec(step);
    }
    builder.build().map(|built| built.output)
}

fn build(
    instances: Vec<InstanceSpec>,
    steps: Vec<StepSpec>,
    cast: &Cast,
) -> Result<StandardScene, BuildError> {
    build_with(&registry(), instances, steps, cast)
}

fn svg(scene: &StandardScene) -> String {
    scene.render(&RenderCtx::default()).to_string()
}

/// Where the origin of `id` lies at the start and at the end.
fn origins(scene: &StandardScene, id: &str) -> [Point; 2] {
    [scene.entry_state(), scene.exit_state()].map(|state| {
        let instance = &state.instances[id];
        Point::new(instance.x, instance.y)
    })
}

fn assert_at(found: Point, x: f64, y: f64) {
    assert!(
        found.distance(Point::new(x, y)) < 1e-6,
        "{found:?} is not at {x}, {y}"
    );
}

#[test]
fn a_cap_starts_and_ends_on_the_rim_of_whatever_vial_fills_the_placeholder() {
    let away = Params::new().with("to", [300.0, 100.0]);
    let back = Params::new().with("to", hinge());
    for (drawing, fit, rim) in [
        ("short-vial", None, 140.0),
        ("tall-vial", None, 110.0),
        ("short-vial", Some(Fit::height(120.0)), 80.0),
        ("tall-vial", Some(Fit::height(120.0)), 80.0),
    ] {
        let mut vial = open_vial();
        vial.fit = fit;
        let cap = InstanceSpec::placeholder("cap", "cap", hinge());
        let steps = vec![
            step("move", "cap", (0.0, 0.8), away.clone()),
            step("move", "cap", (1.0, 1.8), back.clone()),
        ];
        let scene = build(vec![vial, cap], steps, &cast(drawing)).unwrap();
        for state in [scene.entry_state(), scene.exit_state()] {
            let [vial, cap] = ["vial", "cap"].map(|id| state.instances[id].bounds);
            assert!((vial.y - rim).abs() < 1e-6, "{drawing}");
            assert!((cap.y + cap.height - vial.y).abs() < 1e-6, "{drawing}");
            assert!((cap.x + cap.width - vial.x - vial.width).abs() < 1e-6);
        }
    }
}

#[test]
fn a_fit_of_the_size_a_drawing_has_renders_it_as_without() {
    let plain = build(vec![open_vial()], vec![], &cast("short-vial")).unwrap();
    for fit in [Fit::height(60.0), Fit::width(40.0), Fit::within(40.0, 60.0)] {
        let fitted = build(vec![open_vial().fit(fit)], vec![], &cast("short-vial")).unwrap();
        assert_eq!(svg(&fitted), svg(&plain));
    }
}

#[test]
fn a_fit_keeps_proportions_takes_the_tighter_side_and_multiplies_with_scale() {
    for (fit, scale, expected) in [
        (Fit::within(20.0, 600.0), 1.0, 0.5),
        (Fit::within(400.0, 90.0), 1.0, 1.5),
        (Fit::height(120.0), 0.5, 1.0),
    ] {
        let vial = open_vial().fit(fit).scale(scale);
        let scene = build(vec![vial], vec![], &cast("short-vial")).unwrap();
        let state = &scene.entry_state().instances["vial"];
        assert!((state.scale_x - expected).abs() < 1e-9);
        assert!((state.scale_y - expected).abs() < 1e-9);
        assert_at(Point::new(state.x, state.y), 120.0, 200.0);
    }
}

#[test]
fn a_part_and_another_view_come_out_at_the_scale_of_the_drawing_measured() {
    let cast = Cast::new().fill("vial", Fill::new("tall-vial").view("open", "short-vial"));
    let shown = |placeholder: Placeholder, fit: Fit| {
        let vial = InstanceSpec::placeholder("vial", placeholder, [120.0, 200.0]).fit(fit);
        let scene = build(vec![vial], vec![], &cast).unwrap();
        scene.entry_state().instances["vial"].scale_x
    };
    let whole = Placeholder::new("vial");
    let open = || Placeholder::new("vial").view("open");
    let near = |found: f64, expected: f64| assert!((found - expected).abs() < 1e-9, "{found}");
    near(shown(whole.clone(), Fit::height(180.0)), 2.0);
    near(shown(whole.part("lid"), Fit::height(180.0)), 2.0);
    near(shown(open(), Fit::height(180.0)), 3.0);
    let main = Fit::height(180.0).measured(Measured::Main);
    near(shown(open(), main), 2.0);
    let view = Fit::height(180.0).measured(Measured::View("open".to_owned()));
    near(shown(Placeholder::new("vial"), view), 3.0);
}

#[test]
fn a_fit_that_gives_no_size_fails_naming_the_instance() {
    let failed = |instance: InstanceSpec| build(vec![instance], vec![], &cast("short-vial"));
    let expected = |error| {
        Err::<(), _>(BuildError::Fit {
            scene: "close".to_owned(),
            instance: "vial".to_owned(),
            error,
        })
    };
    let drawn = InstanceSpec::scene("vial", "short-vial", [120.0, 200.0]);
    for (instance, error) in [
        (open_vial().fit(Fit::default()), FitError::Empty),
        (
            open_vial().fit(Fit::height(0.0)),
            FitError::NotPositive(0.0),
        ),
        (
            open_vial().fit(Fit::within(20.0, f64::INFINITY)),
            FitError::NotPositive(f64::INFINITY),
        ),
        (drawn.fit(Fit::height(60.0)), FitError::NotOpen),
    ] {
        assert_eq!(failed(instance).map(drop), expected(error));
    }
}

#[test]
fn a_continued_instance_keeps_the_size_and_place_it_had() {
    let (registry, theme, cast) = (registry(), THEME.build(), cast("tall-vial"));
    let first = build(
        vec![
            open_vial().fit(Fit::height(120.0)),
            InstanceSpec::placeholder("cap", "cap", hinge()),
        ],
        vec![],
        &cast,
    )
    .unwrap();
    let second = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .cast(&cast)
        .continues(&first)
        .build()
        .unwrap()
        .output;
    for id in ["vial", "cap"] {
        let [before, after] =
            [first.exit_state(), second.entry_state()].map(|state| &state.instances[id]);
        assert_eq!(before.bounds, after.bounds, "{id}");
    }
}

#[test]
fn an_anchor_is_taken_where_the_instance_is_posed_as_the_step_starts() {
    let steps = vec![
        step(
            "move",
            "vial",
            (0.0, 0.5),
            Params::new().with("by", [50.0, 0.0]),
        ),
        step(
            "move",
            "cap",
            (0.5, 1.0),
            Params::new().with("to", hinge().by([0.0, -40.0])),
        ),
        step(
            "move",
            "vial",
            (1.0, 1.5),
            Params::new().with("by", [70.0, 0.0]),
        ),
    ];
    let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
    let scene = build(vec![open_vial(), cap], steps, &cast("short-vial")).unwrap();
    assert_at(origins(&scene, "cap")[1], 190.0, 100.0);
}

#[test]
fn an_offset_at_an_anchor_brings_the_origin_there() {
    let steps = vec![
        step(
            "move",
            "cap",
            (0.0, 0.5),
            Params::new().with("by", [30.0, 10.0]),
        ),
        step("move", "cap", (0.5, 1.0), Params::new().with("by", hinge())),
    ];
    let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
    let scene = build(vec![open_vial(), cap], steps, &cast("tall-vial")).unwrap();
    assert_at(origins(&scene, "cap")[1], 140.0, 110.0);
}

#[test]
fn an_anchor_is_read_in_the_units_of_what_carries_the_target() {
    let base = InstanceSpec::scene("base", "plain", [200.0, 50.0]).scale(2.0);
    let cap = InstanceSpec::scene("cap", "cap", hinge()).attach("base", "origin");
    let steps = vec![step(
        "move",
        "cap",
        (0.0, 1.0),
        Params::new().with("to", hinge()),
    )];
    let mut registry = registry();
    let anchored = PLAIN.replace(
        "</svg>",
        r#"<circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#,
    );
    registry.register_asset("plain", SvgAsset::parse(&anchored).unwrap());
    let instances = vec![base, open_vial(), cap];
    let scene = build_with(&registry, instances, steps, &cast("tall-vial")).unwrap();
    for origin in origins(&scene, "cap") {
        assert_at(origin, 140.0, 110.0);
    }
}

#[test]
fn an_instance_is_placed_by_its_own_anchors_on_each_axis() {
    for fit in [None, Some(Fit::width(80.0))] {
        let mut cap = InstanceSpec::placeholder("cap", "cap", hinge()).aligned_x("tip");
        cap.fit = fit;
        let scene = build(vec![open_vial(), cap], vec![], &cast("short-vial")).unwrap();
        let bounds = scene.entry_state().instances["cap"].bounds;
        assert!((bounds.x - 140.0).abs() < 1e-6);
        assert!((bounds.y + bounds.height - 140.0).abs() < 1e-6);
    }
    let cap = InstanceSpec::placeholder("cap", "cap", [100.0, 100.0]).aligned_y("tip");
    let scene = build(vec![cap], vec![], &cast("short-vial")).unwrap();
    assert_at(origins(&scene, "cap")[0], 100.0, 110.0);
}

#[test]
fn a_composite_names_the_anchors_of_its_roles_and_passes_those_of_its_caller() {
    let mut registry = registry();
    let to = |to: ParamValue, start: f64| CompositeStep {
        animation: "move".to_owned(),
        roles: vec!["lid".to_owned()],
        params: Params::new().with("to", to),
        start,
        end: start + 1.0,
    };
    let composite = Composite {
        roles: vec!["lid".to_owned(), "body".to_owned()],
        beats: 2.0,
        params: Params::new(),
        steps: vec![
            to("param:rest".into(), 0.0),
            to(AnchorPoint::new("body", "hinge").into(), 1.0),
        ],
    };
    registry.register_composite("close", composite);
    let mut close = step(
        "close",
        "cap",
        (0.0, 2.0),
        Params::new().with("rest", AnchorPoint::new("vial", "knob")),
    );
    close.targets.push("vial".to_owned());
    let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
    let instances = vec![open_vial(), cap];
    let scene = build_with(&registry, instances, vec![close], &cast("tall-vial")).unwrap();
    assert_at(origins(&scene, "cap")[1], 140.0, 110.0);
}

#[test]
fn a_modelled_instance_gives_its_anchors_where_its_bodies_lie() {
    let vial =
        InstanceSpec::placeholder("vial", "vial", [120.0, 100.0]).mechanics(Mechanics::default());
    let cap = InstanceSpec::placeholder("cap", "cap", [300.0, 60.0]);
    let steps = vec![
        step("release", "vial", (0.0, 0.0), Params::new()),
        step("move", "cap", (0.5, 1.0), Params::new().with("to", hinge())),
    ];
    let scene = build(vec![vial, cap], steps, &cast("short-vial")).unwrap();
    let fallen = scene.timeline().tracks["vial"].pose_at(0.5).translate_y;
    assert!(fallen > 100.0, "the vial falls only {fallen}");
    let cap = origins(&scene, "cap")[1];
    let expected = Point::new(140.0, 40.0 + fallen);
    assert!(
        cap.distance(expected) < 0.1,
        "{cap:?} is not at {expected:?}"
    );
}

#[test]
fn needs_lists_the_anchors_named_and_a_fill_without_them_fails_with_the_rest() {
    let cap = InstanceSpec::placeholder("cap", "cap", hinge()).aligned_x("tip");
    let steps = vec![step(
        "move",
        "cap",
        (0.0, 1.0),
        Params::new().with("to", AnchorPoint::new("vial", "knob")),
    )];
    let spec: SceneSpec = serde_json::from_value(json!({
        "id": "close",
        "view_box": VIEW,
        "duration": 2.0,
        "instances": [open_vial(), cap],
        "steps": steps,
    }))
    .unwrap();
    let needs = spec.needs(&registry()).unwrap();
    let anchors = |key: &str| {
        let anchors = &needs.placeholders[&Placeholder::new(key)].anchors;
        anchors.iter().cloned().collect::<Vec<_>>()
    };
    assert_eq!(anchors("vial"), ["hinge", "knob"]);
    assert_eq!(anchors("cap"), ["tip"]);
    let unmet = spec.unmet(&cast("plain"), &registry()).unwrap();
    let lacks: Vec<_> = unmet.into_iter().map(|unmet| unmet.lack).collect();
    assert_eq!(
        lacks,
        [
            Lack::Anchor("hinge".to_owned()),
            Lack::Anchor("knob".to_owned())
        ]
    );
}

#[test]
fn a_measured_view_the_fill_lacks_is_an_unmet_need() {
    let fit = Fit::height(60.0).measured(Measured::View("section".to_owned()));
    let error = build(vec![open_vial().fit(fit)], vec![], &cast("short-vial")).unwrap_err();
    let BuildError::UnmetNeeds { unmet, .. } = error else {
        panic!("{error}");
    };
    assert_eq!(unmet[0].lack, Lack::View("section".to_owned()));
}

#[test]
fn a_start_that_gives_no_place_fails_naming_the_instance() {
    let start = |instances| match build(instances, vec![], &cast("short-vial")) {
        Err(BuildError::Start {
            instance, error, ..
        }) => (instance, error),
        other => panic!("{:?}", other.map(drop)),
    };
    let at = |id: &str, anchor: AnchorPoint| InstanceSpec::placeholder(id, "vial", anchor);
    assert_eq!(
        start(vec![at("one", AnchorPoint::new("gone", "hinge"))]),
        ("one".to_owned(), PlacingError::Unknown("gone".to_owned()))
    );
    assert_eq!(
        start(vec![
            at("one", AnchorPoint::new("two", "hinge")),
            at("two", AnchorPoint::new("one", "hinge")),
        ]),
        ("two".to_owned(), PlacingError::Cycle("one".to_owned()))
    );
    assert_eq!(
        start(vec![
            open_vial().fixed(),
            InstanceSpec::placeholder("cap", "cap", hinge()),
        ]),
        ("cap".to_owned(), PlacingError::Apart("vial".to_owned()))
    );
}

#[test]
fn an_anchor_a_step_cannot_take_fails_naming_the_step_and_the_param() {
    let failed = |animation: &str, params: Params| {
        let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
        let steps = vec![step(animation, "cap", (0.0, 1.0), params)];
        let built = build(vec![open_vial(), cap], steps, &cast("short-vial"));
        built.map(drop).unwrap_err().to_string()
    };
    let gone = failed(
        "move",
        Params::new().with("to", AnchorPoint::new("gone", "a")),
    );
    assert_eq!(
        gone,
        "scene `close`: `move` in step 0: `to` names an anchor of unknown instance `gone`"
    );
    let lift = failed(
        "move",
        Params::new().with("by", [1.0, 0.0]).with("lift", hinge()),
    );
    assert_eq!(
        lift,
        "scene `close`: `move` in step 0: `lift` takes no anchor"
    );
    let several = failed(
        "move",
        Params::new().with("to", ParamValue::List(vec![hinge().into()])),
    );
    assert_eq!(
        several,
        "scene `close`: `move` in step 0: `to` takes no anchor"
    );
    let missing = AnchorPoint::new("cap", "nowhere");
    let scene_drawn = build(
        vec![open_vial(), InstanceSpec::scene("cap", "cap", [60.0, 60.0])],
        vec![step(
            "move",
            "vial",
            (0.0, 1.0),
            Params::new().with("to", missing),
        )],
        &cast("short-vial"),
    );
    assert_eq!(
        scene_drawn.map(drop).unwrap_err().to_string(),
        "scene `close`: `move` needs anchor `nowhere` on `cap`"
    );
}

#[test]
fn an_anchor_on_a_released_part_gives_no_place() {
    let release = Params::new().with("part", "lid").with("as", "lid");
    let knob = Params::new().with("to", AnchorPoint::new("vial", "knob"));
    let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
    let steps = vec![
        step("release", "vial", (0.5, 0.5), release),
        step("move", "cap", (1.0, 1.5), knob),
    ];
    let error = build(vec![open_vial(), cap], steps, &cast("short-vial"))
        .map(drop)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "scene `close`: `move` in step 1: `to` names an anchor of `vial`, which has come loose"
    );
}

#[test]
fn a_camera_travels_through_an_anchor() {
    let framed = |via: ParamValue| {
        let params = Params::new()
            .with("zoom", 2.0)
            .with("via", ParamValue::List(vec![via]));
        let steps = vec![step("camera", "vial", (0.0, 1.0), params)];
        svg(&build(vec![open_vial()], steps, &cast("tall-vial")).unwrap())
    };
    assert_eq!(framed(hinge().into()), framed([140.0, 110.0].into()));
    assert_ne!(framed(hinge().into()), framed([240.0, 110.0].into()));
}

#[test]
fn scene_files_write_fits_and_anchors_as_tables() {
    let written = json!({
        "id": "vial",
        "placeholder": "vial",
        "at": { "anchor": "stand/top", "by": [0.0, -40.0] },
        "aligned": { "x": "hinge" },
        "scale": 1.0,
        "fit": { "height": 140.0, "measured": { "view": "section" } },
    });
    let read: InstanceSpec = serde_json::from_value(written.clone()).unwrap();
    let fit = Fit::height(140.0).measured(Measured::View("section".to_owned()));
    let at = AnchorPoint::new("stand", "top").by([0.0, -40.0]);
    let expected = InstanceSpec::placeholder("vial", "vial", at)
        .aligned_x("hinge")
        .fit(fit);
    assert_eq!(read, expected);
    assert_eq!(serde_json::to_value(&read).unwrap(), written);
    for at in [json!({ "anchor": "top" }), json!({ "anchor": "stand/" })] {
        let broken = json!({ "id": "vial", "placeholder": "vial", "at": at });
        assert!(serde_json::from_value::<InstanceSpec>(broken).is_err());
    }
}

/// A box the model breaks, held in place by its keys.
fn brittle() -> InstanceSpec {
    InstanceSpec::scene("chip", "plain", [130.0, 130.0])
        .mechanics(Mechanics::default().fracture(Fracture::new(1.0, 5.0)))
}

#[test]
fn the_steps_of_the_model_take_an_anchor_for_the_point_they_read() {
    let origin = registry().asset("plain").unwrap().info().origin;
    let pulled =
        InstanceSpec::placeholder("other", "vial", [300.0, 150.0]).mechanics(Mechanics::default());
    let sand = InstanceSpec::scene("sand", "grain", [0.0, 0.0])
        .grains(Grains::new(1))
        .mechanics(Mechanics::default());
    let pull = || Params::new().with("point", "hinge");
    for (instance, animation, span, params, name, numbers) in [
        (pulled, "pull", (0.0, 1.0), pull(), "to", [140.0, 140.0]),
        (
            sand,
            "add-grains",
            (0.5, 0.5),
            Params::new().with("count", 5.0),
            "at",
            [140.0, 140.0],
        ),
        (
            brittle(),
            "fragment",
            (0.5, 0.5),
            Params::new().with("energy", 1.0e6),
            "at",
            [10.0 + origin.x, 10.0 + origin.y],
        ),
    ] {
        let shown = |point: ParamValue| {
            let params = params.clone().with(name, point);
            let mut steps = vec![step(animation, &instance.id, span, params)];
            if animation == "pull" {
                steps.push(step("release", &instance.id, (0.0, 0.0), Params::new()));
            }
            let instances = vec![open_vial(), instance.clone()];
            svg(&build(instances, steps, &cast("short-vial")).unwrap())
        };
        assert_eq!(shown(hinge().into()), shown(numbers.into()), "{animation}");
        assert_ne!(
            shown(hinge().by([9.0, 9.0]).into()),
            shown(numbers.into()),
            "{animation}"
        );
    }
}

#[test]
fn a_light_goes_to_an_anchor() {
    let (registry, theme, cast) = (registry(), THEME.build(), cast("tall-vial"));
    let scene = SceneBuilder::new("lit", VIEW, Duration::from_secs(1), &registry, &theme)
        .cast(&cast)
        .instance_spec(open_vial())
        .light(Light::at("lamp", [10.0, 10.0]))
        .step_spec(step(
            "light",
            "lamp",
            (0.0, 1.0),
            Params::new().with("at", hinge()),
        ))
        .build()
        .unwrap()
        .output;
    let expected = Light::at("lamp", [140.0, 110.0]);
    let lights = &scene.exit_state().lights;
    assert_eq!(lights["lamp"].source, expected.source);
}

#[test]
fn an_item_is_placed_at_an_anchor_of_its_container() {
    let container = InstanceSpec::scene("box", "box", [100.0, 150.0]).scale(2.0);
    let item = InstanceSpec::scene("item", "grain", [40.0, 40.0]);
    let mut place = step(
        "place-into",
        "item",
        (0.0, 1.5),
        Params::new().with("at", AnchorPoint::new("box", "corner").by([0.0, -4.0])),
    );
    place.targets.push("box".to_owned());
    let scene = build(vec![container, item], vec![place], &Cast::new()).unwrap();
    assert_at(origins(&scene, "item")[1], 190.0, 242.0);
}

#[test]
fn what_has_broken_and_a_mass_of_grains_give_no_place() {
    let sand = InstanceSpec::scene("sand", "grain", [50.0, 50.0]).grains(Grains::new(1));
    let strike = step(
        "fragment",
        "chip",
        (0.5, 0.5),
        Params::new().with("energy", 1.0e6),
    );
    let mut registry = registry();
    let anchored = PLAIN.replace(
        "</svg>",
        r#"<circle id="anchor-corner" cx="0" cy="0" r="1"/></svg>"#,
    );
    registry.register_asset("plain", SvgAsset::parse(&anchored).unwrap());
    for (owner, point, steps) in [
        (brittle(), AnchorPoint::new("chip", "corner"), vec![strike]),
        (sand, AnchorPoint::new("sand", "origin"), vec![]),
    ] {
        let id = owner.id.clone();
        let cap = InstanceSpec::scene("cap", "cap", [60.0, 60.0]);
        let mut steps = steps;
        steps.push(step(
            "move",
            "cap",
            (1.0, 1.5),
            Params::new().with("to", point),
        ));
        let error = build_with(&registry, vec![owner, cap], steps, &Cast::new())
            .map(drop)
            .unwrap_err()
            .to_string();
        let expected = format!("`to` names an anchor of `{id}`, which has come loose");
        assert!(error.ends_with(&expected), "{error}");
    }
}

#[test]
fn a_camera_cannot_travel_through_an_anchor_it_does_not_move() {
    let failed = |vial: InstanceSpec, via: AnchorPoint| {
        let cap = InstanceSpec::scene("cap", "cap", [60.0, 60.0]);
        let params = Params::new().with("via", ParamValue::List(vec![via.into()]));
        let steps = vec![step("camera", "cap", (0.0, 1.0), params)];
        build(vec![vial, cap], steps, &cast("short-vial"))
            .map(drop)
            .unwrap_err()
    };
    assert_eq!(
        failed(open_vial().fixed(), hinge()),
        BuildError::Camera {
            scene: "close".to_owned(),
            step: Some(0),
            error: CameraError::FixedTarget("vial".to_owned()),
        }
    );
    let gone = failed(open_vial(), AnchorPoint::new("gone", "hinge"));
    assert_eq!(
        gone.to_string(),
        "scene `close`: `camera` in step 0: `via` names an anchor of unknown instance `gone`"
    );
}

#[test]
fn a_composite_naming_an_anchor_of_no_role_fails() {
    let mut registry = registry();
    let composite = Composite {
        roles: vec!["lid".to_owned()],
        beats: 1.0,
        params: Params::new(),
        steps: vec![CompositeStep {
            animation: "move".to_owned(),
            roles: vec!["lid".to_owned()],
            params: Params::new().with("to", hinge()),
            start: 0.0,
            end: 1.0,
        }],
    };
    registry.register_composite("close", composite);
    let cap = InstanceSpec::placeholder("cap", "cap", [60.0, 60.0]);
    let steps = vec![step("close", "cap", (0.0, 1.0), Params::new())];
    let error = build_with(
        &registry,
        vec![open_vial(), cap],
        steps,
        &cast("short-vial"),
    );
    let error = error.map(drop).unwrap_err().to_string();
    assert!(error.contains("unknown role `vial`"), "{error}");
}

#[test]
fn a_step_of_a_scene_file_writes_an_anchor_as_a_table() {
    let written = json!({ "to": { "anchor": "vial/hinge", "by": [0.0, -40.0] } });
    let read: Params = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(read, Params::new().with("to", hinge().by([0.0, -40.0])));
    assert_eq!(serde_json::to_value(&read).unwrap(), written);
}

#[test]
fn an_anchor_its_drawing_lacks_fails_naming_where_it_is_named() {
    let vial = || InstanceSpec::scene("vial", "short-vial", [120.0, 200.0]);
    let cap = |at: Position| InstanceSpec::scene("cap", "cap", at);
    let place = |name: &str| AnchorPoint::new("vial", name);
    let camera = Params::new().with("via", ParamValue::List(vec![place("gone").into()]));
    for (instances, steps, field, owner, name) in [
        (
            vec![vial(), cap(place("gone").into())],
            vec![],
            "at",
            "vial",
            "gone",
        ),
        (
            vec![cap([60.0, 60.0].into()).aligned_x("gone")],
            vec![],
            "aligned",
            "cap",
            "gone",
        ),
        (
            vec![vial(), cap([60.0, 60.0].into())],
            vec![step("camera", "cap", (0.0, 1.0), camera)],
            "camera",
            "vial",
            "gone",
        ),
        (
            vec![vial(), cap([60.0, 60.0].into())],
            vec![StepSpec {
                targets: vec!["cap".to_owned(), "vial".to_owned()],
                ..step(
                    "place-into",
                    "cap",
                    (0.0, 1.0),
                    Params::new().with("at", place("hinge")),
                )
            }],
            "place-into",
            "vial",
            "inside",
        ),
    ] {
        let expected = BuildError::MissingPart {
            scene: "close".to_owned(),
            animation: field.to_owned(),
            instance: owner.to_owned(),
            kind: "anchor",
            name: name.to_owned(),
        };
        let built = build(instances, steps, &Cast::new());
        assert_eq!(built.map(drop).unwrap_err(), expected, "{field}");
    }
}

#[test]
fn a_start_read_in_units_scaled_to_nothing_or_by_an_anchor_of_grains_fails() {
    let failed = |instances| match build(instances, vec![], &cast("short-vial")) {
        Err(BuildError::Start { error, .. }) => error,
        other => panic!("{:?}", other.map(drop)),
    };
    let base = InstanceSpec::scene("base", "box", [200.0, 50.0]).scale(0.0);
    let cap = InstanceSpec::scene("cap", "cap", hinge()).attach("base", "corner");
    assert_eq!(failed(vec![base, open_vial(), cap]), PlacingError::Flat);
    let sand = InstanceSpec::scene("sand", "grain", [50.0, 50.0])
        .grains(Grains::new(1))
        .aligned_y("origin");
    assert_eq!(failed(vec![sand]), PlacingError::Loose("sand".to_owned()));
}

#[test]
fn an_anchor_of_an_attached_instance_is_taken_where_what_carries_it_stands() {
    let vial = open_vial().scale(2.0);
    let tag = InstanceSpec::scene("tag", "cap", [3.0, 0.0]).attach("vial", "hinge");
    let cap = InstanceSpec::scene("cap", "cap", AnchorPoint::new("tag", "tip"));
    let steps = vec![
        step(
            "move",
            "vial",
            (0.0, 0.5),
            Params::new().with("by", [10.0, 20.0]),
        ),
        step(
            "move",
            "cap",
            (0.5, 1.0),
            Params::new().with("to", AnchorPoint::new("tag", "tip")),
        ),
    ];
    let scene = build(vec![vial, tag, cap], steps, &cast("short-vial")).unwrap();
    let [start, end] = origins(&scene, "cap");
    assert_at(start, 86.0, 60.0);
    assert_at(end, 96.0, 80.0);
}

#[test]
fn a_shift_of_a_part_takes_no_anchor() {
    let shift = Params::new().with("part", "lid").with("translate", hinge());
    let steps = vec![step("tween", "vial", (0.0, 1.0), shift)];
    let error = build(vec![open_vial()], steps, &cast("short-vial"));
    assert_eq!(
        error.map(drop).unwrap_err().to_string(),
        "scene `close`: `tween` in step 0: `translate` takes no anchor"
    );
}

#[test]
fn a_camera_finds_no_place_on_a_part_released_before() {
    let release = Params::new().with("part", "lid").with("as", "lid");
    let knob = AnchorPoint::new("vial", "knob");
    let via = Params::new().with("via", ParamValue::List(vec![knob.into()]));
    let steps = vec![
        step("release", "vial", (0.5, 0.5), release),
        step("camera", "vial", (1.0, 1.5), via),
    ];
    let error = build(vec![open_vial()], steps, &cast("short-vial"));
    assert_eq!(
        error.map(drop).unwrap_err().to_string(),
        "scene `close`: `camera` in step 1: `via` names an anchor of `vial`, which has come loose"
    );
}

#[test]
fn a_default_of_a_composite_lists_anchors_of_its_roles() {
    let mut registry = registry();
    let composite = Composite {
        roles: vec!["body".to_owned()],
        beats: 1.0,
        params: Params::new().with(
            "through",
            ParamValue::List(vec![AnchorPoint::new("body", "hinge").into()]),
        ),
        steps: vec![CompositeStep {
            animation: "camera".to_owned(),
            roles: vec!["body".to_owned()],
            params: Params::new().with("via", "param:through").with("zoom", 2.0),
            start: 0.0,
            end: 1.0,
        }],
    };
    registry.register_composite("look", composite);
    let shown = |step: StepSpec| {
        svg(&build_with(&registry, vec![open_vial()], vec![step], &cast("tall-vial")).unwrap())
    };
    let via = ParamValue::List(vec![[140.0, 110.0].into()]);
    let numbers = Params::new().with("via", via).with("zoom", 2.0);
    assert_eq!(
        shown(step("look", "vial", (0.0, 1.0), Params::new())),
        shown(step("camera", "vial", (0.0, 1.0), numbers))
    );
}

#[test]
fn a_model_that_cannot_run_is_reported_where_an_anchor_needs_it() {
    let broken = |bodies: Option<Bodies>| {
        let mut vial = open_vial().mechanics(Mechanics::default().density(-1.0));
        vial.bodies = bodies;
        vial
    };
    let to = Params::new().with("to", hinge());
    for (vial, cap, steps) in [
        (
            broken(None),
            InstanceSpec::scene("cap", "cap", [60.0, 60.0]),
            vec![step("move", "cap", (1.0, 1.5), to)],
        ),
        (
            broken(Some(Bodies::default())),
            InstanceSpec::scene("cap", "cap", hinge()),
            vec![],
        ),
    ] {
        let error = build(vec![vial, cap], steps, &cast("short-vial"));
        assert!(
            matches!(&error, Err(BuildError::Mechanics { instance, .. }) if instance == "vial"),
            "{:?}",
            error.map(drop)
        );
    }
}
