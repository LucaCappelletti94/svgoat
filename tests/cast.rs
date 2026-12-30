//! Placeholders filled by a cast, redraws and scene drawings.

use std::collections::BTreeSet;
use std::time::Duration;
use svgoat_test_support::theme::DEFAULT as THEME;

use serde_json::{Value, json};
use svgoat::camera::CameraSpec;
use svgoat::manifest::Manifest;
use svgoat::{
    BuildError, Cast, Composite, CompositeStep, DisplaySpec, DrawingNeeds, Drawn, Fill, Fits,
    InstanceSpec, Lack, Mechanics, Params, PartMechanics, Placeholder, Rect, Redraw, RedrawError,
    Registry, RenderCtx, Scene, SceneBuilder, SceneSpec, StandardScene, StepSpec, SvgAsset, Unmet,
};

/// A tube with a mouth, an inside and a `cap` holding a `knob`, its body `width` wide.
fn tube(width: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" data-act="tween">
  <rect x="4" y="12" width="{width}" height="46" fill="slot:body" stroke="role:ink"/>
  <g id="part-cap"><rect x="6" y="4" width="20" height="8" fill="role:ink"/>
    <g id="part-knob"><rect x="10" y="0" width="8" height="4" fill="role:ink"/>
      <circle id="anchor-grip" cx="14" cy="2" r="1"/></g></g>
  <g id="state-open"><path d="M4 58h8" stroke="role:ink"/></g>
  <g id="state-shut"><path d="M4 58h16" stroke="role:ink"/></g>
  <rect id="inside" x="6" y="14" width="20" height="42"/>
  <circle id="anchor-mouth" cx="20" cy="12" r="1"/>
  <circle id="anchor-display" cx="20" cy="30" r="1"/>
</svg>"#
    )
}

const PLAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <rect x="4" y="12" width="32" height="46" fill="role:paper" stroke="role:ink"/>
</svg>"#;

const PLANT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <path d="M20 60V30" stroke="role:ink"/>
  <g id="part-leaf"><rect x="10" y="10" width="20" height="20" fill="role:ink/40"/>
    <g id="part-cap"><rect x="14" y="4" width="12" height="6" fill="role:ink"/></g></g>
  <g id="part-root"><rect x="16" y="50" width="8" height="8" fill="role:ink"/></g>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, svg) in [
        ("glass-tube", tube(24)),
        ("plastic-tube", tube(30)),
        ("plain", PLAIN.to_owned()),
        ("plant", PLANT.to_owned()),
    ] {
        registry.register_asset(name, SvgAsset::parse(&svg).unwrap());
    }
    registry
}

fn step(animation: &str, targets: &[&str], params: Params) -> StepSpec {
    StepSpec {
        animation: animation.to_owned(),
        targets: targets.iter().map(|&target| target.to_owned()).collect(),
        params,
        start: 0.5,
        end: 2.5,
        aesthetic: false,
        characters: None,
    }
}

/// The spec of a 3 s scene of `instances`.
fn spec(id: &str, instances: Vec<InstanceSpec>, steps: &[(&str, &[&str], Params)]) -> SceneSpec {
    let mut scene: SceneSpec =
        serde_json::from_value(json!({"id": id, "view_box": VIEW, "duration": 3.0})).unwrap();
    scene.instances = instances;
    scene.steps = steps
        .iter()
        .map(|(animation, targets, params)| step(animation, targets, params.clone()))
        .collect();
    scene
}

fn build(spec: &SceneSpec, cast: &Cast) -> Result<StandardScene, BuildError> {
    let (registry, theme) = (registry(), THEME.build());
    SceneBuilder::from_spec(spec.clone(), &registry, &theme)
        .cast(cast)
        .build()
        .map(|built| built.output)
}

fn svg(scene: &StandardScene) -> String {
    scene.render(&RenderCtx::default()).into_string()
}

fn container(at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::placeholder("container", "container", at)
}

fn moving(instances: Vec<InstanceSpec>) -> SceneSpec {
    let to = Params::new().with("to", [300.0, 200.0]);
    spec("move", instances, &[("move", &["container"], to)])
}

