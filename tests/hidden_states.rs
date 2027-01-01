//! What a drawing shows in its other states takes no part in a scene.

use core::time::Duration;

use svgoat_test_support::theme::MECHANICS as THEME;

use svgoat::{
    Built, DiagnosticCode, Fracture, Grains, Hinge, InstanceSpec, Light, Mechanics, Params, Point,
    Rect, Registry, Scene, SceneBuilder, StandardScene, SvgAsset,
};

const SMALL: &str = r#"<circle cx="50" cy="50" r="10" fill="role:ink"/>"#;
const LARGE: &str = r#"<circle cx="50" cy="50" r="40" fill="role:ink"/>"#;

fn drawing(content: &str) -> SvgAsset {
    let origin = r#"<circle id="anchor-origin" cx="50" cy="50" r="1"/>"#;
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{origin}{content}</svg>"#
    ))
    .unwrap()
}

/// Where a ball released at `at` lies after two seconds over a floor whose
/// top is at 200, and how often the scene warns that it leaves the frame.
/// The ball is a circle of radius 10, drawn alone or as the state `small` of
/// a drawing with a state of radius 40 beside it.
fn ball(alone: bool, at: [f64; 2]) -> ([f64; 2], usize) {
    let mut registry = Registry::standard();
    registry.register_asset("alone", drawing(SMALL));
    registry.register_asset(
        "either",
        drawing(&format!(
            r#"<g id="state-small">{SMALL}</g><g id="state-large">{LARGE}</g>"#
        )),
    );
    let floor = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 20"><circle id="anchor-origin" cx="0" cy="0" r="1"/><rect width="240" height="20" fill="role:ink"/></svg>"#;
    registry.register_asset("floor", SvgAsset::parse(floor).unwrap());
    let theme = THEME.build();
    let body = InstanceSpec::scene("ball", if alone { "alone" } else { "either" }, at)
        .mechanics(Mechanics::default());
    let body = if alone { body } else { body.state("small") };
    let view = Rect::new(0.0, 0.0, 240.0, 240.0);
    let built = SceneBuilder::new("fall", view, Duration::from_secs(2), &registry, &theme)
        .instance_spec(
            InstanceSpec::scene("floor", "floor", [0.0, 200.0]).mechanics(Mechanics::default()),
        )
        .instance_spec(body)
        .step("release", &["ball"], 0.0, 0.0, Params::new())
        .build()
        .unwrap();
    let state = &built.output.exit_state().instances["ball"];
    let out = built
        .diagnostics
        .iter()
        .filter(|found| found.code == DiagnosticCode::OutOfBounds);
    (
        [state.x, state.y].map(|value| (value * 10.0).round() / 10.0),
        out.count(),
    )
}

#[test]
fn a_body_falls_as_the_state_it_shows() {
    let (alone, either) = (ball(true, [120.0, 60.0]).0, ball(false, [120.0, 60.0]).0);
    assert_eq!(alone, either);
}

#[test]
fn a_hidden_state_never_leaves_the_frame() {
    let (alone, either) = (ball(true, [20.0, 60.0]).1, ball(false, [20.0, 60.0]).1);
    assert_eq!(alone, either);
}

type Step<'s> = (&'s str, &'s str, [f64; 2], Params);

