//! What a drawing states of what comes out of it, its paints and its material, read by scenes.

use std::collections::BTreeMap;
use std::time::Duration;

use svgoat::asset::{AssetError, OffenceKind};
use svgoat::liquid::{Carried, Extract, Liquid, LiquidError, Mixed, Uptake};
use svgoat::state::PartState;
use svgoat::theme::PaintError;
use svgoat::{
    Asset, BuildError, Cast, Composite, Fill, Fits, Fracture, Grains, InstanceSpec, Lack, Material,
    MaterialError, Mechanics, MechanicsError, ParamValue, Params, Placeholder, Rect, Redraw,
    Registry, RenderCtx, Scene, SceneBuilder, StandardScene, SvgAsset,
};
use svgoat_test_support::theme::{DEFAULT, ThemeFixture};

/// A square drawing whose root carries `says`.
fn drawing(says: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -20 40 40" {says}><rect x="-15" y="-15" width="30" height="30" fill="role:ink"/><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#
    )
}

fn parse(says: &str) -> Result<SvgAsset, AssetError> {
    SvgAsset::parse(&drawing(says))
}

#[test]
fn a_drawing_states_its_paints_and_material_and_shows_neither() {
    let asset =
        parse("data-paints=\" powder:bark\n extract:leaf-green \" data-material=\"chitin\"")
            .unwrap();
    assert_eq!(
        asset.info().paints,
        BTreeMap::from([
            ("extract".to_owned(), "leaf-green".to_owned()),
            ("powder".to_owned(), "bark".to_owned()),
        ])
    );
    assert_eq!(asset.info().material.as_deref(), Some("chitin"));
    assert!(!asset.render().to_string().contains("data-"));

    let silent = parse("").unwrap();
    assert!(silent.info().paints.is_empty());
    assert_eq!(silent.info().material, None);
}

#[test]
fn a_malformed_or_repeated_paint_is_refused() {
    for word in [
        "powder",
        ":bark",
        "powder:",
        "a:b:c",
        "a/b:bark",
        "powder:bark/40",
        "powder:Bark",
    ] {
        assert_eq!(
            parse(&format!("data-paints=\"extract:bark {word}\"")).unwrap_err(),
            AssetError::BadPaint(word.to_owned())
        );
    }
    assert_eq!(
        parse("data-paints=\"powder:bark powder:ink\"").unwrap_err(),
        AssetError::Duplicate {
            kind: "paint",
            name: "powder".to_owned(),
        }
    );
}

#[test]
fn paints_and_material_stand_on_the_root_alone() {
    for attribute in ["data-paints", "data-material"] {
        let below = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><g {attribute}="powder:bark"/></svg>"#
        );
        let AssetError::Unsafe(offences) = SvgAsset::parse(&below).unwrap_err() else {
            panic!("{attribute} is refused by the sanitiser");
        };
        assert_eq!(
            offences[0].kind,
            OffenceKind::Attribute(attribute.to_owned())
        );
    }
}

const THEME: ThemeFixture = ThemeFixture {
    min_delta_e: 0.0,
    roles: &[
        ("sample", "#3F7D3A", None),
        ("bark", "#7A4A21", None),
        ("bloom", "#9BC53D", None),
    ],
    ..DEFAULT
};

const TUBE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 100">
<defs><clipPath id="inner"><path d="M6 4H54V94H6Z"/></clipPath><path id="inside" d="M6 4H54V94H6Z"/></defs>
<g clip-path="url(#inner)" stroke="none"><g id="part-liquid"><rect x="6" y="4" width="48" height="90" fill="role:paper"/></g></g>
<path d="M4 4V96H56V4" fill="none" stroke="role:ink" stroke-width="4"/>
<circle id="anchor-origin" cx="30" cy="98" r="1"/><circle id="anchor-inside" cx="30" cy="94" r="1"/>
<circle id="anchor-mouth" cx="30" cy="4" r="1"/><circle id="anchor-pivot-liquid" cx="30" cy="94" r="1"/></svg>"#;

const GRAIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4">
<circle id="anchor-origin" cx="2" cy="2" r="1"/><circle cx="2" cy="2" r="1" fill="role:ink"/></svg>"#;