fn unmet(placeholder: impl Into<Placeholder>, drawing: &str, lack: Lack) -> Unmet {
    Unmet {
        placeholder: placeholder.into(),
        drawing: drawing.to_owned(),
        lack,
    }
}

fn missing(error: BuildError) -> Vec<Unmet> {
    match error {
        BuildError::UnmetNeeds { unmet, .. } => unmet,
        other => panic!("{other}"),
    }
}

fn redrawn(fits: Fits) -> Redraw {
    Redraw {
        of: vec!["container".to_owned()],
        drawing: "plain".to_owned(),
        fits,
        reason: "Too small to tell tubes apart.".to_owned(),
    }
}

#[test]
fn one_spec_plays_with_every_drawing_its_placeholder_is_filled_with() {
    let open = moving(vec![container([100.0, 200.0])]);
    let mut shown = Vec::new();
    for drawing in ["glass-tube", "plastic-tube"] {
        let named = moving(vec![InstanceSpec::scene(
            "container",
            drawing,
            [100.0, 200.0],
        )]);
        let cast = Cast::new().fill("container", drawing);
        let filled = build(&open, &cast).unwrap();
        assert_eq!(svg(&filled), svg(&build(&named, &Cast::new()).unwrap()));
        assert_eq!(filled.exit_state().instances["container"].asset, drawing);
        assert_eq!(filled.assets_used(), [drawing]);
        shown.push(svg(&filled));
    }
    assert_ne!(shown[0], shown[1]);
}

#[test]
fn placeholders_of_two_keys_take_two_fills_and_those_of_one_key_share_theirs() {
    let instances = |drawn: [Drawn; 3]| {
        let mut instances = vec![
            container([80.0, 200.0]),
            container([180.0, 200.0]),
            container([280.0, 200.0]),
        ];
        for (index, (instance, drawn)) in instances.iter_mut().zip(drawn).enumerate() {
            instance.id = format!("tube-{index}");
            instance.drawn = drawn;
        }
        spec("three", instances, &[])
    };
    let open = |key: &str| Drawn::Placeholder(key.into());
    let named = |name: &str| Drawn::Scene(name.to_owned());
    let cast = Cast::new()
        .fill("sample", "glass-tube")
        .fill("waste", "plastic-tube");
    let filled = build(
        &instances([open("sample"), open("waste"), open("sample")]),
        &cast,
    );
    let explicit = build(
        &instances([
            named("glass-tube"),
            named("plastic-tube"),
            named("glass-tube"),
        ]),
        &cast,
    );
    assert_eq!(svg(&filled.unwrap()), svg(&explicit.unwrap()));
}

#[test]
fn a_view_and_a_part_of_a_fill_are_shown_in_its_place() {
    let cast = Cast::new()
        .fill("container", Fill::new("plain").view("open", "glass-tube"))
        .fill("lid", "plastic-tube/cap");
    for (placeholder, drawing) in [
        (Placeholder::new("container"), "plain"),
        (Placeholder::new("container").view("open"), "glass-tube"),
        (
            Placeholder::new("container").view("open").part("cap"),
            "glass-tube/cap",
        ),
        (Placeholder::new("lid"), "plastic-tube/cap"),
        (Placeholder::new("lid").part("knob"), "plastic-tube/knob"),
    ] {
        let at = [100.0, 200.0];
        let filled = build(
            &moving(vec![InstanceSpec::placeholder(
                "container",
                placeholder,
                at,
            )]),
            &cast,
        );
        let named = build(
            &moving(vec![InstanceSpec::scene("container", drawing, at)]),
            &cast,
        );
        assert_eq!(svg(&filled.unwrap()), svg(&named.unwrap()), "{drawing}");
    }
}

/// Plays the act of its tool and turns part `cap` of its item.
fn uncap() -> Composite {
    let inner = |animation: &str, role: &str, params| CompositeStep {
        animation: animation.to_owned(),
        roles: vec![role.to_owned()],
        params,
        start: 0.0,
        end: 1.0,
    };
    let turn = Params::new().with("rotate", 20.0);
    Composite {
        roles: vec!["item".to_owned(), "tool".to_owned()],
        beats: 1.0,
        params: Params::new(),
        steps: vec![
            inner("tween", "item", turn.clone().with("part", "param:part")),
            inner("act:tool", "tool", turn.with("part", "knob")),
        ],
    }
}

