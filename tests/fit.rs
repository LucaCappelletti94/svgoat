//! A fitted drawing plays every scene alike at whatever size its author drew it.

use std::time::Duration;

use svgoat::render::Renderer;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::{
    Built, Cast, DiagnosticCode, Fit, FitError, Fracture, Grains, InstanceSpec, Light, Mechanics,
    Params, Placeholder, Rect, Registry, RenderCtx, Scene, SceneBuilder, SceneState, StandardScene,
    StepSpec, SvgAsset,
};
use svgoat_test_support::theme::ThemeFixture;
use svgoat_test_support::vessels::{FLASK, TUB};

const THEME: ThemeFixture = ThemeFixture {
    ink: "#1A1A1A",
    min_delta_e: 8.0,
    roles: &[("liquid", "#7039D0", None)],
};

const VIEW: Rect = Rect::new(0.0, 0.0, 240.0, 240.0);

/// A box with a lid carrying a knob, a spine-less hinge, a stripe of shine, an inside and a front.
const CRATE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
<path d="M2 8V58H58V8" fill="role:paper" stroke="role:ink" stroke-width="2"/>
<path id="shine" d="M8 14V26" fill="none" stroke="role:paper" stroke-width="2"/>
<rect id="inside" x="3" y="-200" width="54" height="257"/>
<g id="part-lid"><rect x="0" y="0" width="60" height="8" fill="role:ink"/>
<g id="part-handle"><rect x="24" y="-6" width="12" height="6" fill="role:ink"/>
<circle id="anchor-knob" cx="30" cy="-6" r="1"/></g></g>
<g id="front"><rect x="2" y="48" width="56" height="10" fill="role:liquid"/></g>
<circle id="anchor-origin" cx="30" cy="58" r="1"/>
<circle id="anchor-mouth" cx="30" cy="8" r="1"/>
<circle id="anchor-inside" cx="30" cy="57" r="1"/>
<circle id="anchor-pivot-lid" cx="0" cy="8" r="1"/>
</svg>"#;

/// A dashed tray of outlined liquid with a stripe of shine on it, its coordinates and strokes
/// `size` times those of a tray 60 units tall.
fn basin(size: f64) -> String {
    let at = |length: f64| length * size;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {0} {0}" stroke-width="{10}">
<defs><clipPath id="inner"><rect x="{1}" y="{1}" width="{2}" height="{2}"/></clipPath></defs>
<path d="M{3} {3}V{4}H{4}V{3}" fill="none" stroke="role:ink" stroke-width="{3}" stroke-dasharray="{7} {1}"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="{1}" y="{5}" width="{2}" height="{6}" fill="slot:liquid" stroke="role:ink" stroke-width="{3}"/>
<path id="shine" d="M{7} {8}H{8}" fill="none" stroke="role:paper"/></g></g>
<circle id="anchor-origin" cx="{9}" cy="{4}" r="1"/>
</svg>"#,
        at(60.0),
        at(4.0),
        at(52.0),
        at(2.0),
        at(58.0),
        at(20.0),
        at(36.0),
        at(10.0),
        at(24.0),
        at(30.0),
        at(3.0),
    )
}

/// A solid plate.
const SLAB: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
<rect x="2" y="2" width="56" height="56" fill="role:paper" stroke="role:ink" stroke-width="2"/>
<circle id="anchor-origin" cx="30" cy="30" r="1"/>
</svg>"#;

/// A post carrying a light at its top.
const LANTERN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
<rect x="26" y="10" width="8" height="48" fill="role:ink"/>
<circle id="anchor-light" cx="30" cy="4" r="1"/>
<circle id="anchor-origin" cx="30" cy="58" r="1"/>
</svg>"#;

const GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-2 -2 4 4">
<rect x="-2" y="-2" width="4" height="4" fill="role:ink"/>
<circle id="anchor-origin" cx="0" cy="0" r="1"/>
</svg>"#;

/// `svg`, whose view box starts at the origin of its units, drawn `size` times as large, its
/// strokes included.
fn redrawn(svg: &str, size: f64) -> SvgAsset {
    let (head, body) = svg.split_once('>').unwrap();
    let (before, rest) = head.split_once("viewBox=\"").unwrap();
    let (view_box, attributes) = rest.split_once('"').unwrap();
    let sides: Vec<String> = view_box
        .split(' ')
        .map(|side| (side.parse::<f64>().unwrap() * size).to_string())
        .collect();
    let text = format!(
        "{before}viewBox=\"{}\"><g transform=\"scale({size})\"{attributes}>{}</g></svg>",
        sides.join(" "),
        body.trim_end().strip_suffix("</svg>").unwrap(),
    );
    SvgAsset::parse(&text).unwrap()
}

