//! A liquid carrying a solid settles it into a pellet under a clear layer.

use core::f64::consts::FRAC_PI_2;
use core::time::Duration;
use svgoat_test_support::raster::{mixed_colour, painted_in};
use svgoat_test_support::theme::{MECHANICS, ThemeFixture};
use svgoat_test_support::vessels::{DROPPER, FLASK, TUB};

use svgoat::liquid::{Carried, Deposit, Liquid, LiquidError, Sediment};
use svgoat::render::Renderer;
use svgoat::state::{DifferenceKind, PartState};
use svgoat::timeline::{Key, Prop};
use svgoat::{
    AnimError, Animation, AnimationContext, BuildError, Built, InstanceSpec, ParamKind, ParamSpec,
    ParamValue, Params, Point, Rect, Registry, RenderCtx, Requirements, Scene, SceneBuilder,
    StandardScene, SvgAsset, TargetPath, TargetReq,
};

/// A jar whose inside, 32 by 52, is its `liquid` part when full.
const JAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><rect x="4" y="4" width="32" height="52"/></clipPath></defs>
<rect x="2" y="2" width="36" height="56"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="4" width="32" height="52" fill="slot:liquid" stroke="none"/></g></g>
<path d="M2 30H38V40H2Z"/>
<circle id="anchor-pivot-liquid" cx="20" cy="56" r="1"/>
</svg>"#;

/// Area of the inside of [`JAR`].
const FULL: f64 = 32.0 * 52.0;

/// A rotor drawn in section, turning about its upright axis through its pivot.
const ROTOR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 140" fill="role:paper" stroke="role:ink">
<path d="M20 130H180V95H20Z"/>
<g id="part-rotor"><path d="M40 70L60 20H140L160 70Z"/>
<circle id="anchor-right" cx="150" cy="66" r="1"/>
</g>
<circle id="anchor-origin" cx="100" cy="130" r="1"/>
<circle id="anchor-pivot-rotor" cx="100" cy="45" r="1"/>
</svg>"#;

/// A cone narrowing to its tip, its inside 32 wide and 52 deep, its `liquid` part filling the lowest
/// 39 of it.
const CONE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60" fill="role:paper" stroke="role:ink">
<defs><clipPath id="inner"><path d="M4 4H36L20 56Z"/></clipPath></defs>
<path d="M2 2H38L20 58Z"/>
<g clip-path="url(#inner)"><g id="part-liquid"><rect x="4" y="17" width="32" height="39" fill="slot:liquid" stroke="none"/></g></g>
</svg>"#;

/// Area of the inside of [`FLASK`] its `liquid` part covers when full.
const FLASK_FULL: f64 = 40.0 * 54.0 + 26.0 * 6.0 + 12.0 * 18.0;

/// Area of the inside of [`TUB`].
const TUB_FULL: f64 = 60.0 * 38.0;

const LIQUID: [f64; 3] = [112.0, 57.0, 208.0];
const DEBRIS: [f64; 3] = [138.0, 106.0, 42.0];

const THEME: ThemeFixture = ThemeFixture {
    roles: &[("liquid", "#7039D0", None), ("debris", "#8A6A2A", None)],
    ..MECHANICS
};

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("jar", SvgAsset::parse(JAR).expect("The jar parses."));
    registry.register_asset("rotor", SvgAsset::parse(ROTOR).expect("The rotor parses."));
    registry.register_asset("cone", SvgAsset::parse(CONE).expect("The cone parses."));
    registry.register_asset("flask", SvgAsset::parse(FLASK).expect("The flask parses."));
    registry.register_asset("tub", SvgAsset::parse(TUB).expect("The tub parses."));
    registry.register_asset(
        "dropper",
        SvgAsset::parse(DROPPER).expect("The dropper parses."),
    );
    registry.register_animation("whirl", Whirl);
    registry
}

/// Whirls its target 80 turns about its upright axis, or the target after it when `beyond` is
/// 1, and when `squash` is 1 grows it from flat to its drawn height meanwhile.
struct Whirl;

impl Animation for Whirl {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("rotor")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        ["beyond", "squash"]
            .into_iter()
            .map(|name| {
                ParamSpec::new(
                    name,
                    ParamKind::Number,
                    Some(ParamValue::Number(0.0)),
                    "Whether to.",
                )
            })
            .collect()
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let (start, end) = (context.start(), context.end());
        let target = usize::from(context.number("beyond", 0.0) > 0.5);
        context.whirl(
            TargetPath::Root(target),
            vec![Key::new(start, 0.0), Key::new(end, 80.0 * 360.0)],
        );
        if context.number("squash", 0.0) > 0.5 {
            context.change(
                TargetPath::Root(0),
                Prop::ScaleY,
                vec![Key::new(start, 0.0), Key::new(end, 1.0)],
            );
        }
        Ok(())
    }
}

/// A solid taking a fifth of the liquid it is afloat in, sinking too slowly to show under gravity
/// alone.
fn debris() -> Carried {
    Carried {
        share: 0.2,
        sedimentation: 1e-5,
        paint: "slot:debris".to_owned(),
        takes_up: None,
    }
}