#[test]
fn a_composite_acts_on_placeholders_and_needs_what_its_steps_and_acts_need() {
    let (mut registry, theme) = (registry(), THEME.build());
    registry.register_composite("uncap", uncap());
    let scene = |item: Drawn, tool: Drawn| {
        let mut instances = vec![container([100.0, 200.0]), container([250.0, 200.0])];
        "tool".clone_into(&mut instances[1].id);
        instances[0].drawn = item;
        instances[1].drawn = tool;
        let part = Params::new().with("part", "cap");
        spec(
            "uncap",
            instances,
            &[("uncap", &["container", "tool"], part)],
        )
    };
    let build = |spec: &SceneSpec, cast: &Cast| {
        SceneBuilder::from_spec(spec.clone(), &registry, &theme)
            .cast(cast)
            .build()
            .map(|built| svg(&built.output))
    };
    let open = scene(
        Drawn::Placeholder("container".into()),
        Drawn::Placeholder("tool".into()),
    );
    let named = scene(
        Drawn::Scene("glass-tube".to_owned()),
        Drawn::Scene("plastic-tube".to_owned()),
    );
    let cast = Cast::new()
        .fill("container", "glass-tube")
        .fill("tool", "plastic-tube");
    assert_eq!(build(&open, &cast), build(&named, &cast));

    let needs = open.needs(&registry).unwrap();
    assert!(
        needs.placeholders[&"container".into()]
            .parts
            .contains("cap")
    );
    assert!(!needs.placeholders[&"container".into()].act);
    assert!(needs.placeholders[&"tool".into()].act);
    let error = build(
        &open,
        &Cast::new().fill("container", "plain").fill("tool", "plain"),
    );
    assert_eq!(
        missing(error.unwrap_err()),
        [
            unmet("container", "plain", Lack::Part("cap".to_owned())),
            unmet("tool", "plain", Lack::Act),
        ]
    );

    let knobless = tube(24).replace("part-knob", "part-ring");
    registry.register_asset("knobless", SvgAsset::parse(&knobless).unwrap());
    let cast = cast.fill("tool", "knobless");
    assert_eq!(
        open.unmet(&cast, &registry).unwrap(),
        [unmet("tool", "knobless", Lack::Part("knob".to_owned()))]
    );
}

#[test]
fn a_key_the_cast_lacks_fails_naming_scene_instance_and_key() {
    let expected = |instance: &str| BuildError::Unfilled {
        scene: "move".to_owned(),
        instance: instance.to_owned(),
        key: "container".to_owned(),
    };
    let open = moving(vec![container([100.0, 200.0])]);
    let error = build(&open, &Cast::new().fill("lid", "plain")).unwrap_err();
    assert_eq!(error, expected("container"));
    assert_eq!(
        error.to_string(),
        "scene `move`: the cast fills no `container`, which `container` stands for"
    );
    let shelf = InstanceSpec::redraw("shelf", redrawn(Fits::Any), [50.0, 200.0]);
    let tube = InstanceSpec::scene("container", "plain", [100.0, 200.0]);
    assert_eq!(
        build(&moving(vec![tube, shelf]), &Cast::new()).unwrap_err(),
        expected("shelf")
    );
}

#[test]
fn a_redraw_shows_its_own_drawing_where_it_fits_and_fails_elsewhere() {
    let scene = |redraw| {
        let instance = InstanceSpec::redraw("container", redraw, [100.0, 200.0]);
        moving(vec![instance])
    };
    let glass = || Fits::Drawings(BTreeSet::from(["glass-tube".to_owned()]));
    let named = moving(vec![InstanceSpec::scene(
        "container",
        "plain",
        [100.0, 200.0],
    )]);
    let named = svg(&build(&named, &Cast::new()).unwrap());
    let cast = Cast::new().fill("container", "glass-tube");
    for fits in [Fits::Any, glass()] {
        assert_eq!(svg(&build(&scene(redrawn(fits)), &cast).unwrap()), named);
    }
    let error = build(
        &scene(redrawn(glass())),
        &Cast::new().fill("container", "plastic-tube"),
    );
    assert_eq!(
        error.unwrap_err().to_string(),
        "scene `move`: redraw `container` does not fit `plastic-tube`, which fills `container`"
    );
    let keyless = Redraw {
        of: Vec::new(),
        ..redrawn(Fits::Any)
    };
    let mute = Redraw {
        reason: " \n".to_owned(),
        ..redrawn(Fits::Any)
    };
    for (redraw, error) in [
        (keyless, RedrawError::NoKeys),
        (mute, RedrawError::NoReason),
    ] {
        assert_eq!(
            build(&scene(redraw), &cast).unwrap_err(),
            BuildError::InvalidRedraw {
                scene: "move".to_owned(),
                instance: "container".to_owned(),
                error,
            }
        );
    }
}