/// A registry whose drawings to fit are drawn `size` times as large.
fn registry(size: f64) -> Registry {
    let mut registry = Registry::standard();
    for (name, svg) in [
        ("crate", CRATE),
        ("basin", &basin(1.0)),
        ("slab", SLAB),
        ("lantern", LANTERN),
        ("flask", FLASK),
        ("tub", TUB),
    ] {
        registry.register_asset(name, redrawn(svg, size));
    }
    registry.register_asset("grain", SvgAsset::parse(GRAIN).unwrap());
    registry
}

fn cast() -> Cast {
    ["crate", "basin", "slab", "lantern", "flask", "tub"]
        .into_iter()
        .fold(Cast::new(), |cast, name| cast.fill(name, name))
}

fn step(animation: &str, targets: &[&str], span: [f64; 2], params: Params) -> StepSpec {
    StepSpec {
        animation: animation.to_owned(),
        targets: targets.iter().map(|&target| target.to_owned()).collect(),
        params,
        start: span[0],
        end: span[1],
        aesthetic: false,
        characters: None,
    }
}

fn play(
    registry: &Registry,
    previous: Option<&StandardScene>,
    instances: &[InstanceSpec],
    steps: &[StepSpec],
) -> StandardScene {
    build(registry, previous, instances, steps).output
}

fn build(
    registry: &Registry,
    previous: Option<&StandardScene>,
    instances: &[InstanceSpec],
    steps: &[StepSpec],
) -> Built<StandardScene> {
    let (theme, cast) = (THEME.build(), cast());
    let mut builder =
        SceneBuilder::new("fit", VIEW, Duration::from_secs(2), registry, &theme).cast(&cast);
    if let Some(previous) = previous {
        builder = builder.continues(previous);
    } else {
        builder = builder.light(Light::distant("sun", [-1.0, -1.0]));
    }
    for instance in instances {
        builder = builder.instance_spec(instance.clone());
    }
    for step in steps {
        builder = builder.step_spec(step.clone());
    }
    builder.build().unwrap()
}

/// `state` with every instance stated as if its drawing had been registered at the size shown.
fn unfitted(state: &SceneState) -> SceneState {
    let mut state = state.clone();
    for instance in state.instances.values_mut() {
        instance.scale_x /= instance.fitted;
        instance.scale_y /= instance.fitted;
        instance.fitted = 1.0;
    }
    state
}

/// Fails unless `one` and `other` start, end and look the same.
fn assert_alike(one: &StandardScene, other: &StandardScene) {
    for (first, second) in [
        (one.entry_state(), other.entry_state()),
        (one.exit_state(), other.exit_state()),
    ] {
        let (first, second) = (unfitted(first), unfitted(second));
        assert_eq!(first.diff(&second, 1e-3), []);
        for (id, instance) in &first.instances {
            let (own, others) = (instance.bounds, second.instances[id].bounds);
            for (side, other) in own.corners().into_iter().zip(others.corners()) {
                assert!(side.distance(other) < 1e-3, "{id}: {own:?} {others:?}");
            }
        }
    }
    let renderer = Renderer::new();
    for time in [0.0, 0.7, 1.3, 2.0] {
        let [first, second] = [one, other].map(|scene| {
            let frame = svgoat::compile::frame(scene.timeline(), time, &RenderCtx::default());
            renderer.rasterise(&frame, 480).unwrap()
        });
        let apart = first
            .data()
            .chunks(4)
            .zip(second.data().chunks(4))
            .filter(|(first, second)| {
                first
                    .iter()
                    .zip(*second)
                    .any(|(own, other)| own.abs_diff(*other) > 40)
            })
            .count();
        assert!(apart < 30, "{apart} pixels differ at {time}");
    }
}

/// Plays `instances` and `steps` with the drawings at several sizes, all fitted alike.
fn assert_size_is_free(instances: &[InstanceSpec], steps: &[StepSpec]) {
    let played = |size| play(&registry(size), None, instances, steps);
    let drawn = played(1.0);
    assert_alike(&drawn, &played(2.0));
    assert_alike(&drawn, &played(0.5));
}

fn fitted(key: &str, at: [f64; 2], height: f64) -> InstanceSpec {
    InstanceSpec::placeholder(key, key, at)
        .slot("liquid", "liquid")
        .fit(Fit::height(height))
}

fn grain(id: &str, at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::scene(id, "grain", at)
}