/// A liquid carrying [`debris`].
fn suspension() -> Liquid {
    Liquid {
        carries: vec![debris()],
        ..Liquid::default()
    }
}

/// `pellet` of the one solid a liquid carries packed towards the floor under `afloat` of liquid
/// turbid with it.
fn lying(pellet: f64, afloat: f64) -> Sediment {
    Sediment {
        layers: vec![Deposit { pellet, afloat }],
        towards: FRAC_PI_2,
    }
}

/// Where the one solid `sediment` describes lies.
fn deposit(sediment: &Sediment) -> Deposit {
    let [layer] = sediment.layers.as_slice() else {
        panic!("The liquid carries one solid: {sediment:?}");
    };
    layer.clone()
}

/// The jar 0.4 full of [`suspension`].
fn jar() -> InstanceSpec {
    InstanceSpec::scene("jar", "jar", [120.0, 120.0])
        .slot("liquid", "liquid")
        .slot("debris", "debris")
        .part(
            "liquid",
            PartState {
                scale_y: 0.4,
                ..PartState::default()
            },
        )
        .liquid(suspension())
}

/// The jar riding the rim of the rotor.
fn mounted() -> [InstanceSpec; 2] {
    [
        InstanceSpec::scene("rotor", "rotor", [120.0, 230.0]),
        jar().attach("rotor", "right"),
    ]
}

/// A scene of `seconds` holding `instances` and playing `steps`, each an animation, its targets,
/// its start and end and its parameters.
fn scene(
    seconds: u64,
    instances: impl IntoIterator<Item = InstanceSpec>,
    steps: &[(&str, &[&str], f64, f64, Params)],
) -> Built<StandardScene> {
    let registry = registry();
    let theme = THEME.build();
    let mut builder = SceneBuilder::new(
        "settling",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(seconds),
        &registry,
        &theme,
    );
    for instance in instances {
        builder = builder.instance_spec(instance);
    }
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build().expect("The scene builds.")
}

/// The spin that settles what the jar's liquid carries.
fn spin() -> (&'static str, &'static [&'static str], f64, f64, Params) {
    (
        "spin",
        &["rotor"],
        0.5,
        2.5,
        Params::new().with("turns", 80.0).with("axis", "upright"),
    )
}

/// Where what the jar's liquid carries lies when the scene ends.
fn sediment(built: &Built<StandardScene>) -> Sediment {
    built.output.exit_state().instances["jar"]
        .sediment
        .clone()
        .expect("The jar's liquid carries a solid.")
}

/// Area of the outline the track `name` holds at `time` within the inside of [`JAR`], in the
/// jar's units.
fn area(built: &Built<StandardScene>, name: &str, time: f64) -> f64 {
    area_within(built, name, time, [4.0, 4.0, 36.0, 56.0])
}

/// Area of the outline the track `name` holds at `time` within the box from `left`, `top` to
/// `right`, `bottom`, in the jar's units.
fn area_within(
    built: &Built<StandardScene>,
    name: &str,
    time: f64,
    [left, top, right, bottom]: [f64; 4],
) -> f64 {
    let mut outline = built.output.timeline().tracks[name]
        .outline_at(time)
        .expect("The track holds an outline.");
    for (normal, level) in [
        (Point::new(1.0, 0.0), left),
        (Point::new(-1.0, 0.0), -right),
        (Point::new(0.0, 1.0), top),
        (Point::new(0.0, -1.0), -bottom),
    ] {
        let side = |point: Point| point.x * normal.x + point.y * normal.y - level;
        let mut kept = Vec::new();
        for (index, &point) in outline.iter().enumerate() {
            let previous = outline[(index + outline.len() - 1) % outline.len()];
            if (side(previous) >= 0.0) != (side(point) >= 0.0) {
                let fraction = side(previous) / (side(previous) - side(point));
                kept.push(Point::new(
                    previous.x + (point.x - previous.x) * fraction,
                    previous.y + (point.y - previous.y) * fraction,
                ));
            }
            if side(point) >= 0.0 {
                kept.push(point);
            }
        }
        outline = kept;
    }
    let twice: f64 = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(from, to)| from.x * to.y - to.x * from.y)
        .sum();
    twice.abs() / 2.0
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not within {tolerance} of {expected}"
    );
}

#[test]
fn a_jar_standing_still_keeps_what_its_liquid_carries_afloat() {
    let built = scene(3, [jar()], &[]);
    let sediment = deposit(&sediment(&built));
    assert!(sediment.pellet < 0.01 * 0.08, "{sediment:?}");
    near(sediment.afloat, 0.4, 0.004);
}