#[test]
fn everything_the_fills_lack_is_listed_at_once_and_known_before_a_build() {
    let mut lid = InstanceSpec::placeholder("lid", "lid", [0.0, 0.0]).attach("container", "mouth");
    lid.released.insert("knob".to_owned());
    let mut section = InstanceSpec::placeholder(
        "section",
        Placeholder::new("container").view("section"),
        [300.0, 200.0],
    );
    section.pose.opacity = 0.5;
    let mut scene = moving(vec![
        container([100.0, 200.0]).state("open").slot("body", "ink"),
        lid,
        InstanceSpec::scene("drop", "plain", [0.0, 0.0])
            .scale(0.1)
            .inside("container"),
        section,
    ]);
    scene.steps[0].animation = "set-state".to_owned();
    scene.steps[0].params = Params::new().with("to", "shut");
    let registry = registry();
    let needs = scene.needs(&registry).unwrap();
    let tube = &needs.placeholders[&"container".into()];
    assert!(tube.anchors.contains("mouth") && tube.inside && tube.slots.contains("body"));
    assert!(tube.states.iter().eq(["open", "shut"]));
    assert!(needs.unresolved.is_empty());

    let cast = Cast::new()
        .fill("container", "plain")
        .fill("lid", "nowhere");
    let expected = [
        unmet("container", "plain", Lack::Anchor("mouth".to_owned())),
        unmet("container", "plain", Lack::State("open".to_owned())),
        unmet("container", "plain", Lack::State("shut".to_owned())),
        unmet("container", "plain", Lack::Inside),
        unmet(
            Placeholder::new("container").view("section"),
            "plain",
            Lack::View("section".to_owned()),
        ),
        unmet("lid", "nowhere", Lack::Asset),
    ];
    assert_eq!(scene.unmet(&cast, &registry).unwrap(), expected);
    let error = build(&scene, &cast).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("placeholder `container`, filled by `plain`, has no anchor `mouth`, "),
        "{error}"
    );
    assert_eq!(missing(error), expected);
}

#[test]
fn steps_and_displays_state_what_they_need_of_their_targets() {
    let registry = registry();
    let needs = |animation: &str, params: Params| {
        let instances = vec![
            InstanceSpec::scene("item", "plain", [30.0, 100.0]),
            container([100.0, 200.0]),
        ];
        let targets: &[&str] = match animation {
            "place-into" | "contain" => &["item", "container"],
            _ => &["container"],
        };
        let mut scene = spec("needs", instances, &[(animation, targets, params)]);
        scene.camera = Some(CameraSpec {
            target: "container".to_owned(),
            zoom: 1.0,
        });
        let needs = scene.needs(&registry).unwrap();
        assert!(needs.unresolved.is_empty());
        needs.placeholders[&"container".into()].clone()
    };
    let placed = needs("place-into", Params::new());
    assert!(placed.inside && placed.anchors.contains("mouth"));
    let contained = needs("contain", Params::new());
    assert!(contained.inside && contained.anchors.is_empty());
    let pulled = needs("pull", Params::new().with("point", "grip"));
    assert!(pulled.anchors.contains("grip"));
    let broken = needs("fragment", Params::new().with("part", "cap"));
    assert!(broken.parts.contains("cap"));
    assert_eq!(needs("camera", Params::new()), DrawingNeeds::default());

    let mut hung = container([100.0, 200.0]).part_role("root", "ink");
    let mut mechanics = Mechanics::default();
    mechanics
        .parts
        .insert("cap".to_owned(), PartMechanics::default());
    hung.mechanics = Some(mechanics);
    let mut scene = spec("display", vec![hung], &[]);
    scene.displays = vec![
        serde_json::from_value::<DisplaySpec>(
            json!({"key": "t", "style": "lcd", "instance": "container"}),
        )
        .unwrap(),
    ];
    let needs = scene.needs(&registry).unwrap();
    let tube = &needs.placeholders[&"container".into()];
    assert!(tube.anchors.contains("display"));
    assert!(tube.parts.iter().eq(["cap", "root"]));
}