fn moved(by: [f64; 2]) -> Params {
    Params::new().with("translate", by)
}

fn lid() -> Params {
    Params::new().with("part", "lid")
}

#[test]
fn what_a_fitted_drawing_holds_and_carries_is_in_units_of_its_room() {
    for height in [60.0, 120.0] {
        let instances = [
            fitted("crate", [120.0, 200.0], height),
            grain("held", [-15.0, -14.0]).inside("crate"),
            grain("rider", [0.0, -10.0]).attach("crate", "mouth"),
            grain("knobbed", [0.0, -4.0]).attach("crate", "knob"),
            grain("mover", [0.0, -20.0]).inside("crate"),
        ];
        let steps = [
            step("tween", &["mover"], [0.2, 1.5], moved([10.0, 0.0])),
            step(
                "tween",
                &["crate"],
                [0.2, 1.5],
                lid().with("rotate", -30.0).with("translate", [5.0, -9.0]),
            ),
            step("tween", &["crate"], [0.5, 1.6], moved([-20.0, 0.0])),
        ];
        assert_size_is_free(&instances, &steps);
        let scene = play(&registry(2.0), None, &instances, &steps);
        let crated = &scene.entry_state().instances["crate"];
        assert!((crated.scale_x - height / 120.0).abs() < 1e-9);
        assert!((crated.fitted - height / 120.0).abs() < 1e-9);
        for id in ["held", "rider", "mover", "knobbed"] {
            let held = &scene.entry_state().instances[id];
            assert!((held.bounds.width - 4.0).abs() < 1e-9, "{id}");
            assert!((held.scale_x - 1.0).abs() < 1e-9 && (held.fitted - 1.0).abs() < 1e-9);
        }
    }
}

#[test]
fn a_scale_reaches_what_a_fitted_drawing_holds() {
    let instances = [
        fitted("crate", [120.0, 200.0], 60.0).scale(2.0),
        grain("held", [-10.0, -14.0]).inside("crate"),
    ];
    assert_size_is_free(&instances, &[]);
    let scene = play(&registry(2.0), None, &instances, &[]);
    let held = &scene.entry_state().instances["held"];
    assert!((held.bounds.width - 8.0).abs() < 1e-9);
    assert!((held.x - 100.0).abs() < 1e-9);
}

#[test]
fn a_fitted_drawing_shows_the_strokes_of_one_drawn_at_the_size_of_its_room() {
    let outright = InstanceSpec::placeholder("crate", "crate", [120.0, 200.0])
        .slot("liquid", "liquid")
        .scale(0.5);
    for outright in [outright.clone(), outright.strokes_follow_size()] {
        let fitted = outright.clone().fit(Fit::height(120.0));
        assert_size_is_free(std::slice::from_ref(&fitted), &[]);
        assert_alike(
            &play(&registry(2.0), None, &[outright], &[]),
            &play(&registry(1.0), None, &[fitted], &[]),
        );
    }
}

#[test]
fn a_fitted_drawing_leaves_the_frame_by_the_strokes_it_shows() {
    // The outline is 4 units wide in the room and on the screen, so the slab paints from 58 units
    // left of its middle at its full size and from 30 at half of it.
    for (scale, reach) in [(1.0, 58.0), (0.5, 30.0)] {
        for (x, crosses) in [(reach + 1.0, false), (reach - 1.0, true)] {
            for size in [0.5, 1.0, 2.0, 4.0] {
                let slab = fitted("slab", [x, 120.0], 120.0).scale(scale);
                let built = build(&registry(size), None, &[slab], &[]);
                let warned = built
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code == DiagnosticCode::OutOfBounds);
                assert_eq!(warned, crosses, "scale {scale}, x {x}, size {size}");
            }
        }
    }
}

#[test]
fn parts_of_a_fitted_drawing_are_posed_and_released_in_units_of_its_room() {
    let posed = PartState {
        translate_x: 6.0,
        translate_y: -12.0,
        ..PartState::default()
    };
    let instances = [
        fitted("crate", [120.0, 200.0], 60.0).part("lid", posed),
        grain("knobbed", [0.0, -4.0]).attach("crate", "knob"),
    ];
    let steps = [
        step("release", &["crate"], [0.5, 0.5], lid().with("as", "loose")),
        step("tween", &["loose"], [0.6, 1.6], moved([30.0, -20.0])),
    ];
    assert_size_is_free(&instances, &steps);

    let registry = registry(2.0);
    let first = play(&registry, None, &instances, &steps);
    let loose = first.exit_state().instances["loose"].bounds;
    assert!((loose.width - 60.0).abs() < 0.1, "{loose:?}");
    let next = play(&registry, Some(&first), &[], &[]);
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-6), []);
}