#[test]
fn a_spun_jar_packs_a_fifth_of_its_liquid_under_a_clear_layer_of_the_rest() {
    let built = scene(3, mounted(), &[spin()]);
    let sediment = sediment(&built);
    let layer = deposit(&sediment);
    near(layer.pellet, 0.08, 0.0008);
    near(layer.afloat, 0.0, 1e-9);
    assert!(libm::cos(sediment.towards) > 0.5, "{sediment:?}");
    near(
        area(&built, "jar--pellet-0-liquid", 3.0) / FULL,
        0.08,
        0.0008,
    );
    let surface = &built.output.timeline().tracks["jar--surface-liquid"];
    for tenth in 0..=30 {
        let outline = surface
            .outline_at(f64::from(tenth) / 10.0)
            .expect("The liquid has an outline.");
        assert!(
            outline
                .iter()
                .all(|corner| corner.x.is_finite() && corner.y.is_finite()),
            "{tenth}"
        );
    }
}

#[test]
fn a_jar_taken_off_the_rotor_keeps_its_pellet() {
    let spun = scene(3, mounted(), &[spin()]);
    let released = scene(
        5,
        mounted(),
        &[
            spin(),
            ("release", &["jar"], 3.0, 3.0, Params::new()),
            (
                "move",
                &["jar"],
                3.0,
                4.0,
                Params::new().with("by", [-60.0, -40.0]),
            ),
        ],
    );
    assert!(
        sediment(&released).close(&sediment(&spun)),
        "{:?} {:?}",
        sediment(&released),
        sediment(&spun)
    );
}

/// The jar 0.4 full, its pellet packed at its floor and its liquid clear.
fn settled() -> InstanceSpec {
    InstanceSpec {
        sediment: Some(lying(0.08, 0.0)),
        ..jar()
    }
}

#[test]
fn a_settled_jar_turned_keeps_its_pellet_where_it_packed() {
    let built = scene(
        3,
        [settled()],
        &[(
            "tween",
            &["jar"],
            0.5,
            1.5,
            Params::new().with("rotate", 40.0),
        )],
    );
    let sediment = sediment(&built);
    near(deposit(&sediment).pellet, 0.08, 1e-9);
    near(sediment.towards, FRAC_PI_2, 1e-9);
    let pellet = |time: f64| {
        built.output.timeline().tracks["jar--pellet-0-liquid"]
            .outline_at(time)
            .expect("The pellet has an outline.")
    };
    assert_eq!(pellet(0.0), pellet(3.0));
}

#[test]
fn a_drained_jar_gives_up_its_clear_layer_and_keeps_its_pellet() {
    let built = scene(
        3,
        [settled()],
        &[(
            "drain",
            &["jar"],
            0.5,
            1.5,
            Params::new().with("from", 0.4).with("to", 0.1),
        )],
    );
    near(deposit(&sediment(&built)).pellet, 0.08, 1e-9);
    for (time, liquid) in [(0.0, 0.4), (3.0, 0.1)] {
        near(
            area(&built, "jar--surface-liquid", time) / FULL,
            liquid,
            0.01 * liquid,
        );
        near(
            area(&built, "jar--pellet-0-liquid", time) / FULL,
            0.08,
            0.0008,
        );
    }
}

/// [`settled`] with `afloat` of the jar still turbid over its pellet of `pellet`, the solid
/// sinking at no speed.
fn turbid(pellet: f64, afloat: f64) -> InstanceSpec {
    InstanceSpec {
        sediment: Some(lying(pellet, afloat)),
        ..jar().liquid(still())
    }
}

#[test]
fn a_jar_drained_past_its_clear_layer_gives_up_turbid_liquid_then_pellet() {
    let drained = |to: f64| {
        deposit(&sediment(&scene(
            2,
            [turbid(0.04, 0.2)],
            &[(
                "drain",
                &["jar"],
                0.5,
                1.5,
                Params::new().with("from", 0.4).with("to", to),
            )],
        )))
    };
    let turbid_taken = drained(0.1);
    near(turbid_taken.pellet, 0.04, 1e-6);
    near(turbid_taken.afloat, 0.06, 1e-6);
    let pellet_taken = drained(0.02);
    near(pellet_taken.pellet, 0.02, 1e-6);
    near(pellet_taken.afloat, 0.0, 1e-6);
}

#[test]
fn a_clear_liquid_on_a_spun_rotor_leans_outward() {
    let [rotor, jar] = mounted();
    let clear = InstanceSpec {
        liquid: None,
        ..jar
    };
    let built = scene(3, [rotor, clear], &[spin()]);
    let inner = area_within(&built, "jar--surface-liquid", 1.5, [4.0, 4.0, 20.0, 56.0]);
    let outer = area_within(&built, "jar--surface-liquid", 1.5, [20.0, 4.0, 36.0, 56.0]);
    assert!(outer > 3.0 * inner, "{inner} {outer}");
}

#[test]
fn pellets_apart_at_a_join_are_a_difference() {
    let exit = scene(1, [settled()], &[]).output.exit_state().clone();
    let mut entry = exit.clone();
    let jar = entry
        .instances
        .get_mut("jar")
        .expect("The jar is on screen.");
    jar.sediment
        .as_mut()
        .expect("The jar carries a solid.")
        .layers[0]
        .pellet += 0.02;
    let differences = exit.diff(&entry, 0.5);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
    entry
        .instances
        .get_mut("jar")
        .expect("The jar is on screen.")
        .sediment = None;
    let differences = exit.diff(&entry, 0.5);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
}