/// Cuts `part` out of `container` as `piece` and turns the piece about its `grip`.
fn cutting(drawn: Drawn, part: &str) -> SceneSpec {
    let mut whole = container([100.0, 200.0]);
    whole.drawn = drawn;
    let cut = Params::new().with("part", part).with("as", "piece");
    let mut scene = spec("cut", vec![whole], &[("release", &["container"], cut)]);
    scene.steps[0].end = 0.5;
    scene
}

#[test]
fn a_released_piece_keeps_the_kind_of_its_source_and_takes_the_cast_of_the_next_scene() {
    let (registry, theme) = (registry(), THEME.build());
    let open = cutting(Drawn::Placeholder("container".into()), "cap");
    let first = build(&open, &Cast::new().fill("container", "glass-tube")).unwrap();
    let piece = first.instances().iter().find(|shown| shown.id == "piece");
    let piece = piece.unwrap();
    assert_eq!(
        piece.drawn,
        Drawn::Placeholder(Placeholder::new("container").part("cap"))
    );
    assert_eq!(piece.drawing, "glass-tube/cap");

    let cast = Cast::new().fill("container", "plastic-tube");
    let next = SceneBuilder::new("next", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&first)
        .cast(&cast)
        .build()
        .unwrap()
        .output;
    let shown = &next.entry_state().instances;
    assert_eq!(shown["container"].asset, "plastic-tube");
    assert_eq!(shown["piece"].asset, "plastic-tube/cap");

    let cast = Cast::new().fill("container", "glass-tube");
    let own = cutting(Drawn::Scene("plastic-tube".to_owned()), "cap");
    let drawn = Redraw {
        drawing: "plastic-tube".to_owned(),
        ..redrawn(Fits::Drawings(BTreeSet::from(["glass-tube".to_owned()])))
    };
    let redrawn_piece = Drawn::Redraw(Redraw {
        drawing: "plastic-tube/cap".to_owned(),
        ..drawn.clone()
    });
    for (scene, expected) in [
        (own, Drawn::Scene("plastic-tube/cap".to_owned())),
        (cutting(Drawn::Redraw(drawn), "cap"), redrawn_piece),
    ] {
        let built = build(&scene, &cast).unwrap();
        let piece = built.instances().iter().find(|shown| shown.id == "piece");
        assert_eq!(piece.unwrap().drawn, expected);
    }
}

#[test]
fn a_piece_of_a_part_is_cut_from_the_asset_holding_both() {
    let registry = registry();
    let open = |part| cutting(Drawn::Placeholder("container".into()), part);
    let cast = Cast::new().fill("container", "plant/leaf");
    let built = build(&open("cap"), &cast).unwrap();
    assert_eq!(built.exit_state().instances["piece"].asset, "plant/cap");
    assert_eq!(
        missing(build(&open("root"), &cast).unwrap_err()),
        [unmet(
            "container",
            "plant/leaf",
            Lack::Part("root".to_owned())
        )]
    );

    let mut riding = open("cap");
    let turn = Params::new().with("part", "knob").with("rotate", 10.0);
    riding.steps.push(StepSpec {
        start: 1.0,
        ..step("tween", &["piece"], turn)
    });
    let needs = riding.needs(&registry).unwrap();
    let piece = Placeholder::new("container").part("cap");
    assert!(
        needs.placeholders[&"container".into()]
            .parts
            .iter()
            .eq(["cap"])
    );
    assert!(needs.placeholders[&piece].parts.iter().eq(["knob"]));
    assert!(needs.unresolved.is_empty());
    assert_eq!(
        riding.unmet(&cast, &registry).unwrap(),
        [unmet(piece, "plant/cap", Lack::Part("knob".to_owned()))]
    );
}