#[test]
fn a_part_attached_to_its_own_drawing_states_the_fit_itself() {
    let part =
        InstanceSpec::placeholder("copy", Placeholder::new("crate").part("handle"), [0.0, 0.0])
            .fit(Fit::height(60.0))
            .aligned_x("knob")
            .aligned_y("knob")
            .attach("crate", "knob");
    let instances = [fitted("crate", [120.0, 200.0], 60.0), part];
    assert_size_is_free(&instances, &[]);
    let scene = play(&registry(2.0), None, &instances, &[]);
    let copy = scene.entry_state().instances["copy"].bounds;
    let expected = Rect::new(114.0, 136.0, 12.0, 6.0);
    for (corner, wanted) in copy.corners().into_iter().zip(expected.corners()) {
        assert!(corner.distance(wanted) < 1e-6, "{copy:?}");
    }
}

#[test]
fn a_part_of_a_fitted_drawing_holds_what_it_would_at_the_size_of_its_room() {
    let jar = |size: f64| {
        let at = |length: f64| length * size;
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {0} {0}">
<defs><rect id="inside" x="{1}" y="{1}" width="{2}" height="{2}"/></defs>
<g id="part-body"><path d="M{3} {1}V{4}H{4}V{1}" fill="none" stroke="role:ink" stroke-width="{3}"/>
<circle id="anchor-mouth" cx="{5}" cy="{1}" r="1"/><circle id="anchor-inside" cx="{5}" cy="{6}" r="1"/></g>
<circle id="anchor-origin" cx="{5}" cy="{4}" r="1"/>
</svg>"#,
            at(60.0),
            at(3.0),
            at(54.0),
            at(2.0),
            at(58.0),
            at(30.0),
            at(57.0),
        )
    };
    let played = |size: f64, instances: &[InstanceSpec]| {
        let mut registry = registry(1.0);
        registry.register_asset("crate", SvgAsset::parse(&jar(size)).unwrap());
        play(&registry, None, instances, &[])
    };
    for height in [30.0, 120.0] {
        let ratio = height / 60.0;
        let body = InstanceSpec::placeholder(
            "body",
            Placeholder::new("crate").part("body"),
            [120.0, 200.0],
        )
        .fit(Fit::height(height));
        let held = [
            body.clone(),
            grain("left", [-24.0 * ratio, -10.0 * ratio]).inside("body"),
            grain("right", [24.0 * ratio, -40.0 * ratio]).inside("body"),
            grain("out", [40.0 * ratio, -20.0 * ratio]).inside("body"),
        ];
        assert_alike(&played(ratio, &held), &played(1.0, &held));
        let filled = [
            body.mechanics(Mechanics::default()),
            grain("sand", [0.0, 0.0])
                .grains(Grains::new(20))
                .inside("body")
                .mechanics(Mechanics::default()),
        ];
        assert_alike(&played(ratio, &filled), &played(1.0, &filled));
    }
}

#[test]
fn an_instance_goes_into_a_fitted_drawing_by_its_mouth() {
    let instances = [
        fitted("crate", [80.0, 200.0], 60.0),
        grain("held", [180.0, 100.0]),
    ];
    let steps = [step(
        "place-into",
        &["held", "crate"],
        [0.2, 1.6],
        Params::new().with("at", [10.0, -12.0]),
    )];
    assert_size_is_free(&instances, &steps);
    let scene = play(&registry(2.0), None, &instances, &steps);
    let held = &scene.exit_state().instances["held"];
    assert!((held.x - 90.0).abs() < 1e-3 && (held.y - 187.0).abs() < 1e-3);
}

#[test]
fn liquid_pours_between_fitted_vessels_alike() {
    let full = |amount| PartState {
        scale_y: amount,
        ..PartState::default()
    };
    let instances = [
        fitted("flask", [70.0, 120.0], 80.0).part("liquid", full(0.6)),
        fitted("tub", [140.0, 235.0], 40.0).part("liquid", full(0.2)),
    ];
    let steps = [step(
        "tween",
        &["flask"],
        [0.2, 0.8],
        Params::new().with("rotate", 120.0),
    )];
    assert_size_is_free(&instances, &steps);
}