/// A scene of `seconds` over a floor whose top is at 200, in which `large` draws a circle of
/// radius 40, `small` one of radius 10 and `either` one of them in each of its states.
fn over_floor(
    seconds: f64,
    drawings: &[(&str, &str)],
    instances: Vec<InstanceSpec>,
    steps: &[Step<'_>],
) -> Built<StandardScene> {
    let mut registry = Registry::standard();
    let either = format!(r#"<g id="state-small">{SMALL}</g><g id="state-large">{LARGE}</g>"#);
    let floor = r#"<rect y="50" width="100" height="10" fill="role:ink"/>"#;
    for (name, content) in [
        ("small", SMALL),
        ("large", LARGE),
        ("either", either.as_str()),
        ("floor", floor),
    ]
    .iter()
    .chain(drawings)
    {
        registry.register_asset(*name, drawing(content));
    }
    let theme = THEME.build();
    let mut scene = SceneBuilder::new(
        "states",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .light(Light::distant("sun", [-1.0, -1.0]))
    .instance_spec(
        InstanceSpec::scene("floor", "floor", [120.0, 200.0])
            .scale(2.4)
            .mechanics(Mechanics::default()),
    );
    for instance in instances {
        scene = scene.instance_spec(instance);
    }
    for (animation, target, [start, end], params) in steps {
        scene = scene.step(*animation, &[*target], *start, *end, params.clone());
    }
    scene.build().unwrap()
}

fn body(asset: &str, at: [f64; 2]) -> InstanceSpec {
    InstanceSpec::scene("ball", asset, at).mechanics(Mechanics::default())
}

fn to(state: &str) -> Params {
    Params::new().with("to", state)
}

fn height(built: &Built<StandardScene>, id: &str) -> f64 {
    built.output.exit_state().instances[id].y
}

#[test]
fn a_body_takes_the_outline_of_the_state_it_changes_to() {
    for (from, into, rest) in [("large", "small", 190.0), ("small", "large", 160.0)] {
        for change in [0.2, 1.5] {
            let built = over_floor(
                4.0,
                &[],
                vec![body("either", [120.0, 120.0]).state(from)],
                &[
                    ("release", "ball", [0.0; 2], Params::new()),
                    ("set-state", "ball", [change; 2], to(into)),
                ],
            );
            let y = height(&built, "ball");
            assert!((y - rest).abs() < 0.5, "{from} to {into} at {change}: {y}");
        }
    }
}

/// The motion a body has before it changes carries on, about a centre of mass that is
/// elsewhere in the new state.
#[test]
fn a_falling_body_falls_on_as_its_state_changes() {
    let lopsided = format!(
        r#"<g id="state-plain">{SMALL}</g><g id="state-lopsided">{SMALL}<circle cx="70" cy="50" r="10" fill="role:ink"/></g>"#
    );
    let fallen = |steps: &[Step<'_>]| {
        let built = over_floor(
            0.4,
            &[("body", &lopsided)],
            vec![body("body", [120.0, 40.0]).state("plain")],
            steps,
        );
        let track = &built.output.timeline().tracks["ball"];
        [0.05, 0.1, 0.15, 0.2, 0.25].map(|time| {
            let pose = track.pose_at(time);
            (pose.translate_x, pose.translate_y, pose.rotate)
        })
    };
    let release = ("release", "ball", [0.0; 2], Params::new());
    let changing = fallen(&[
        release.clone(),
        ("set-state", "ball", [0.1; 2], to("lopsided")),
    ]);
    for (changing, steady) in changing.into_iter().zip(fallen(&[release])) {
        let off = [
            changing.0 - steady.0,
            changing.1 - steady.1,
            changing.2 - steady.2,
        ];
        assert!(
            off.iter().all(|off| off.abs() < 0.2),
            "{changing:?} {steady:?}"
        );
    }
}

#[test]
fn a_body_breaks_into_pieces_of_the_state_it_shows() {
    let pieces = |ball: InstanceSpec| {
        let built = over_floor(
            0.5,
            &[],
            vec![ball.mechanics(Mechanics::default().fracture(Fracture::new(1.0e5, 2.0)))],
            &[(
                "fragment",
                "ball",
                [0.1; 2],
                Params::new().with("energy", 1.0e7),
            )],
        );
        let exit = built.output.exit_state();
        exit.instances
            .values()
            .filter_map(|state| state.piece.clone())
            .collect::<Vec<_>>()
    };
    let alone = pieces(body("small", [120.0, 190.0]));
    assert!(alone.len() > 1);
    assert_eq!(alone, pieces(body("either", [120.0, 190.0]).state("small")));
    // The first state of a drawing is its default.
    assert_eq!(alone, pieces(body("either", [120.0, 190.0])));
}

#[test]
fn a_part_cut_free_keeps_and_changes_its_state() {
    let carrier = format!(
        r#"<rect x="45" y="0" width="10" height="20" fill="role:ink"/><g id="part-bob"><g id="state-small">{SMALL}</g><g id="state-large">{LARGE}</g></g><circle id="anchor-pivot-bob" cx="50" cy="50" r="1"/>"#
    );
    let rest = |change: Option<f64>| {
        let cut = Params::new().with("part", "bob").with("as", "bob");
        let mut steps = vec![("release", "ball", [0.5; 2], cut)];
        steps.extend(change.map(|time| ("set-state", "bob", [time; 2], to("large"))));
        let built = over_floor(
            4.0,
            &[("carrier", &carrier)],
            vec![body("carrier", [120.0, 100.0]).state("small")],
            &steps,
        );
        height(&built, "bob")
    };
    assert!((rest(None) - 190.0).abs() < 0.5, "{}", rest(None));
    assert!((rest(Some(2.0)) - 160.0).abs() < 0.5, "{}", rest(Some(2.0)));
}

const TUB: &str = r#"<defs><path id="inside" d="M12 -60H88V80H12Z"/></defs><path d="M4 0H12V80H88V0H96V88H4Z" fill="role:ink"/><circle id="anchor-inside" cx="50" cy="80" r="1"/><circle id="anchor-mouth" cx="50" cy="4" r="1"/>"#;

#[test]
fn a_body_that_fell_into_a_container_changes_with_its_state() {
    let grown = r#"<circle cx="50" cy="50" r="20" fill="role:ink"/>"#;
    let growing = format!(r#"<g id="state-small">{SMALL}</g><g id="state-grown">{grown}</g>"#);
    let fallen = |asset: &str, steps: &[Step<'_>]| {
        let built = over_floor(
            4.0,
            &[("tub", TUB), ("grown", grown), ("growing", &growing)],
            vec![
                InstanceSpec::scene("tub", "tub", [120.0, 162.0]).mechanics(Mechanics::default()),
                body(asset, [120.0, 60.0]),
            ],
            steps,
        );
        let state = built.output.exit_state().instances["ball"].clone();
        assert_eq!(state.inside.as_deref(), Some("tub"));
        state
    };
    let release = ("release", "ball", [0.0; 2], Params::new());
    let alone = fallen("grown", core::slice::from_ref(&release)).y;
    let changed = fallen(
        "growing",
        &[
            release,
            ("set-state", "ball", [0.05; 2], to("small")),
            ("set-state", "ball", [2.0; 2], to("grown")),
        ],
    );
    assert_eq!(changed.state.as_deref(), Some("grown"));
    assert!((changed.y - alone).abs() < 0.5, "{} {alone}", changed.y);
}

#[test]
fn grains_lie_still_as_their_container_changes_state() {
    // The state `weighed` moves the centre of mass of the tub down.
    let tub = format!(
        r#"{TUB}<g id="state-plain"/><g id="state-weighed"><rect x="40" y="88" width="20" height="8" fill="role:ink"/></g>"#
    );
    let fine = r#"<circle cx="50" cy="50" r="3" fill="role:ink"/>"#;
    let either = format!(r#"<g id="state-fine">{fine}</g><g id="state-large">{LARGE}</g>"#);
    let heap = |grain: &str, steps: &[Step<'_>]| {
        let built = over_floor(
            3.0,
            &[("tub", &tub), ("fine", fine), ("fine-or-large", &either)],
            vec![
                InstanceSpec::scene("tub", "tub", [120.0, 150.0]).mechanics(Mechanics::default()),
                InstanceSpec::scene("sand", grain, [0.0, 0.0])
                    .grains(Grains::new(20))
                    .inside("tub")
                    .mechanics(Mechanics::default()),
            ],
            steps,
        );
        built.output.exit_state().instances["sand"]
            .heap
            .clone()
            .unwrap()
            .grains
    };
    let plain = heap("fine", &[]);
    let changed = heap(
        "fine-or-large",
        &[("set-state", "tub", [2.0; 2], to("weighed"))],
    );
    assert_eq!(plain.len(), changed.len());
    for (plain, changed) in plain.iter().zip(&changed) {
        assert!(
            (0..2).all(|axis| (plain.at[axis] - changed.at[axis]).abs() < 0.1),
            "{plain:?} {changed:?}"
        );
    }
}

#[test]
fn a_mark_lies_on_the_outline_of_the_state_shown() {
    let shine = r#"<path id="shine" d="M55 44L57 46" fill="none" stroke="role:paper"/>"#;
    let alone = format!("{SMALL}{shine}");
    let either = format!(
        r#"<g id="state-small">{SMALL}</g><g id="state-large"><circle cx="65" cy="60" r="30" fill="role:ink"/></g>{shine}"#
    );
    let drawings = [("alone", alone.as_str()), ("marked", either.as_str())];
    let mark = |asset: &str, state: Option<&str>, steps: &[Step<'_>], time: f64| {
        let ball = InstanceSpec::scene("ball", asset, [120.0, 100.0]);
        let ball = match state {
            Some(state) => ball.state(state),
            None => ball,
        };
        let built = over_floor(2.0, &drawings, vec![ball], steps);
        built.output.timeline().tracks["ball--shine--sun--0"]
            .outline_at(time)
            .unwrap()
    };
    let small = mark("alone", None, &[], 1.0);
    let large = mark("marked", Some("large"), &[], 1.0);
    let change = [("set-state", "ball", [1.0; 2], to("small"))];
    let apart = |one: &[Point], other: &[Point]| {
        one.iter()
            .zip(other)
            .map(|(one, other)| one.distance(*other))
            .fold(0.0, libm::fmaximum_num)
    };
    assert!(apart(&small, &large) > 1.0);
    assert!(apart(&small, &mark("marked", Some("small"), &[], 1.0)) < 0.01);
    assert!(apart(&large, &mark("marked", Some("large"), &change, 0.5)) < 0.01);
    assert!(apart(&small, &mark("marked", Some("large"), &change, 1.5)) < 0.01);
}

#[test]
fn a_state_leaves_the_frame_only_once_it_shows() {
    let warned = |steps: &[Step<'_>]| {
        let ball = InstanceSpec::scene("ball", "either", [20.0, 60.0]).state("small");
        over_floor(2.0, &[], vec![ball], steps)
            .diagnostics
            .iter()
            .any(|found| found.code == DiagnosticCode::OutOfBounds)
    };
    assert!(!warned(&[]));
    assert!(warned(&[("set-state", "ball", [1.0; 2], to("large"))]));
}

#[test]
fn a_state_inside_another_state_draws_no_hull() {
    let nested = drawing(&format!(
        r#"{SMALL}<g id="state-outer">{SMALL}<g id="state-inner">{LARGE}</g></g>"#
    ));
    let states: Vec<_> = svgoat::Asset::info(&nested)
        .painted_hulls
        .iter()
        .map(|hull| hull.state.as_deref())
        .collect();
    assert_eq!(states, [None, Some("outer")]);
}

#[test]
fn grains_fall_after_a_body_that_shrinks_under_them() {
    let wide = r#"<rect x="0" y="40" width="100" height="10" fill="role:ink"/>"#;
    let tiny = r#"<rect x="0" y="40" width="4" height="10" fill="role:ink"/>"#;
    let shelf = format!(r#"<g id="state-wide">{wide}</g><g id="state-tiny">{tiny}</g>"#);
    let fine = r#"<circle cx="50" cy="50" r="3" fill="role:ink"/>"#;
    let lowest = |steps: &[Step<'_>]| {
        let built = over_floor(
            4.0,
            &[("shelf", &shelf), ("fine", fine)],
            vec![
                InstanceSpec::scene("shelf", "shelf", [120.0, 120.0])
                    .mechanics(Mechanics::default()),
                InstanceSpec::scene("sand", "fine", [120.0, 100.0])
                    .grains(Grains::new(1))
                    .mechanics(Mechanics::default()),
            ],
            steps,
        );
        let sand = built.output.exit_state().instances["sand"].clone();
        // A grain lies in the units of its drawing, whose origin is at 50.
        sand.y + sand.heap.unwrap().grains[0].at[1] - 50.0
    };
    let held = lowest(&[]);
    let fallen = lowest(&[("set-state", "shelf", [2.0; 2], to("tiny"))]);
    assert!((held - 107.0).abs() < 1.0, "{held}");
    assert!((fallen - 197.0).abs() < 1.0, "{fallen}");
}

/// A post with an arm hinged on it, each drawing more in the state `long` than in `short`.
const SIGN: &str = r#"<rect x="45" y="40" width="10" height="40" fill="role:ink"/>
<g id="part-arm"><rect x="50" y="48" width="10" height="4" fill="role:ink"/>
<g id="state-long"><rect x="60" y="48" width="30" height="4" fill="role:ink"/></g><g id="state-short"/></g>
<circle id="anchor-pivot-arm" cx="50" cy="50" r="1"/>"#;

fn sign(state: &str, hinge: Hinge) -> InstanceSpec {
    InstanceSpec::scene("ball", "sign", [120.0, 100.0])
        .state(state)
        .mechanics(Mechanics::default().hinge("arm", hinge))
}

#[test]
fn a_hinged_part_stays_in_balance_as_its_state_changes() {
    for (from, into) in [("long", "short"), ("short", "long")] {
        let built = over_floor(
            2.0,
            &[("sign", SIGN)],
            vec![sign(from, Hinge::new(3.0))],
            &[("set-state", "ball", [0.5; 2], to(into))],
        );
        let turn = built.output.exit_state().instances["ball"]
            .parts
            .get("arm")
            .map_or(0.0, |arm| arm.rotate);
        assert!(turn.abs() < 0.1, "{from} to {into}: {turn}");
    }
}

#[test]
fn a_hinge_too_weak_for_the_new_state_is_reported_from_the_change() {
    let overloaded = |steps: &[Step<'_>]| {
        let sign = sign("long", Hinge::new(10.0).yielding(5.0));
        over_floor(2.0, &[("sign", SIGN)], vec![sign], steps)
            .diagnostics
            .into_iter()
            .filter(|found| found.code == DiagnosticCode::Overloaded)
            .map(|found| found.location.time)
            .collect::<Vec<_>>()
    };
    assert_eq!(overloaded(&[]), []);
    let change = ("set-state", "ball", [0.5; 2], to("short"));
    assert_eq!(overloaded(&[change]), [Some((0.5, 0.5))]);
}

#[test]
fn a_pulled_body_follows_its_place_through_a_change_of_state() {
    let hooked = format!(
        r#"<circle id="anchor-hook" cx="50" cy="45" r="1"/><g id="state-plain">{SMALL}</g><g id="state-lopsided">{SMALL}<circle cx="70" cy="50" r="10" fill="role:ink"/></g>"#
    );
    let pull = |target, point: &str| {
        let params = Params::new().with("point", point).with("by", [0.0, -40.0]);
        ("pull", target, [0.0, 1.0], params)
    };
    let built = over_floor(
        1.0,
        &[("hooked", &hooked)],
        vec![
            body("hooked", [120.0, 120.0]).state("plain"),
            InstanceSpec::scene("other", "small", [50.0, 190.0]).mechanics(Mechanics::default()),
        ],
        &[
            ("release", "ball", [0.0; 2], Params::new()),
            ("release", "other", [0.0; 2], Params::new()),
            pull("ball", "hook"),
            pull("other", "origin"),
            ("set-state", "ball", [0.5; 2], to("lopsided")),
        ],
    );
    let state = &built.output.exit_state().instances["ball"];
    let (sin, cos) = libm::sincos(state.rotate.to_radians());
    // The hook lies 5 over the origin of the drawing.
    let hook = Point::new(state.x + 5.0 * sin, state.y - 5.0 * cos);
    assert!(hook.distance(Point::new(120.0, 75.0)) < 2.0, "{hook:?}");
}

#[test]
fn a_cut_part_follows_its_carrier_up_to_the_cut_and_no_further() {
    let carrier = format!(
        r#"<rect x="45" y="0" width="10" height="20" fill="role:ink"/><g id="part-bob"><g id="state-small">{SMALL}</g><g id="state-large">{LARGE}</g></g><circle id="anchor-pivot-bob" cx="50" cy="50" r="1"/>"#
    );
    for (change, rest) in [(0.5, 160.0), (1.0, 190.0)] {
        let cut = Params::new().with("part", "bob").with("as", "bob");
        let built = over_floor(
            3.0,
            &[("carrier", &carrier)],
            vec![body("carrier", [120.0, 100.0]).state("small")],
            &[
                ("set-state", "ball", [change; 2], to("large")),
                ("release", "ball", [0.5; 2], cut),
            ],
        );
        let y = height(&built, "bob");
        assert!((y - rest).abs() < 0.5, "changed at {change}: {y}");
    }
}

#[test]
fn a_shape_of_a_state_never_shown_is_not_bent() {
    let stem = r#"<path d="M48 90V10H52V90Z" fill="role:ink"/><path id="spine-stem" d="M50 90V10" fill="none"/>"#;
    let marks = r#"<circle id="anchor-pivot-stem" cx="50" cy="90" r="1"/><circle id="anchor-tip" cx="50" cy="12" r="1"/>"#;
    let alone = format!(r#"<g id="part-stem">{stem}</g>{marks}"#);
    let either = format!(
        r#"<g id="part-stem">{stem}<g id="state-bare"/><g id="state-leafy"><rect x="52" y="20" width="30" height="20" fill="role:ink"/></g></g>{marks}"#
    );
    let bent = |asset: &str| {
        let pull = Params::new().with("point", "tip").with("by", [10.0, 0.0]);
        let built = over_floor(
            1.0,
            &[("alone", &alone), ("either", &either)],
            vec![body(asset, [120.0, 100.0])],
            &[("pull", "ball", [0.1, 0.6], pull)],
        );
        let tracks = &built.output.timeline().tracks;
        tracks
            .iter()
            .filter(|(id, _)| id.contains("--bend-"))
            .map(|(id, track)| (id.clone(), track.outline_at(0.5)))
            .collect::<Vec<_>>()
    };
    let alone = bent("alone");
    assert_eq!(alone.len(), 1);
    assert_eq!(alone, bent("either"));
}

#[test]
fn a_powder_takes_the_paint_of_the_state_its_mass_shows() {
    let speck = |role: &str| format!(r#"<circle cx="50" cy="50" r="0.5" fill="role:{role}"/>"#);
    let (ink, paper) = (speck("ink"), speck("paper"));
    let either = format!(r#"<g id="state-pale">{paper}</g><g id="state-dark">{ink}</g>"#);
    let fill = |asset: &str, state: Option<&str>| {
        let mut dust = InstanceSpec::scene("dust", asset, [0.0, 0.0])
            .grains(Grains::new(30))
            .inside("tub")
            .mechanics(Mechanics::default());
        if let Some(state) = state {
            dust = dust.state(state);
        }
        let built = over_floor(
            1.0,
            &[("tub", TUB), ("dark", &ink), ("dust", &either)],
            vec![
                InstanceSpec::scene("tub", "tub", [120.0, 150.0]).mechanics(Mechanics::default()),
                dust,
            ],
            &[],
        );
        let root = &built.output.timeline().root;
        let powder = root.find("dust--powder").unwrap();
        powder.get("fill").unwrap().to_owned()
    };
    let alone = fill("dark", None);
    assert_eq!(alone, fill("dust", Some("dark")));
    assert_ne!(alone, fill("dust", Some("pale")));
}

#[test]
fn a_state_that_paints_nothing_is_neither_outside_nor_missed() {
    let gone = format!(r#"<g id="state-gone"/><g id="state-large">{LARGE}</g>"#);
    let built = over_floor(
        1.0,
        &[("gone", &gone)],
        vec![InstanceSpec::scene("ball", "gone", [0.0, 60.0])],
        &[],
    );
    assert!(!built.diagnostics.iter().any(|found| matches!(
        found.code,
        DiagnosticCode::OutOfBounds | DiagnosticCode::NeverVisible
    )));
}