#[test]
fn solids_apart_at_a_join_are_a_difference_that_names_them() {
    let exit = scene(1, [jar()], &[]).output.exit_state().clone();
    let mut entry = exit.clone();
    entry
        .instances
        .get_mut("jar")
        .expect("The jar is on screen.")
        .carries[0]
        .share = 0.3;
    let differences = exit.diff(&entry, 0.5);
    assert_eq!(differences.len(), 1, "{differences:?}");
    assert_eq!(differences[0].kind, DifferenceKind::Liquid);
    let (before, after) = differences[0]
        .detail
        .split_once(" → ")
        .expect("The difference shows both sides.");
    assert_ne!(before.trim_start_matches("liquid "), after);
}

#[test]
fn a_sediment_stating_only_its_pellet_packs_it_towards_the_floor() {
    let sediment: Sediment =
        serde_json::from_str(r#"{"layers": [{"pellet": 0.1}]}"#).expect("The sediment parses.");
    assert_eq!(sediment, lying(0.1, 0.0));
}

#[test]
fn a_jar_on_a_rotor_whirled_whole_packs_its_pellet_outward() {
    let built = scene(
        3,
        mounted(),
        &[("whirl", &["rotor"], 0.5, 2.5, Params::new())],
    );
    let sediment = sediment(&built);
    near(deposit(&sediment).pellet, 0.08, 0.0008);
    assert!(libm::cos(sediment.towards) > 0.5, "{sediment:?}");
}

#[test]
fn a_whirled_rotor_grown_from_flat_keeps_its_jar_liquid_finite() {
    let built = scene(
        3,
        mounted(),
        &[(
            "whirl",
            &["rotor"],
            0.5,
            2.5,
            Params::new().with("squash", 1.0),
        )],
    );
    let surface = &built.output.timeline().tracks["jar--surface-liquid"];
    for tenth in 0..=30 {
        let outline = surface
            .outline_at(f64::from(tenth) / 10.0)
            .expect("The liquid has an outline.");
        assert!(
            outline
                .iter()
                .all(|corner| corner.x.is_finite() && corner.y.is_finite()),
            "{tenth}"
        );
    }
}

#[test]
fn a_whirl_of_what_is_not_a_target_does_not_build() {
    let registry = registry();
    let theme = THEME.build();
    let [rotor, jar] = mounted();
    let built = SceneBuilder::new(
        "astray",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(rotor)
    .instance_spec(jar)
    .step(
        "whirl",
        &["rotor"],
        0.5,
        2.5,
        Params::new().with("beyond", 1.0),
    )
    .build();
    assert!(
        matches!(&built, Err(BuildError::Animation { animation, .. }) if animation == "whirl"),
        "{:?}",
        built.err()
    );
}

#[test]
fn a_scene_whose_jar_carries_a_solid_starts_with_it_afloat() {
    let built = scene(1, [jar()], &[]);
    let entry = deposit(
        built.output.entry_state().instances["jar"]
            .sediment
            .as_ref()
            .expect("The jar's liquid carries a solid."),
    );
    near(entry.pellet, 0.0, 1e-12);
    near(entry.afloat, 0.4, 1e-6);
}

#[test]
fn a_jar_drawn_wider_clears_its_liquid_as_fast() {
    let cleared = |scale_x: f64| {
        let built = scene(
            1,
            [InstanceSpec {
                pose: PartState {
                    scale_x,
                    ..PartState::default()
                },
                ..jar().liquid(Liquid {
                    carries: vec![Carried {
                        sedimentation: 1e-3,
                        ..debris()
                    }],
                    ..Liquid::default()
                })
            }],
            &[],
        );
        deposit(&sediment(&built)).afloat
    };
    let drawn = cleared(1.0);
    assert!(drawn < 0.35, "{drawn}");
    for scale_x in [0.5, 2.0] {
        near(cleared(scale_x), drawn, 0.002);
    }
}

#[test]
fn a_spin_about_an_unknown_axis_does_not_build() {
    let registry = registry();
    let theme = THEME.build();
    let mut builder = SceneBuilder::new(
        "askew",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    );
    for instance in mounted() {
        builder = builder.instance_spec(instance);
    }
    let built = builder
        .step(
            "spin",
            &["rotor"],
            0.0,
            1.0,
            Params::new().with("axis", "sideways"),
        )
        .build();
    assert!(
        matches!(&built, Err(BuildError::Animation { .. })),
        "{:?}",
        built.err()
    );
}

#[test]
fn the_front_descends_at_the_settling_speed_where_the_inside_narrows() {
    let half_the_depth_in_two_seconds = 39.0 / 2.0 / 2.0;
    let cone = InstanceSpec::scene("jar", "cone", [120.0, 120.0])
        .slot("liquid", "liquid")
        .slot("debris", "debris")
        .liquid(Liquid {
            carries: vec![Carried {
                share: 0.01,
                sedimentation: half_the_depth_in_two_seconds / Liquid::default().gravity,
                ..debris()
            }],
            ..Liquid::default()
        });
    let built = scene(2, [cone], &[]);
    let turbid_below_half_way = 0.5 * 0.5;
    near(
        deposit(&sediment(&built)).afloat,
        turbid_below_half_way,
        0.02,
    );
}

#[test]
fn a_settled_jar_jolted_keeps_its_clear_liquid_clear() {
    let built = scene(
        2,
        [settled()],
        &[(
            "move",
            &["jar"],
            0.2,
            0.5,
            Params::new().with("by", [80.0, 0.0]),
        )],
    );
    for tenth in 0..=20 {
        let time = f64::from(tenth) / 10.0;
        let pellet_top = 56.0 - 0.08 * 52.0;
        let turbid = area_within(
            &built,
            "jar--turbid-0-liquid",
            time,
            [4.0, 4.0, 36.0, pellet_top],
        ) / FULL;
        assert!(turbid < 0.001, "{time} {turbid}");
    }
}

/// Height in the jar's units of the top of the outline the track `name` holds at `time`, at `x`
/// across the jar.
fn top(built: &Built<StandardScene>, name: &str, time: f64, x: f64) -> f64 {
    let outline = built.output.timeline().tracks[name]
        .outline_at(time)
        .expect("The track holds an outline.");
    outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .filter(|(from, to)| (to.x - from.x).abs() > 1e-9 && (from.x - x) * (to.x - x) <= 0.0)
        .map(|(from, to)| from.y + (to.y - from.y) * (x - from.x) / (to.x - from.x))
        .fold(f64::INFINITY, libm::fminimum_num)
}

/// The jar `instance` jolted sideways, with the tops of its surface and of its veil at every
/// tenth of a second and at nine places across its inside.
fn jolted(instance: InstanceSpec) -> Vec<[f64; 2]> {
    let built = scene(
        2,
        [instance],
        &[(
            "move",
            &["jar"],
            0.2,
            0.5,
            Params::new().with("by", [80.0, 0.0]),
        )],
    );
    (0..=20)
        .flat_map(|tenth| (0..=8).map(move |step| (f64::from(tenth) / 10.0, step)))
        .map(|(time, step)| {
            let x = 4.0 + 4.0 * f64::from(step);
            ["jar--surface-liquid", "jar--turbid-0-liquid"].map(|name| top(&built, name, time, x))
        })
        .collect()
}

#[test]
fn a_liquid_turbid_up_to_its_surface_veils_its_crests_and_troughs() {
    let tops = jolted(jar().liquid(still()));
    let waved = tops
        .chunks(9)
        .map(|across| {
            let (left, right) = (across[0][0], across[8][0]);
            across
                .iter()
                .zip(0_u8..)
                .map(|([surface, _], step)| {
                    let straight = left + (right - left) * f64::from(step) / 8.0;
                    (surface - straight).abs()
                })
                .fold(0.0, libm::fmaximum_num)
        })
        .fold(0.0, libm::fmaximum_num);
    assert!(waved > 2.0, "{waved}");
    for [surface, veil] in tops {
        near(veil, surface, 0.03);
    }
}

#[test]
fn a_liquid_turbid_up_to_its_surface_veils_its_meniscus() {
    let built = scene(
        1,
        [jar().liquid(Liquid {
            capillary: 8.0,
            ..still()
        })],
        &[],
    );
    let tops: Vec<[f64; 2]> = (0..=8)
        .map(|step| {
            let x = 4.0 + 4.0 * f64::from(step);
            ["jar--surface-liquid", "jar--turbid-0-liquid"].map(|name| top(&built, name, 0.5, x))
        })
        .collect();
    assert!(tops[4][0] - tops[0][0] > 1.0, "{tops:?}");
    for [surface, veil] in tops {
        near(veil, surface, 0.03);
    }
}

#[test]
fn a_thin_clear_layer_keeps_the_veil_under_the_waving_surface() {
    let tops = jolted(turbid(0.08, 0.3));
    let clear_depth = 0.02 * 52.0;
    for [surface, veil] in &tops[..9] {
        near(veil - surface, clear_depth, 0.03);
    }
    for [surface, veil] in tops {
        assert!(surface - 0.03 <= veil, "{surface} {veil}");
    }
}

#[test]
fn a_jar_let_go_of_by_a_rotor_that_stopped_keeps_its_liquid_swinging() {
    let [rotor, jar] = mounted();
    let clear = InstanceSpec {
        liquid: None,
        ..jar
    };
    let built = scene(
        1,
        [rotor, clear],
        &[
            (
                "move",
                &["rotor"],
                0.0,
                0.5,
                Params::new().with("by", [-40.0, 0.0]),
            ),
            ("release", &["jar"], 0.6, 0.6, Params::new()),
        ],
    );
    assert!(
        built.output.exit_state().instances["jar"].swing.is_some(),
        "{:?}",
        built.output.exit_state().instances["jar"]
    );
}

#[test]
fn a_continued_scene_starts_with_the_pellet_where_the_last_left_it() {
    let first = scene(3, mounted(), &[spin()]).output;
    let registry = registry();
    let theme = THEME.build();
    let next = SceneBuilder::new(
        "next",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&first)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(
        next.entry_state().instances["jar"].sediment,
        first.exit_state().instances["jar"].sediment
    );
    assert_eq!(first.exit_state().diff(next.entry_state(), 1e-9), []);
    let pellet = |scene: &StandardScene, time: f64| {
        scene.timeline().tracks["jar--pellet-0-liquid"]
            .outline_at(time)
            .expect("The pellet has an outline.")
    };
    for (end, start) in pellet(&first, 3.0).iter().zip(pellet(&next, 0.0)) {
        assert!(end.distance(start) < 1e-6, "{end:?} {start:?}");
    }
}

#[test]
fn the_layers_lie_in_the_liquid_under_what_the_jar_draws_in_front() {
    let built = scene(3, mounted(), &[spin()]);
    let root = &built.output.timeline().root;
    let liquid = root
        .find("jar--part-liquid")
        .expect("The jar draws its liquid.");
    for layer in ["jar--turbid-0-liquid", "jar--pellet-0-liquid"] {
        assert!(liquid.find(layer).is_some(), "{layer}");
    }
    let svg = built.output.render(&RenderCtx::default()).into_string();
    let at = |id: &str| {
        svg.find(&format!("--{id}\""))
            .unwrap_or_else(|| panic!("The drawing holds {id}."))
    };
    let label = svg
        .find("M2 30H38V40H2Z")
        .expect("The drawing holds the label.");
    assert!(at("jar--pellet-0-liquid") < label);
    let pellet = &svg[at("jar--pellet-0-liquid")..];
    let pellet = &pellet[..pellet.find('>').expect("The pellet's tag closes.")];
    assert!(pellet.to_uppercase().contains("#8A6A2A"), "{pellet}");
}

#[test]
fn a_liquid_carrying_all_of_itself_or_sinking_upwards_does_not_build() {
    let registry = registry();
    let theme = THEME.build();
    for (carried, expected) in [
        (
            Carried {
                share: 1.0,
                ..debris()
            },
            LiquidError::Share(1.0),
        ),
        (
            Carried {
                sedimentation: -1.0,
                ..debris()
            },
            LiquidError::Sedimentation(-1.0),
        ),
    ] {
        let built = SceneBuilder::new(
            "wrong",
            Rect::new(0.0, 0.0, 240.0, 240.0),
            Duration::from_secs(1),
            &registry,
            &theme,
        )
        .instance_spec(jar().liquid(Liquid {
            carries: vec![carried],
            ..Liquid::default()
        }))
        .build();
        assert!(
            matches!(&built, Err(BuildError::Liquid { error, .. }) if *error == expected),
            "{:?}",
            built.err()
        );
    }
}

/// [`suspension`] sinking at no speed.
fn still() -> Liquid {
    Liquid {
        carries: vec![Carried {
            sedimentation: 0.0,
            ..debris()
        }],
        ..Liquid::default()
    }
}

/// The instance `id` of `asset` at `at`, `amount` full of a clear liquid, with the slots a liquid
/// carrying what [`suspension`] carries paints.
fn holding(id: &str, asset: &str, at: [f64; 2], amount: f64) -> InstanceSpec {
    InstanceSpec::scene(id, asset, at)
        .slot("liquid", "liquid")
        .slot("debris", "debris")
        .part(
            "liquid",
            PartState {
                scale_y: amount,
                ..PartState::default()
            },
        )
}

/// Where the one solid the liquid of `id` carries lies when the scene ends, with that solid, both
/// absent when it carries nothing.
fn carried(built: &Built<StandardScene>, id: &str) -> Option<(Deposit, Carried)> {
    let state = &built.output.exit_state().instances[id];
    let sediment = state.sediment.as_ref()?;
    let [solid] = state.carries.as_slice() else {
        panic!("The liquid carries one solid: {state:?}");
    };
    Some((deposit(sediment), solid.clone()))
}

/// How full `id` ends.
fn ends(built: &Built<StandardScene>, id: &str) -> f64 {
    built.output.exit_state().instances[id].parts["liquid"].scale_y
}

/// The flask 0.6 full of `liquid` lying as `sediment` says poured into the empty tub until it
/// keeps `keep`.
fn decanted(liquid: Liquid, sediment: Option<Sediment>, keep: f64) -> Built<StandardScene> {
    let flask = InstanceSpec {
        sediment,
        ..holding("flask", "flask", [60.0, 120.0], 0.6).liquid(liquid)
    };
    scene(
        9,
        [flask, holding("tub", "tub", [170.0, 235.0], 0.0)],
        &[(
            "pour",
            &["flask", "tub"],
            0.3,
            8.3,
            Params::new().with("keep", keep),
        )],
    )
}

#[test]
fn a_suspension_poured_into_a_clear_tub_carries_its_solid_into_it() {
    let built = decanted(suspension(), None, 0.2);
    let (sediment, solid) = carried(&built, "tub").expect("The tub received the solid.");
    assert_eq!(
        solid,
        Carried {
            paint: "role:debris".to_owned(),
            ..debris()
        }
    );
    near(sediment.pellet, 0.0, 0.01);
    near(sediment.afloat, ends(&built, "tub"), 0.02);
    let (left, _) = carried(&built, "flask").expect("The flask keeps its solid.");
    let entry = deposit(
        built.output.entry_state().instances["flask"]
            .sediment
            .as_ref()
            .expect("The flask starts carrying its solid."),
    );
    near(
        left.afloat * FLASK_FULL + sediment.afloat * TUB_FULL,
        entry.afloat * FLASK_FULL,
        0.03 * entry.afloat * FLASK_FULL,
    );
    assert_eq!(built.output.entry_state().instances["tub"].carries, []);
    let registry = registry();
    let theme = THEME.build();
    let next = SceneBuilder::new(
        "next",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(1),
        &registry,
        &theme,
    )
    .continues(&built.output)
    .build()
    .expect("The continued scene builds.")
    .output;
    assert_eq!(built.output.exit_state().diff(next.entry_state(), 1e-9), []);
    assert_eq!(
        next.exit_state().instances["tub"].carries,
        built.output.exit_state().instances["tub"].carries
    );
}

#[test]
fn a_solid_poured_into_a_tub_binding_its_slot_elsewhere_keeps_its_paint() {
    let flask = holding("flask", "flask", [60.0, 120.0], 0.6).liquid(still());
    let tub = holding("tub", "tub", [170.0, 235.0], 0.0).slot("debris", "liquid");
    let built = scene(
        9,
        [flask, tub],
        &[(
            "pour",
            &["flask", "tub"],
            0.3,
            8.3,
            Params::new().with("keep", 0.2),
        )],
    );
    let (_, solid) = carried(&built, "tub").expect("The tub received the solid.");
    assert_eq!(solid.paint, "role:debris");
    let full = ends(&built, "tub");
    let inside = Rect::new(143.0, 235.0 - 38.0 * full + 3.0, 54.0, 38.0 * full - 5.0);
    let veiled = mixed_colour(LIQUID, DEBRIS, solid.share.sqrt());
    let painted = painted_in(&Renderer::new(), &built.output, (9.0, 960), inside, veiled);
    assert!(
        painted > 0.95 * inside.width * inside.height,
        "{painted} of {inside:?}"
    );
}

/// A solid in the ink's paint taking a tenth of the liquid it is afloat in, sinking at
/// `sedimentation`.
fn grit(sedimentation: f64) -> Carried {
    Carried {
        share: 0.1,
        sedimentation,
        paint: "role:ink".to_owned(),
        takes_up: None,
    }
}

#[test]
fn two_solids_settle_in_layers_of_the_pellet_the_faster_lowest() {
    let gravity = Liquid::default().gravity;
    let both = jar().liquid(Liquid {
        carries: vec![
            grit(20.0 / gravity),
            Carried {
                sedimentation: 40.0 / gravity,
                ..debris()
            },
        ],
        ..Liquid::default()
    });
    let built = scene(3, [both], &[]);
    let sediment = sediment(&built);
    let [slow, fast] = sediment.layers.as_slice() else {
        panic!("The jar carries two solids: {sediment:?}");
    };
    near(slow.pellet, 0.04, 0.0008);
    near(fast.pellet, 0.08, 0.0008);
    near(slow.afloat + fast.afloat, 0.0, 1e-9);
    let fast_top = 56.0 - 0.08 * 52.0;
    let slow_top = fast_top - 0.04 * 52.0;
    near(
        area_within(
            &built,
            "jar--pellet-1-liquid",
            3.0,
            [4.0, fast_top, 36.0, 56.0],
        ) / FULL,
        0.08,
        0.0016,
    );
    near(
        area_within(
            &built,
            "jar--pellet-0-liquid",
            3.0,
            [4.0, slow_top, 36.0, fast_top],
        ) / FULL,
        0.04,
        0.0016,
    );
}

#[test]
fn a_suspension_poured_into_a_tub_carrying_another_solid_adds_its_own() {
    let flask = holding("flask", "flask", [60.0, 120.0], 0.6).liquid(still());
    let tub = holding("tub", "tub", [170.0, 235.0], 0.2).liquid(Liquid {
        carries: vec![grit(0.0)],
        ..Liquid::default()
    });
    let built = scene(
        9,
        [flask, tub],
        &[(
            "pour",
            &["flask", "tub"],
            0.3,
            8.3,
            Params::new().with("keep", 0.2),
        )],
    );
    let tub = &built.output.exit_state().instances["tub"];
    assert_eq!(
        tub.carries,
        [
            grit(0.0),
            Carried {
                sedimentation: 0.0,
                paint: "role:debris".to_owned(),
                ..debris()
            }
        ]
    );
    let sediment = tub
        .sediment
        .as_ref()
        .expect("The tub's liquid carries solids.");
    let [own, received] = sediment.layers.as_slice() else {
        panic!("The tub carries two solids: {sediment:?}");
    };
    near(own.afloat, 0.2, 0.005);
    near(received.afloat, ends(&built, "tub") - 0.2, 0.02);
    let tracks = &built.output.timeline().tracks;
    for layer in ["tub--turbid-0-liquid", "tub--turbid-1-liquid"] {
        assert!(tracks.contains_key(layer), "{layer}");
    }
}

#[test]
fn a_settled_flask_pours_its_clear_layer_before_its_turbid_one() {
    let settled = Deposit {
        pellet: 0.05,
        afloat: 0.1,
    };
    let built = decanted(still(), Some(lying(settled.pellet, settled.afloat)), 0.2);
    assert_eq!(carried(&built, "tub"), None);
    let (left, _) = carried(&built, "flask").expect("The flask keeps its solid.");
    near(left.afloat, settled.afloat, 0.005);
    let built = decanted(still(), Some(lying(settled.pellet, settled.afloat)), 0.02);
    let (received, _) = carried(&built, "tub").expect("The tub received turbid liquid.");
    let (left, _) = carried(&built, "flask").expect("The flask keeps its solid.");
    assert!(
        received.afloat * TUB_FULL > 0.2 * settled.afloat * FLASK_FULL,
        "{received:?}"
    );
    near(
        left.afloat * FLASK_FULL + received.afloat * TUB_FULL,
        settled.afloat * FLASK_FULL,
        0.03 * settled.afloat * FLASK_FULL,
    );
}

/// A dropper with its tip at `depth` in a tub 0.6 full whose lowest fifth is turbid, drawing up,
/// moved over a clear cup and letting all of it out there.
fn dropped(depth: f64) -> Built<StandardScene> {
    let source = InstanceSpec {
        sediment: Some(lying(0.0, 0.2)),
        ..holding("source", "tub", [120.0, 235.0], 0.6).liquid(still())
    };
    scene(
        4,
        [
            source,
            holding("cup", "tub", [40.0, 235.0], 0.0),
            holding("dropper", "dropper", [120.0, depth], 0.0),
        ],
        &[
            (
                "draw",
                &["dropper"],
                0.3,
                0.9,
                Params::new().with("amount", 0.8),
            ),
            (
                "move",
                &["dropper"],
                1.0,
                1.6,
                Params::new().with("by", [-80.0, 185.0 - depth]),
            ),
            ("expel", &["dropper"], 1.8, 2.4, Params::new()),
        ],
    )
}

#[test]
fn a_dropper_draws_turbid_liquid_while_its_tip_lies_in_the_turbid_layer() {
    let built = dropped(233.0);
    let under = 2.0 / 38.0;
    let (received, _) = carried(&built, "cup").expect("The cup received turbid liquid.");
    near(received.afloat, 0.2 - under, 0.005);
    assert!(ends(&built, "cup") > 0.15, "{}", ends(&built, "cup"));
    let (left, _) = carried(&built, "source").expect("The source keeps its solid.");
    near(left.afloat, under, 0.005);
    let built = dropped(224.0);
    assert!(ends(&built, "cup") > 0.15, "{}", ends(&built, "cup"));
    assert_eq!(carried(&built, "cup"), None);
    let (left, _) = carried(&built, "source").expect("The source keeps its solid.");
    near(left.afloat, 0.2, 0.005);
}

#[test]
fn a_dropper_that_let_out_all_its_turbid_liquid_carries_nothing() {
    let built = dropped(233.0);
    assert!(
        ends(&built, "dropper") < 1e-9,
        "{}",
        ends(&built, "dropper")
    );
    let dropper = &built.output.exit_state().instances["dropper"];
    assert_eq!(dropper.carries, []);
    assert_eq!(dropper.sediment, None);
}

#[test]
fn a_dropper_released_from_a_turbid_tub_shows_the_turbid_liquid_it_holds() {
    let source = InstanceSpec {
        sediment: Some(lying(0.0, 0.2)),
        ..holding("source", "tub", [120.0, 235.0], 0.6).liquid(still())
    };
    let built = scene(
        4,
        [
            source,
            holding("cup", "tub", [40.0, 235.0], 0.0),
            holding("dropper", "dropper", [0.0, 36.0], 0.0).attach("source", "mouth"),
        ],
        &[
            (
                "draw",
                &["dropper"],
                0.3,
                0.9,
                Params::new().with("amount", 0.8),
            ),
            (
                "tween",
                &["dropper"],
                1.0,
                1.6,
                Params::new().with("translate", [0.0, -70.0]),
            ),
            ("release", &["dropper"], 1.6, 1.6, Params::new()),
            (
                "move",
                &["dropper"],
                1.7,
                2.2,
                Params::new().with("by", [-80.0, 27.0]),
            ),
            ("expel", &["dropper"], 2.4, 3.0, Params::new()),
        ],
    );
    let inside = [0.0, 0.0, 10.0, 60.0];
    let lifted = area_within(&built, "dropper--held1--turbid-0-liquid", 1.4, inside);
    assert!(lifted > 20.0, "{lifted}");
    let released = area_within(&built, "dropper--turbid-0-liquid", 2.3, inside);
    near(released, lifted, 0.05 * lifted);
}