#[test]
fn ids_a_scene_does_not_list_are_reported_unresolved() {
    let mut registry = registry();
    registry.register_composite("uncap", uncap());
    let lid = InstanceSpec::placeholder("lid", "lid", [0.0, 0.0]).attach("rack", "mouth");
    let mut scene = spec(
        "next",
        vec![lid],
        &[
            ("uncap", &["lid", "tool"], Params::new().with("part", "cap")),
            ("fade", &["container"], Params::new()),
        ],
    );
    scene.continues = Some("first".to_owned());
    scene.camera = Some(CameraSpec {
        target: "bench".to_owned(),
        zoom: 2.0,
    });
    let needs = scene.needs(&registry).unwrap();
    let ids = ["bench", "container", "rack", "tool"];
    assert!(needs.unresolved.iter().eq(ids), "{:?}", needs.unresolved);
    assert!(needs.placeholders[&"lid".into()].parts.contains("cap"));
}

#[test]
fn an_instance_states_one_kind_and_nothing_unknown() {
    let read = |keys: Value| {
        let mut instance = json!({"id": "tube", "at": [1, 2], "scale": 2});
        instance
            .as_object_mut()
            .unwrap()
            .extend(keys.as_object().unwrap().clone());
        serde_json::from_value::<InstanceSpec>(instance)
    };
    let redraw = json!({"of": ["container"], "drawing": "plain", "fits": ["glass-tube"], "reason": "Small."});
    for (keys, drawn) in [
        (
            json!({"placeholder": "container"}),
            Drawn::Placeholder("container".into()),
        ),
        (
            json!({"placeholder": {"key": "container", "view": "above", "part": "cap"}}),
            Drawn::Placeholder(Placeholder::new("container").view("above").part("cap")),
        ),
        (
            json!({"redraw": redraw}),
            Drawn::Redraw(Redraw {
                reason: "Small.".to_owned(),
                ..redrawn(Fits::Drawings(BTreeSet::from(["glass-tube".to_owned()])))
            }),
        ),
        (
            json!({"redraw": {"of": ["container"], "drawing": "plain", "fits": "any", "reason": "Small."}}),
            Drawn::Redraw(Redraw {
                reason: "Small.".to_owned(),
                ..redrawn(Fits::Any)
            }),
        ),
        (
            json!({"drawing": "plain"}),
            Drawn::Scene("plain".to_owned()),
        ),
    ] {
        let instance = read(keys.clone()).unwrap();
        assert_eq!(instance.drawn, drawn);
        let written = serde_json::to_value(&instance).unwrap();
        for (key, value) in keys.as_object().unwrap() {
            assert_eq!(&written[key], value);
        }
        assert_eq!(
            serde_json::from_value::<InstanceSpec>(written).unwrap(),
            instance
        );
    }
    let error = serde_json::from_value::<Drawn>(json!("plain")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected exactly one of `placeholder`"),
        "{error}"
    );
    for (keys, message) in [
        (json!({}), "needs one of `placeholder`"),
        (
            json!({"placeholder": "container", "drawing": "plain"}),
            "has only one of `placeholder`",
        ),
        (json!({"asset": "plain"}), "unknown field `asset`"),
        (
            json!({"placeholder": {"key": "container", "veiw": "above"}}),
            "a placeholder is a key or a table",
        ),
        (
            json!({"drawing": "plain", "asset": "plain"}),
            "unknown field `asset`",
        ),
    ] {
        let error = read(keys).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn the_manifest_lists_the_kind_of_every_instance() {
    let scene = moving(vec![
        InstanceSpec::placeholder(
            "container",
            Placeholder::new("container").view("open"),
            [100.0, 200.0],
        ),
        InstanceSpec::redraw("shelf", redrawn(Fits::Any), [50.0, 200.0]),
        InstanceSpec::scene("check", "plain", [350.0, 100.0]),
    ]);
    let cast = Cast::new().fill("container", Fill::new("plain").view("open", "glass-tube"));
    let mut manifest = Manifest::default();
    manifest.add_scene(&build(&scene, &cast).unwrap());
    let manifest: Value = serde_json::from_str(&manifest.to_json()).unwrap();
    assert_eq!(
        manifest["scenes"][0]["instances"],
        json!([
            {"id": "container", "drawing": "glass-tube", "kind": "placeholder", "key": "container", "view": "open", "part": null},
            {"id": "shelf", "drawing": "plain", "kind": "redraw", "of": ["container"], "fits": "any", "reason": "Too small to tell tubes apart."},
            {"id": "check", "drawing": "plain", "kind": "scene"},
        ])
    );
}

#[test]
fn a_builder_places_each_kind_as_a_spec_does() {
    let (registry, theme) = (registry(), THEME.build());
    let cast = Cast::new().fill("container", "glass-tube");
    let built = SceneBuilder::new("s", VIEW, Duration::from_secs(1), &registry, &theme)
        .placeholder("tube", "container".to_owned(), [100.0, 200.0])
        .redraw("shelf", redrawn(Fits::Any), [200.0, 200.0])
        .scene("check", "plain", [300.0, 200.0])
        .cast(&cast)
        .build()
        .unwrap();
    let shown: Vec<_> = built
        .output
        .instances()
        .iter()
        .map(|instance| (instance.id.as_str(), instance.drawing.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("tube", "glass-tube"),
            ("shelf", "plain"),
            ("check", "plain")
        ]
    );
}

#[test]
fn a_cast_is_checked_for_the_keys_it_fills_alone() {
    let view = || Placeholder::new("container").view("above");
    let scene = moving(vec![
        InstanceSpec::placeholder("container", view().part("cap"), [100.0, 200.0]),
        InstanceSpec::placeholder("lid", "lid", [200.0, 200.0]),
    ]);
    let registry = registry();
    assert_eq!(scene.unmet(&Cast::new(), &registry).unwrap(), []);
    let blind = Cast::new().fill("container", "glass-tube");
    assert_eq!(
        scene.unmet(&blind, &registry).unwrap(),
        [unmet(view(), "glass-tube", Lack::View("above".to_owned()))]
    );
    let mut scene = scene;
    scene.steps = vec![step(
        "tween",
        &["container"],
        Params::new().with("part", "lens").with("rotate", 5.0),
    )];
    let seen = Cast::new().fill("container", Fill::new("plain").view("above", "glass-tube"));
    let lacking = scene.unmet(&seen, &registry).unwrap();
    assert_eq!(
        lacking[0].to_string(),
        "part `cap` of view `above` of placeholder `container`, filled by `glass-tube/cap`, has no part `lens`"
    );
    assert_eq!(lacking.len(), 1);
}

#[test]
fn steps_that_name_nothing_of_a_drawing_need_nothing_and_unknown_ones_fail() {
    let registry = registry();
    let needs = |animation: &str, targets: &[&str], params: Params| {
        let instances = vec![container([100.0, 200.0])];
        spec("needs", instances, &[(animation, targets, params)]).needs(&registry)
    };
    for (animation, targets) in [
        ("fragment", &["container"][..]),
        ("release", &["container"]),
        ("place-into", &["container"]),
        ("pull", &["container"]),
        ("fade", &["container"]),
        ("light", &["container"]),
        ("hold", &[]),
    ] {
        let found = needs(animation, targets, Params::new().with("part", 1.0)).unwrap();
        assert_eq!(
            found.placeholders[&"container".into()],
            DrawingNeeds::default(),
            "{animation}"
        );
    }
    assert_eq!(
        needs("vanish", &["container"], Params::new()).unwrap_err(),
        BuildError::UnknownAnimation {
            scene: "needs".to_owned(),
            name: "vanish".to_owned(),
        }
    );
    let excess = needs("wither", &["container", "container"], Params::new()).unwrap();
    assert!(
        excess.placeholders[&"container".into()]
            .parts
            .iter()
            .eq(["solid"])
    );
}

#[test]
fn a_display_of_the_scene_needs_nothing_of_its_drawings() {
    let mut scene = moving(vec![container([100.0, 200.0])]);
    let display = json!({"key": "room.temperature", "style": "lcd", "at": [50.0, 50.0]});
    scene.displays = vec![serde_json::from_value(display).unwrap()];
    let needs = scene.needs(&registry()).unwrap();
    assert_eq!(
        needs.placeholders[&"container".into()],
        DrawingNeeds::default()
    );
    assert!(needs.unresolved.is_empty());
}