#[test]
fn a_moving_liquid_and_its_shine_have_the_strokes_of_the_size_of_their_room() {
    let steps = [step("tween", &["basin"], [0.2, 0.9], moved([40.0, 0.0]))];
    for height in [30.0, 60.0, 120.0] {
        let instances = [fitted("basin", [100.0, 200.0], height)];
        assert_size_is_free(&instances, &steps);
        let mut outright = registry(1.0);
        outright.register_asset("basin", SvgAsset::parse(&basin(height / 60.0)).unwrap());
        assert_alike(
            &play(&outright, None, &instances, &steps),
            &play(&registry(1.0), None, &instances, &steps),
        );
    }
}

#[test]
fn a_fitted_drawing_carries_its_light_at_its_size() {
    let instances = [
        fitted("lantern", [60.0, 200.0], 120.0),
        fitted("crate", [150.0, 200.0], 90.0),
    ];
    let steps = [step(
        "tween",
        &["lantern"],
        [0.2, 1.5],
        moved([20.0, -60.0]),
    )];
    assert_size_is_free(&instances, &steps);
}

#[test]
fn bodies_and_grains_meet_the_walls_of_a_fitted_drawing() {
    let instances = [
        fitted("crate", [120.0, 200.0], 120.0).mechanics(Mechanics::default()),
        grain("sand", [0.0, 0.0])
            .grains(Grains::new(40))
            .inside("crate")
            .mechanics(Mechanics::default()),
    ];
    let steps = [step("tween", &["crate"], [0.2, 0.9], moved([20.0, 0.0]))];
    assert_size_is_free(&instances, &steps);
}

#[test]
fn a_fitted_drawing_breaks_into_pieces_of_its_size() {
    let brittle = Mechanics::default().fracture(Fracture::new(1.0, 12.0));
    let instances = [fitted("slab", [120.0, 200.0], 60.0).mechanics(brittle)];
    let steps = [step(
        "fragment",
        &["slab"],
        [0.5, 0.5],
        Params::new().with("energy", 3.0e4),
    )];
    let registry = registry(2.0);
    let first = play(&registry, None, &instances, &steps);
    let pieces = &first.exit_state().instances;
    assert!(pieces.len() > 1, "{:?}", pieces.keys());
    for piece in pieces.values() {
        assert!((piece.fitted - 0.5).abs() < 1e-9);
        assert!(piece.bounds.width < 90.0 && piece.bounds.height < 90.0);
    }
    let next = play(&registry, Some(&first), &[], &[]);
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-6), []);
}

#[test]
fn scenes_join_when_they_fit_a_fill_alike() {
    let registry = registry(2.0);
    let contents = [
        grain("held", [-10.0, -14.0]).inside("crate"),
        grain("knobbed", [0.0, -4.0]).attach("crate", "knob"),
    ];
    let holding = |crated: InstanceSpec| [vec![crated], contents.to_vec()].concat();
    let steps = [
        step(
            "tween",
            &["crate"],
            [0.2, 1.0],
            lid().with("translate", [0.0, -8.0]),
        ),
        step("tween", &["crate"], [0.2, 1.0], moved([15.0, 0.0])),
    ];
    let first = play(
        &registry,
        None,
        &holding(fitted("crate", [100.0, 200.0], 60.0)),
        &steps,
    );
    let next = play(&registry, Some(&first), &[], &[]);
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-6), []);

    let lifted = PartState {
        translate_y: -8.0,
        ..PartState::default()
    };
    let restated = fitted("crate", [115.0, 200.0], 60.0).part("lid", lifted);
    let kinds = |next: &StandardScene| -> Vec<DifferenceKind> {
        let differences = first.exit_state().diff(next.entry_state(), 1e-6);
        differences
            .iter()
            .map(|difference| difference.kind)
            .collect()
    };
    let alike = play(
        &registry,
        Some(&first),
        std::slice::from_ref(&restated),
        &[],
    );
    assert_eq!(kinds(&alike), []);
    // The crate comes out as large, but what it holds and its lid's offset do not.
    let halved = restated.fit(Fit::height(120.0)).scale(0.5);
    let apart = play(&registry, Some(&first), &[halved], &[]);
    assert!(kinds(&apart).contains(&DifferenceKind::Transform));
}

#[test]
fn a_fit_gives_the_ratio_of_its_room_to_a_drawing() {
    let view_box = Rect::new(-5.0, 3.0, 40.0, 60.0);
    assert_eq!(Fit::height(120.0).ratio(view_box), Ok(2.0));
    assert_eq!(Fit::within(20.0, 600.0).ratio(view_box), Ok(0.5));
    assert_eq!(Fit::default().ratio(view_box), Err(FitError::Empty));
}