const PLANT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" data-paints="powder:bark" data-material="chitin">
<g id="part-leaf"><rect x="4" y="4" width="30" height="30" fill="role:ink"/></g></svg>"#;

const LEAF: &str = r#"data-paints="powder:sample extract:bloom" data-material="lamina""#;

const BEETLE: &str = r#"data-paints="powder:bark extract:bark" data-material="chitin""#;

fn registry() -> Registry {
    let mut registry = Registry::standard();
    for (name, says) in [
        ("leaf", LEAF),
        ("beetle", BEETLE),
        ("dried", ""),
        ("charred", r#"data-paints="powder:ink""#),
        ("silent", ""),
        ("odd", r#"data-paints="powder:nacre" data-material="nacre""#),
        ("heavy", r#"data-material="lead""#),
        ("tough", r#"data-material="horn""#),
        ("cursed", r#"data-material="void""#),
    ] {
        registry.register_asset(name, parse(says).unwrap());
    }
    for (name, svg) in [("tube", TUBE), ("grain", GRAIN), ("plant", PLANT)] {
        registry.register_asset(name, SvgAsset::parse(svg).unwrap());
    }
    registry
        .register_material(
            "lamina",
            Material::new().toughness(2.4e4).smallest(4.0).seconds(0.2),
        )
        .register_material(
            "chitin",
            Material::new().toughness(1.4e4).smallest(6.0).seconds(0.02),
        )
        .register_material("horn", Material::new().toughness(1.0e4))
        .register_material("lead", Material::new().density(11.0))
        .register_material("void", Material::new().toughness(0.0));
    registry
}

/// The scene of `instances` with `steps` of half a second from 0.5 s, played with `cast`.
fn build(
    instances: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], Params)],
    cast: &Cast,
) -> Result<StandardScene, BuildError> {
    build_from(&registry(), instances, steps, cast)
}

fn build_from(
    registry: &Registry,
    instances: Vec<InstanceSpec>,
    steps: &[(&str, &[&str], Params)],
    cast: &Cast,
) -> Result<StandardScene, BuildError> {
    let theme = THEME.build();
    let view = Rect::new(0.0, 0.0, 240.0, 240.0);
    let mut scene =
        SceneBuilder::new("grind", view, Duration::from_secs(2), registry, &theme).cast(cast);
    for instance in instances {
        scene = scene.instance_spec(instance);
    }
    for (animation, targets, params) in steps {
        let end = if *animation == "fragment" { 0.5 } else { 1.0 };
        scene = scene.step(*animation, targets, 0.5, end, params.clone());
    }
    scene.build().map(|built| built.output)
}

fn sample(fill: impl Into<Fill>) -> Cast {
    Cast::new().fill("sample", fill)
}

fn svg(scene: &StandardScene) -> String {
    scene.render(&RenderCtx::default()).into_string()
}

fn powder(role: &str) -> InstanceSpec {
    InstanceSpec::scene("powder", "grain", [40.0, 200.0])
        .grains(Grains::new(3))
        .role(role)
}

fn blow() -> Params {
    Params::new().with("energy", 1.0e6)
}

/// A piece of the sample broken by a blow, its powder in `role`.
fn ground(role: &str, fracture: Fracture, cast: &Cast) -> Result<StandardScene, BuildError> {
    let piece = InstanceSpec::placeholder("piece", "sample", [120.0, 120.0])
        .mechanics(Mechanics::default().fracture(fracture.grinds_into("powder")));
    build(
        vec![powder(role), piece],
        &[("fragment", &["piece"], blow())],
        cast,
    )
}

#[test]
fn one_scene_grinds_each_fill_into_its_own_powder_by_its_own_material() {
    let mut shown = Vec::new();
    for (fill, role, toughness, smallest) in [
        ("leaf", "sample", 2.4e4, 4.0),
        ("beetle", "bark", 1.4e4, 6.0),
    ] {
        let cast = sample(fill);
        let read = ground("paint:sample/powder", Fracture::of("sample"), &cast).unwrap();
        let stated = ground(role, Fracture::new(toughness, smallest), &cast).unwrap();
        assert_eq!(svg(&read), svg(&stated), "{fill}");
        assert_eq!(
            read.exit_state().instances["powder"].role.as_deref(),
            Some(role)
        );
        let pieces = read
            .exit_state()
            .instances
            .keys()
            .filter(|id| id.starts_with("piece"));
        shown.push(pieces.count());
    }
    assert_ne!(shown[0], shown[1]);
}

#[test]
fn a_value_the_scene_states_wins_over_that_of_the_material() {
    let cast = sample("beetle");
    let read = |fracture| svg(&ground("ink", fracture, &cast).unwrap());
    assert_eq!(
        read(Fracture::of("sample").smallest(9.0)),
        read(Fracture::new(1.4e4, 9.0))
    );
    assert_eq!(
        read(Fracture::of("sample").toughness(2.0e4)),
        read(Fracture::new(2.0e4, 6.0))
    );
}

/// A tube shaken with a powder in it, its liquid stating `paint` for each of its paints, and
/// `uptake` how long it takes to take up the powder.
fn try_wet(
    paints: [&str; 4],
    uptake: (Option<f64>, Option<Placeholder>),
    cast: &Cast,
) -> Result<StandardScene, BuildError> {
    let [carried, tint, extract, mixed] = paints.map(str::to_owned);
    let (seconds, material) = uptake;
    let liquid = Liquid {
        carries: vec![Carried {
            share: 0.05,
            sedimentation: 0.0,
            paint: carried,
            takes_up: Some(Uptake {
                mass: "powder".to_owned(),
                seconds,
                material,
                shaking: 0.1,
                stirring: 50.0,
                tint: Some(tint),
            }),
        }],
        extracts: vec![Extract {
            paint: extract,
            share: 0.1,
        }],
        mixed: vec![Mixed {
            paint: mixed,
            share: 0.2,
        }],
        ..Liquid::default()
    };
    let half = PartState {
        scale_y: 0.5,
        ..PartState::default()
    };
    let tube = InstanceSpec::scene("tube", "tube", [80.0, 200.0])
        .part("liquid", half)
        .liquid(liquid)
        .mechanics(Mechanics::default());
    let powder = InstanceSpec::scene("powder", "grain", [0.0, 0.0])
        .grains(Grains::new(12))
        .inside("tube");
    let away = Params::new().with("translate", [60.0, 0.0]);
    build(vec![tube, powder], &[("tween", &["tube"], away)], cast)
}

fn wet(
    paints: [&str; 4],
    uptake: (Option<f64>, Option<Placeholder>),
    cast: &Cast,
) -> StandardScene {
    try_wet(paints, uptake, cast).unwrap()
}

#[test]
fn a_scene_that_reads_only_paints_keeps_the_numbers_it_states() {
    let cast = sample("beetle");
    let broken = |role: &str| svg(&ground(role, Fracture::new(2.0e4, 5.0), &cast).unwrap());
    assert_eq!(broken("paint:sample/powder"), broken("bark"));
    let stirred = |paint: &str| svg(&wet([paint; 4], (Some(0.1), None), &cast));
    assert_eq!(stirred("paint:sample/powder"), stirred("role:bark"));
}

#[test]
fn an_uptake_needs_its_seconds_from_the_scene_or_the_material() {
    let failed = |material: Option<Placeholder>| {
        try_wet(["role:bark"; 4], (None, material), &sample("heavy")).unwrap_err()
    };
    assert_eq!(
        failed(None),
        BuildError::Liquid {
            scene: "grind".to_owned(),
            instance: "tube".to_owned(),
            error: LiquidError::Unstated("powder".to_owned()),
        }
    );
    assert_eq!(
        failed(Some("sample".into())),
        BuildError::Material {
            scene: "grind".to_owned(),
            drawing: "heavy".to_owned(),
            material: "lead".to_owned(),
            error: MaterialError::Unstated("seconds"),
        }
    );
}

#[test]
fn a_solid_that_takes_nothing_up_is_painted_from_the_cast() {
    let shown = |paint: &str| {
        let liquid = Liquid {
            carries: vec![Carried {
                share: 0.05,
                sedimentation: 0.0,
                paint: paint.to_owned(),
                takes_up: None,
            }],
            ..Liquid::default()
        };
        let tube = InstanceSpec::scene("tube", "tube", [80.0, 200.0]).liquid(liquid);
        svg(&build(vec![tube], &[], &sample("beetle")).unwrap())
    };
    assert_eq!(shown("paint:sample/powder"), shown("role:bark"));
}

#[test]
fn a_liquid_takes_the_paints_and_the_uptake_of_a_key_the_scene_does_not_draw() {
    let cast = sample("leaf").fill("other", "beetle");
    let seconds = |key: &str| (None, Some(Placeholder::new(key)));
    let read = wet(
        [
            "paint:sample/powder",
            "paint:sample/extract",
            "paint:other/extract",
            "paint:other/powder",
        ],
        seconds("sample"),
        &cast,
    );
    let roles = ["role:sample", "role:bloom", "role:bark", "role:bark"];
    let stated = |seconds| svg(&wet(roles, (Some(seconds), None), &cast));
    assert_eq!(svg(&read), stated(0.2));
    assert_eq!(svg(&wet(roles, seconds("other"), &cast)), stated(0.02));
    assert_ne!(stated(0.2), stated(0.02));
    let tube = &read.exit_state().instances["tube"];
    assert_eq!(tube.carries[0].paint, "role:sample");
}

#[test]
fn roles_slots_redraws_and_steps_read_a_paint_as_the_role_it_states() {
    let mut registry = registry();
    let slotted = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="9" height="9" fill="slot:body"/><g id="part-lid"><rect x="9" width="9" height="9" fill="role:ink"/></g></svg>"#,
    );
    registry.register_asset("slotted", slotted.unwrap());
    let link: Composite = serde_json::from_value(serde_json::json!({
        "roles": ["from", "to"],
        "beats": 1.0,
        "params": {"colour": "ink"},
        "steps": [{
            "animation": "connect", "roles": ["from", "to"],
            "params": {"role": "param:colour"}, "start": 0.0, "end": 1.0
        }],
    }))
    .unwrap();
    registry.register_composite("link", link);
    let shown = |paint: &str| {
        let redraw = Redraw {
            of: vec!["sample".to_owned()],
            drawing: "slotted".to_owned(),
            fits: Fits::Any,
            reason: "Shown in pieces.".to_owned(),
        };
        let instances = vec![
            InstanceSpec::redraw("chips", redraw, [40.0, 40.0]).slot("body", paint),
            InstanceSpec::scene("box", "slotted", [160.0, 160.0]).part_role("lid", paint),
        ];
        let ends: &[&str] = &["chips", "box"];
        let steps = [
            ("connect", ends, Params::new().with("role", paint)),
            ("link", ends, Params::new().with("colour", paint)),
        ];
        build_from(&registry, instances, &steps, &sample("beetle")).unwrap()
    };
    assert_eq!(svg(&shown("paint:sample/powder")), svg(&shown("bark")));
    assert_ne!(svg(&shown("bark")), svg(&shown("bloom")));
}

#[test]
fn a_view_speaks_for_itself_only_when_it_states_something() {
    let cast = sample(
        Fill::new("beetle")
            .view("dried", "dried")
            .view("charred", "charred"),
    );
    let role = |paint: &str| {
        build(vec![powder(paint)], &[], &cast)
            .map(|built| built.exit_state().instances["powder"].role.clone())
    };
    for (paint, expected) in [
        ("paint:sample/powder", "bark"),
        ("paint:sample/dried/powder", "bark"),
        ("paint:sample/charred/powder", "ink"),
    ] {
        assert_eq!(role(paint).unwrap().as_deref(), Some(expected), "{paint}");
    }
    let view = |view: &str| Placeholder::new("sample").view(view);
    let lacks = role("paint:sample/charred/extract").unwrap_err();
    let lack = Lack::Paint("extract".to_owned());
    assert_eq!(
        unmet(lacks),
        [(view("charred"), "charred".to_owned(), lack)]
    );
    let lack = Lack::View("raw".to_owned());
    assert_eq!(
        unmet(role("paint:sample/raw/powder").unwrap_err()),
        [(view("raw"), "beetle".to_owned(), lack)]
    );
    // It states paints and no material, so the main drawing gives the material alone.
    assert_eq!(
        svg(&ground("ink", Fracture::of(view("charred")), &cast).unwrap()),
        svg(&ground("ink", Fracture::of("sample"), &cast).unwrap())
    );
}

#[test]
fn a_silent_view_whose_main_drawing_is_missing_names_that_drawing_once() {
    let view = |view: &str| Placeholder::new("sample").view(view);
    let cast = sample(
        Fill::new("nowhere")
            .view("dried", "dried")
            .view("charred", "charred"),
    );
    for (seen, paint) in [
        ("dried", "paint:sample/dried/powder"),
        ("charred", "paint:sample/charred/powder"),
    ] {
        assert_eq!(
            unmet(ground(paint, Fracture::of(view(seen)), &cast).unwrap_err())
                .into_iter()
                .filter(|(placeholder, ..)| placeholder.view.is_some())
                .collect::<Vec<_>>(),
            [(view(seen), "nowhere".to_owned(), Lack::Asset)],
            "{seen}"
        );
    }
}

#[test]
fn a_part_that_fills_a_key_is_painted_and_made_as_the_drawing_it_is_cut_from() {
    let cast = sample("plant/leaf");
    let read = ground("paint:sample/powder", Fracture::of("sample"), &cast).unwrap();
    let stated = ground("bark", Fracture::new(1.4e4, 6.0), &cast).unwrap();
    assert_eq!(svg(&read), svg(&stated));
}

#[test]
fn a_material_gives_the_density_the_scene_leaves_out() {
    let fall = |mechanics: Mechanics, fill: &str| {
        let ball = InstanceSpec::scene("ball", "silent", [100.0, 60.0]).mechanics(mechanics);
        let floor = InstanceSpec::scene("seat", "silent", [120.0, 190.0])
            .mechanics(Mechanics::default().hold(svgoat::Hold::new(3.0, 0.3)));
        let steps: [(&str, &[&str], Params); 1] = [("release", &["ball"], Params::new())];
        svg(&build(vec![ball, floor], &steps, &sample(fill)).unwrap())
    };
    let read = || Mechanics::default().material("sample");
    assert_eq!(
        fall(read(), "heavy"),
        fall(Mechanics::default().density(11.0), "heavy")
    );
    assert_eq!(
        fall(read().density(2.0), "heavy"),
        fall(Mechanics::default().density(2.0), "heavy")
    );
    assert_eq!(fall(read(), "beetle"), fall(Mechanics::default(), "beetle"));
    assert_ne!(fall(read(), "heavy"), fall(read(), "beetle"));
}

/// What each entry of an [`BuildError::UnmetNeeds`] says.
fn unmet(error: BuildError) -> Vec<(Placeholder, String, Lack)> {
    match error {
        BuildError::UnmetNeeds { unmet, .. } => unmet
            .into_iter()
            .map(|unmet| (unmet.placeholder, unmet.drawing, unmet.lack))
            .collect(),
        other => panic!("{other}"),
    }
}

#[test]
fn needs_list_the_paints_and_the_material_of_a_key_the_scene_does_not_draw() {
    let registry = registry();
    let theme = THEME.build();
    let view = Rect::new(0.0, 0.0, 240.0, 240.0);
    let spec = SceneBuilder::new("grind", view, Duration::from_secs(2), &registry, &theme)
        .instance_spec(powder("paint:sample/powder"))
        .instance_spec(
            InstanceSpec::scene("chip", "silent", [120.0, 120.0])
                .mechanics(Mechanics::default().fracture(Fracture::of("sample"))),
        )
        .step(
            "connect",
            &["powder", "chip"],
            0.5,
            1.0,
            Params::new().with("role", "paint:sample/extract"),
        );
    let cast = sample("silent");
    let built = spec.cast(&cast).build().map(|_| ());
    let lacking = [
        Lack::Paint("extract".to_owned()),
        Lack::Paint("powder".to_owned()),
        Lack::Material,
    ];
    assert_eq!(
        unmet(built.unwrap_err()),
        lacking.map(|lack| ("sample".into(), "silent".to_owned(), lack))
    );

    let scene = build(vec![powder("paint:sample/powder")], &[], &sample("beetle")).unwrap();
    let needs = scene.spec().needs(&registry).unwrap();
    let sample = &needs.placeholders[&Placeholder::new("sample")];
    assert!(sample.paints.iter().eq(["powder"]));
    assert!(!sample.material);
}

#[test]
fn what_a_drawing_cannot_give_is_named() {
    let painted = |paint: &str, cast: &Cast| build(vec![powder(paint)], &[], cast).unwrap_err();
    let paint = "paint:sample/powder";
    assert_eq!(
        painted(paint, &Cast::new()).to_string(),
        "scene `grind`: the cast fills no `sample`, which `powder` needs"
    );
    assert_eq!(
        painted(paint, &sample("odd")).to_string(),
        "scene `grind`: `odd` states role `nacre` for its paint `powder`, which the theme lacks"
    );
    for missing in ["nowhere", "plant/stem"] {
        assert_eq!(
            unmet(painted(paint, &sample(missing))),
            [("sample".into(), missing.to_owned(), Lack::Asset)]
        );
    }
    for paint in [
        "paint:",
        "paint:sample",
        "paint:sample/",
        "paint:/powder",
        "paint:a/b/c/d",
        "paint:a/b/",
    ] {
        assert_eq!(
            painted(paint, &sample("beetle")),
            BuildError::Paint {
                scene: "grind".to_owned(),
                instance: "powder".to_owned(),
                error: PaintError::BadReference(paint.to_owned()),
            }
        );
    }
    for (fill, material, error) in [
        ("odd", "nacre", MaterialError::Unregistered),
        ("heavy", "lead", MaterialError::Unstated("toughness")),
        ("tough", "horn", MaterialError::Unstated("smallest")),
        (
            "cursed",
            "void",
            MaterialError::OutOfRange {
                setting: "toughness",
                value: 0.0,
            },
        ),
    ] {
        assert_eq!(
            ground("ink", Fracture::of("sample"), &sample(fill)).unwrap_err(),
            BuildError::Material {
                scene: "grind".to_owned(),
                drawing: fill.to_owned(),
                material: material.to_owned(),
                error,
            }
        );
    }
    let unstated = Fracture {
        smallest: None,
        ..Fracture::new(1.0, 1.0)
    };
    assert_eq!(
        ground("ink", unstated, &sample("beetle")).unwrap_err(),
        BuildError::Mechanics {
            scene: "grind".to_owned(),
            instance: "piece".to_owned(),
            error: MechanicsError::Unstated("fracture.smallest"),
        }
    );
}

#[test]
fn a_continued_instance_keeps_the_paint_it_was_given() {
    let (registry, theme) = (registry(), THEME.build());
    let first = build(vec![powder("paint:sample/powder")], &[], &sample("beetle")).unwrap();
    let view = Rect::new(0.0, 0.0, 240.0, 240.0);
    let next = SceneBuilder::new("rest", view, Duration::from_secs(1), &registry, &theme)
        .continues(&first)
        .build()
        .unwrap()
        .output;
    assert_eq!(
        next.exit_state().instances["powder"].role.as_deref(),
        Some("bark")
    );
}

#[test]
fn a_scene_file_names_a_material_by_its_key_or_by_a_view_of_it() {
    let read = |text: &str| serde_json::from_str::<Fracture>(text).unwrap();
    assert_eq!(read(r#"{"material": "sample"}"#), Fracture::of("sample"));
    let viewed = Fracture::of(Placeholder::new("sample").view("dried")).smallest(3.0);
    let text = r#"{"smallest":3.0,"material":{"key":"sample","view":"dried"}}"#;
    assert_eq!(read(text), viewed);
    assert_eq!(serde_json::to_string(&viewed).unwrap(), text);
}

#[test]
fn a_paint_in_a_list_of_a_step_is_read() {
    let marked = Params::new().with(
        "swatches",
        ParamValue::List(vec!["paint:sample/nothing".into()]),
    );
    let chips = InstanceSpec::scene("chip", "silent", [120.0, 120.0]);
    let error = build(vec![chips], &[("fade", &["chip"], marked)], &sample("leaf")).unwrap_err();
    assert_eq!(
        unmet(error),
        [(
            "sample".into(),
            "leaf".to_owned(),
            Lack::Paint("nothing".to_owned())
        )]
    );
}
