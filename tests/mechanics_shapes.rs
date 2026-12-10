//! The model of bodies through drawings that paint with every kind of shape, the spines their
//! parts carry when cut out, and the containers hold what falls in them with.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::asset::{AssetError, cut};
use svgoat::geom::Point;
use svgoat::state::PartState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::{Contour, Timeline};
use svgoat::{
    Asset, BuildError, Built, Hinge, Hold, InstanceSpec, Mechanics, MechanicsError, Params, Rect,
    Registry, Scene, SceneBuilder, StandardScene, SvgAsset, Theme,
};

const STEM_PATH: &str = r#"<path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>"#;

/// A stem drawn by `stem` on its foot that bears a branch, and the branch a round load of radius
/// 24 hanging from its tip. Stem and branch draw the spines they bend along.
fn plant(stem: &str) -> Result<SvgAsset, AssetError> {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<circle id="anchor-pivot-load" cx="190" cy="110" r="1"/>
<g id="part-stem">{stem}
<path id="spine-stem" d="M120 220L120 80" fill="none"/>
<g id="part-branch"><path d="M120 117L190 107L190 113L120 123Z" fill="role:ink"/>
<path id="spine-branch" d="M120 120L190 110" fill="none"/>
<g id="part-load"><circle cx="190" cy="134" r="24" fill="role:ink"/></g></g></g>
</svg>"#
    ))
}

/// A disc of radius 12 about its origin.
fn disc() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/><circle cx="20" cy="20" r="12" fill="role:ink"/></svg>"#,
    )
    .expect("The disc parses.")
}

fn theme() -> Theme {
    let roles = [("ink", "#0F172B"), ("paper", "#FFFFFF")]
        .into_iter()
        .map(|(name, color)| {
            (
                name.to_owned(),
                Role {
                    color: color.parse().expect("A color parses."),
                    pattern: None,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    Theme::new(ThemeSpec {
        min_delta_e: 8.0,
        roles,
    })
    .expect("The theme holds.")
}

/// The plant with its stem drawn by `stem` and its load on a hinge, cutting `part` free at 1 s
/// as `piece` and playing on to 3 s.
fn cut_free(stem: &str, part: &str, piece: &str) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("plant".to_owned(), plant(stem).expect("The plant parses."));
    SceneBuilder::new(
        "spring",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("plant", "plant", [120.0, 220.0])
            .mechanics(Mechanics::default().hinge("load", Hinge::new(1.5))),
    )
    .step(
        "release",
        &["plant"],
        1.0,
        1.0,
        Params::new().with("part", part).with("as", piece),
    )
    .build()
}

/// The plant with its stem drawn by `stem` whose load is cut free at 1 s.
fn sprung(stem: &str) -> StandardScene {
    cut_free(stem, "load", "berry")
        .expect("The scene builds.")
        .output
}

/// Instants from `from` to `to` every tenth of a second.
fn instants(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..)
        .map(move |step| from + 0.1 * f64::from(step))
        .take_while(move |instant| *instant <= to + 1e-9)
}

/// Outline at `time` of the bent shape `shape` of `timeline`.
fn outline(timeline: &Timeline, shape: &str, time: f64) -> Vec<Point> {
    timeline.tracks[shape]
        .outline_at(time)
        .expect("The shape bends.")
}

/// Largest distance between corners of the same index of `first` and `second`.
fn apart(first: &[Point], second: &[Point]) -> f64 {
    assert_eq!(first.len(), second.len());
    first
        .iter()
        .zip(second)
        .map(|(one, other)| one.distance(*other))
        .fold(0.0, f64::max)
}

/// Largest distance the stem of `timeline` moves from its drawn outline over the scene.
fn stem_swing(timeline: &Timeline) -> f64 {
    let drawn = outline(timeline, "plant--bend-0", 0.0);
    instants(0.0, 3.0)
        .map(|instant| apart(&outline(timeline, "plant--bend-0", instant), &drawn))
        .fold(0.0, f64::max)
}

/// Largest distance between the outlines of the stems of `first` and `second` over the scene.
fn stems_apart(first: &Timeline, second: &Timeline) -> f64 {
    instants(0.0, 3.0)
        .map(|instant| {
            apart(
                &outline(first, "plant--bend-0", instant),
                &outline(second, "plant--bend-0", instant),
            )
        })
        .fold(0.0, f64::max)
}

/// Path data the drawing of `timeline` gives the bent shape `shape` before anything moves.
fn drawn_data(timeline: &Timeline, shape: &str) -> String {
    timeline
        .root
        .find(shape)
        .and_then(|element| element.get("d"))
        .expect("The bent shape is drawn as a path.")
        .to_owned()
}

#[test]
fn a_stem_drawn_as_a_polygon_bends_as_the_same_closed_path_does() {
    let (path, polygon) = (
        sprung(STEM_PATH),
        sprung(r#"<polygon points="117,220 117,80 123,80 123,220" fill="role:ink"/>"#),
    );
    let (path, polygon) = (path.timeline(), polygon.timeline());
    assert!(
        stem_swing(path) > 0.5,
        "the stem swings {}",
        stem_swing(path)
    );
    let off = stems_apart(path, polygon);
    assert!(off < 1e-6, "the polygon lies {off} off the path");
}

#[test]
fn a_stem_rounded_by_ry_alone_bends_as_one_rounded_by_rx_and_has_no_square_corner() {
    let rounded = |radius: &str| {
        sprung(&format!(
            r#"<rect x="117" y="80" width="6" height="140" {radius}="2" fill="role:ink"/>"#
        ))
    };
    let (vertical, horizontal) = (rounded("ry"), rounded("rx"));
    let (vertical, horizontal) = (vertical.timeline(), horizontal.timeline());
    let off = stems_apart(vertical, horizontal);
    assert!(off < 1e-6, "rounding by ry lies {off} off rounding by rx");
    let nearest = outline(vertical, "plant--bend-0", 0.0)
        .iter()
        .map(|corner| corner.distance(Point::new(117.0, 80.0)))
        .fold(f64::INFINITY, f64::min);
    assert!(
        nearest > 0.5,
        "the outline passes {nearest} from the square corner"
    );
}

#[test]
fn a_stem_drawn_as_an_ellipse_starts_within_the_ellipse_spanning_it_and_bends_from_it() {
    let scene = sprung(r#"<ellipse cx="120" cy="150" rx="3" ry="70" fill="role:ink"/>"#);
    let timeline = scene.timeline();
    let drawn = outline(timeline, "plant--bend-0", 0.0);
    for corner in &drawn {
        let across = ((corner.x - 120.0) / 3.0).powi(2) + ((corner.y - 150.0) / 70.0).powi(2);
        assert!(
            across <= 1.001,
            "the corner {corner:?} lies outside the ellipse"
        );
    }
    let span = Rect::from_points(drawn.iter().copied()).expect("The outline has corners.");
    for (got, expected) in [
        (span.x, 117.0),
        (span.right(), 123.0),
        (span.y, 80.0),
        (span.bottom(), 220.0),
    ] {
        assert!((got - expected).abs() < 0.05, "the outline spans {span:?}");
    }
    assert!(
        stem_swing(timeline) > 0.5,
        "the stem swings {}",
        stem_swing(timeline)
    );
}

#[test]
fn a_stem_drawn_as_a_stroked_line_bends_as_an_open_outline() {
    let scene =
        sprung(r#"<line x1="120" y1="220" x2="120" y2="80" stroke="role:ink" stroke-width="6"/>"#);
    let timeline = scene.timeline();
    let drawn = outline(timeline, "plant--bend-0", 0.0);
    assert!(drawn.len() > 2, "the line has {} corners", drawn.len());
    for corner in &drawn {
        assert!(
            (corner.x - 120.0).abs() < 1e-6 && (80.0..=220.0).contains(&corner.y),
            "the corner {corner:?} lies off the line"
        );
    }
    assert_eq!(
        timeline.tracks["plant--bend-0"].contours,
        [Contour {
            corners: drawn.len(),
            closed: false,
        }]
    );
    let data = drawn_data(timeline, "plant--bend-0");
    assert!(!data.contains('Z'), "the line is drawn closed as {data}");
    assert!(
        stem_swing(timeline) > 0.5,
        "the stem swings {}",
        stem_swing(timeline)
    );
}

#[test]
fn a_bent_shape_closing_its_first_run_and_not_its_second_closes_only_the_first() {
    let scene = sprung(
        r#"<path d="M117 220L117 80L123 80L123 220ZM120 200L120 100" fill="role:ink" stroke="role:ink"/>"#,
    );
    let timeline = scene.timeline();
    let closed: Vec<bool> = timeline.tracks["plant--bend-0"]
        .contours
        .iter()
        .map(|contour| contour.closed)
        .collect();
    assert_eq!(closed, [true, false]);
    let data = drawn_data(timeline, "plant--bend-0");
    assert_eq!(data.matches('Z').count(), 1, "the path is drawn as {data}");
    let second = data.rfind('M').expect("The path has two runs.");
    assert!(
        data.find('Z').is_some_and(|close| close < second),
        "the path is drawn as {data}"
    );
}

#[test]
fn a_shape_not_displayed_neither_weighs_on_the_stem_nor_takes_its_place() {
    let plain = sprung(STEM_PATH);
    let plain = plain.timeline();
    let hidden = sprung(&format!(
        r#"<rect x="60" y="20" width="120" height="60" display="none" fill="role:ink"/>{STEM_PATH}"#
    ));
    let hidden = hidden.timeline();
    let off = stems_apart(plain, hidden);
    assert!(off < 1e-6, "the stem lies {off} off the plain stem");
    let mut still_hidden = 0;
    hidden.root.walk(&mut |element| {
        if element.name == "rect" && element.get("display") == Some("none") {
            still_hidden += 1;
        }
    });
    assert_eq!(still_hidden, 1);
}

/// Height at which the middle of a disc released above a tray drawn by `tray` comes to rest, the
/// tray placed so that its drawing's level 4 lies at 194 in the scene.
fn rest_on(tray: &str) -> f64 {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), disc());
    registry.register_asset(
        "tray".to_owned(),
        SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20">
<circle id="anchor-origin" cx="50" cy="10" r="1"/>{tray}</svg>"#
        ))
        .expect("The tray parses."),
    );
    let built = SceneBuilder::new(
        "fall",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("tray", "tray", [120.0, 200.0]).mechanics(Mechanics::default()),
    )
    .instance_spec(InstanceSpec::new("load", "load", [120.0, 20.0]).mechanics(Mechanics::default()))
    .step("release", &["load"], 0.0, 0.0, Params::new())
    .build()
    .expect("The scene builds.");
    let bounds = built.output.exit_state().instances["load"].bounds;
    bounds.y + bounds.height / 2.0
}

#[test]
fn a_disc_rests_on_a_tray_drawn_as_a_rect_or_a_polygon_alike() {
    for tray in [
        r#"<rect x="0" y="4" width="100" height="12" fill="role:ink"/>"#,
        r#"<polygon points="0,4 100,4 100,16 0,16" fill="role:ink"/>"#,
    ] {
        let rest = rest_on(tray);
        assert!(
            (rest - 182.0).abs() < 1.5,
            "the disc rests at {rest} on {tray}"
        );
    }
}

#[test]
fn a_disc_falls_past_a_ledge_the_tray_does_not_paint() {
    let rest = rest_on(
        r#"<rect x="0" y="-100" width="100" height="10" fill="none"/><rect x="0" y="4" width="100" height="12" fill="role:ink"/>"#,
    );
    assert!((rest - 182.0).abs() < 1.5, "the disc rests at {rest}");
}

/// A cup at scale 2 whose walls rise from its floor at 52 to 2, `inside` marking where it holds
/// things and its mouth at `mouth`.
fn cup(inside: &str, mouth: f64) -> SvgAsset {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
<defs><path id="inside" d="{inside}"/></defs>
<path d="M2 2H8V52H52V2H58V58H2Z" fill="role:ink"/>
<circle id="anchor-origin" cx="30" cy="58" r="1"/>
<circle id="anchor-inside" cx="30" cy="52" r="1"/>
<circle id="anchor-mouth" cx="30" cy="{mouth}" r="1"/>
</svg>"#
    ))
    .expect("The cup parses.")
}

/// A scene of `seconds` in which `load` is released at `at` beside or in `cup`, whose mouth lies
/// at 176 and inner walls at 156 and 244, the cup hanging on a soft hold when `held` and turned by
/// `turn` degrees about its middle from 1.5 s to 2.5 s.
fn stood(
    cup: SvgAsset,
    load: SvgAsset,
    at: [f64; 2],
    held: bool,
    turn: Option<f64>,
    seconds: f64,
) -> StandardScene {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset("load".to_owned(), load);
    registry.register_asset("cup".to_owned(), cup);
    let mechanics = if held {
        Mechanics::default().hold(Hold::new(5.0, 0.3))
    } else {
        Mechanics::default()
    };
    let mut builder = SceneBuilder::new(
        "cup",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs_f64(seconds),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("cup", "cup", [200.0, 280.0])
            .scale(2.0)
            .mechanics(mechanics),
    )
    .instance_spec(InstanceSpec::new("load", "load", at).mechanics(Mechanics::default()))
    .step("release", &["load"], 0.0, 0.0, Params::new());
    if let Some(turn) = turn {
        builder = builder.step(
            "tween",
            &["cup"],
            1.5,
            2.5,
            Params::new().with("rotate", turn),
        );
    }
    builder.build().expect("The scene builds.").output
}

/// [`stood`] with `load` released at `x` above the mouth of `cup`.
fn dropped(
    cup: SvgAsset,
    load: SvgAsset,
    x: f64,
    held: bool,
    turn: Option<f64>,
    seconds: f64,
) -> StandardScene {
    stood(cup, load, [x, 60.0], held, turn, seconds)
}

/// A flask at scale 2 whose neck, 16 wide inside, opens at its mouth at 6 above a bulb 44 wide
/// from its shoulders at 20 down to its floor at 52.
fn flask() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60">
<defs><path id="inside" d="M22 0V20H8V52H52V20H38V0Z"/></defs>
<path d="M16 0H22V14H16ZM38 0H44V14H38ZM2 14H22V20H2ZM38 14H58V20H38ZM2 20H8V58H2ZM52 20H58V58H52ZM8 52H52V58H8Z" fill="role:ink"/>
<circle id="anchor-origin" cx="30" cy="58" r="1"/>
<circle id="anchor-inside" cx="30" cy="52" r="1"/>
<circle id="anchor-mouth" cx="30" cy="6" r="1"/>
</svg>"#,
    )
    .expect("The flask parses.")
}

/// Container the disc stands in when the scene of `cup` starts with it at `at`, and whether the
/// copy drawn over the container's `front` is hidden then.
fn standing(cup: SvgAsset, at: [f64; 2]) -> (Option<String>, bool) {
    let scene = stood(cup, disc(), at, false, None, 0.1);
    let behind = scene
        .timeline()
        .tracks
        .get("load--held1")
        .is_some_and(|over| over.pose_at(0.0).opacity < 0.5);
    (scene.entry_state().instances["load"].inside.clone(), behind)
}

#[test]
fn a_disc_standing_in_a_cup_is_inside_it_from_the_first_frame() {
    for (place, at) in [
        ("clear of the walls", [200.0, 220.0]),
        ("on the floor", [200.0, 256.0]),
        ("in a corner, sunk into the walls", [167.5, 255.5]),
    ] {
        assert_eq!(
            standing(pocket(52.0), at),
            (Some("cup".to_owned()), true),
            "{place}"
        );
    }
}

#[test]
fn a_disc_standing_in_the_bulb_of_a_flask_beside_its_neck_is_inside_it_from_the_first_frame() {
    assert_eq!(
        standing(flask(), [170.0, 255.5]),
        (Some("cup".to_owned()), true)
    );
}

#[test]
fn a_disc_standing_against_the_outer_wall_of_a_cup_is_inside_nothing() {
    assert_eq!(standing(pocket(52.0), [267.5, 220.0]), (None, false));
}

#[test]
fn a_disc_released_where_one_dropped_in_comes_to_rest_stays_inside_the_cup() {
    let fallen = dropped(pocket(52.0), disc(), 200.0, false, None, 2.0);
    let rest = &fallen.exit_state().instances["load"];
    assert_eq!(rest.inside.as_deref(), Some("cup"));
    let at = [rest.x, rest.y];
    let scene = stood(pocket(52.0), disc(), at, false, None, 2.0);
    for state in [scene.entry_state(), scene.exit_state()] {
        assert_eq!(
            state.instances["load"].inside.as_deref(),
            Some("cup"),
            "{at:?}"
        );
    }
}

/// A cup whose inside reaches from above its mouth at 6 down to its floor at `floor`, which lies
/// at `280 - 2 * (58 - floor)` in the scene.
fn pocket(floor: f64) -> SvgAsset {
    cup(&format!("M8 -40H52V{floor}H8Z"), 6.0)
}

/// A bar 8 units wide and 60 long hanging below its origin, its drawing 10 units longer.
fn bar() -> SvgAsset {
    SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 80">
<circle id="anchor-origin" cx="20" cy="10" r="1"/><rect x="16" y="10" width="8" height="60" fill="role:ink"/></svg>"#,
    )
    .expect("The bar parses.")
}

/// Container the disc released above a cup ends in, `inside` marking where the cup holds things
/// and its mouth at `mouth`.
fn cupped(inside: &str, mouth: f64) -> Option<String> {
    dropped(cup(inside, mouth), disc(), 200.0, false, None, 2.0)
        .exit_state()
        .instances["load"]
        .inside
        .clone()
}

#[test]
fn a_disc_is_inside_a_cup_from_when_its_outline_passes_the_mouth() {
    let mut between = 0;
    for step in 0..=20 {
        let scene = dropped(
            pocket(52.0),
            disc(),
            200.0,
            false,
            None,
            0.2 + 0.01 * f64::from(step),
        );
        let load = &scene.exit_state().instances["load"];
        let bottom = load.bounds.bottom() - 8.0;
        if bottom > 177.0 {
            assert_eq!(load.inside.as_deref(), Some("cup"), "bottom at {bottom}");
        }
        if (177.0..188.0).contains(&bottom) {
            between += 1;
        }
    }
    assert!(
        between > 0,
        "no sample has the mouth between the bottom and the centre"
    );
}

#[test]
fn a_disc_rests_on_the_floor_of_a_cup_shallower_than_it_is_high() {
    let scene = dropped(pocket(10.0), disc(), 200.0, false, None, 2.0);
    let load = &scene.exit_state().instances["load"];
    assert_eq!(load.inside.as_deref(), Some("cup"));
    let (bottom, middle) = (load.bounds.bottom() - 8.0, load.bounds.x + 20.0);
    assert!(
        (bottom - 184.0).abs() < 1.5 && (middle - 200.0).abs() < 1.0,
        "the disc rests with its bottom at {bottom} and its middle at {middle}"
    );
}

#[test]
fn a_bar_longer_than_its_cup_is_deep_stands_on_the_floor_out_of_the_mouth() {
    for held in [false, true] {
        let scene = dropped(pocket(14.0), bar(), 200.0, held, None, 2.0);
        let load = &scene.exit_state().instances["load"];
        assert_eq!(load.inside.as_deref(), Some("cup"));
        let bottom = load.bounds.bottom() - 10.0;
        assert!(
            (bottom - 192.0).abs() < 1.5 && load.rotate.abs() < 1.0,
            "held {held}: the bar rests turned by {} with its bottom at {bottom}",
            load.rotate
        );
        let cup = &scene.timeline().tracks["cup"];
        let swung = instants(0.0, 2.0)
            .map(|instant| cup.pose_at(instant).rotate.abs())
            .fold(0.0, f64::max);
        assert!(swung < 1.0, "held {held}: the cup turns by {swung}");
    }
}

#[test]
fn a_disc_landing_on_the_inner_edge_of_the_rim_falls_in_and_rests_on_the_floor() {
    let scene = dropped(pocket(52.0), disc(), 236.0, false, None, 2.0);
    let load = &scene.exit_state().instances["load"];
    assert_eq!(load.inside.as_deref(), Some("cup"));
    let (middle, centre) = (
        f64::midpoint(load.bounds.x, load.bounds.right()),
        f64::midpoint(load.bounds.y, load.bounds.bottom()),
    );
    assert!(
        (centre + 12.0 - 268.0).abs() < 1.5 && (168.0 - 1.5..=232.0 + 1.5).contains(&middle),
        "the disc rests with its centre at {middle}, {centre}"
    );
}

#[test]
fn a_disc_landing_on_the_rim_of_a_cup_rolls_off_outside_its_wall() {
    let mut beside = 0;
    for step in 0..=30 {
        let scene = dropped(
            pocket(52.0),
            disc(),
            262.0,
            false,
            None,
            0.2 + 0.02 * f64::from(step),
        );
        let load = &scene.exit_state().instances["load"];
        let (left, middle) = (load.bounds.x + 8.0, load.bounds.y + 20.0);
        if (168.0..280.0).contains(&middle) {
            beside += 1;
            assert!(
                left > 255.0,
                "the disc reaches {left} beside the wall at {middle}"
            );
        }
    }
    assert!(beside > 0, "the disc never falls beside the wall");
}

#[test]
fn a_disc_tipped_out_of_a_cup_falls_free_of_it() {
    for turn in [120.0, 180.0] {
        let [early, late] = [3.5, 4.0].map(|seconds| {
            let scene = dropped(pocket(52.0), disc(), 200.0, false, Some(turn), seconds);
            let load = scene.exit_state().instances["load"].clone();
            let middle = (
                load.bounds.x + load.bounds.width / 2.0,
                load.bounds.y + load.bounds.height / 2.0,
            );
            (load.inside, middle)
        });
        assert_eq!(late.0, None, "turned by {turn}: the disc stays in the cup");
        let (across, down) = (late.1.0 - early.1.0, late.1.1 - early.1.1);
        assert!(
            down > 2.0 * across.abs(),
            "turned by {turn}: the disc moves by {across} across and {down} down in its last half second"
        );
    }
}

#[test]
fn a_cup_whose_inside_narrows_to_corners_on_the_mouth_level_holds_a_disc() {
    assert_eq!(
        cupped("M8 6L14 -40H46L52 6V52H8Z", 6.0).as_deref(),
        Some("cup")
    );
}

#[test]
fn a_cup_whose_inside_lies_wholly_below_its_mouth_holds_a_disc() {
    assert_eq!(cupped("M8 6H52V52H8Z", 2.0).as_deref(), Some("cup"));
}

#[test]
fn a_cup_whose_mouth_lies_at_the_floor_of_its_inside_holds_nothing() {
    assert_eq!(cupped("M8 -40H52V52H8Z", 52.0), None);
}

#[test]
fn cutting_a_part_out_carries_the_spines_it_and_its_parts_bend_along() {
    let plant = plant(STEM_PATH).expect("The plant parses.");
    let stem = cut(&plant, "stem")
        .expect("The stem cuts out.")
        .expect("The stem draws something.");
    let info = stem.info();
    assert_eq!(
        info.spine.as_deref(),
        Some([Point::new(120.0, 220.0), Point::new(120.0, 80.0)].as_slice())
    );
    let branch = info.part("branch").expect("The stem bears the branch.");
    assert_eq!(
        branch.spine.as_deref(),
        Some([Point::new(120.0, 120.0), Point::new(190.0, 110.0)].as_slice())
    );
    assert_eq!(info.part("load").and_then(|load| load.spine.as_ref()), None);
}

#[test]
fn a_spine_drawn_as_a_line_runs_between_its_ends() {
    let plant = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/>
<g id="part-stem"><path d="M117 220L117 80L123 80L123 220Z" fill="role:ink"/>
<line id="spine-stem" x1="120" y1="220" x2="120" y2="80"/></g></svg>"#,
    )
    .expect("The plant parses.");
    let stem = plant.info().part("stem").expect("The plant has a stem.");
    assert_eq!(
        stem.spine.as_deref(),
        Some([Point::new(120.0, 220.0), Point::new(120.0, 80.0)].as_slice())
    );
    assert_eq!(stem.pivot, Point::new(120.0, 220.0));
}

/// What parsing the plant gives with its stem's spine marked by `marker`.
fn spined(marker: &str) -> Result<SvgAsset, AssetError> {
    SvgAsset::parse(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
<circle id="anchor-origin" cx="120" cy="220" r="1"/><g id="part-stem">{STEM_PATH}{marker}</g></svg>"#
    ))
}

#[test]
fn a_spine_marked_on_a_group_fails_to_parse() {
    let parsed = spined(r#"<g id="spine-stem"><path d="M120 220L120 80"/></g>"#);
    assert!(
        matches!(&parsed, Err(AssetError::BadSpine(name)) if name == "stem"),
        "the plant parses as {parsed:?}"
    );
}

#[test]
fn a_spine_marked_on_a_polygon_without_points_fails_to_parse() {
    let parsed = spined(r#"<polygon id="spine-stem"/>"#);
    assert!(
        matches!(&parsed, Err(AssetError::BadSpine(name)) if name == "stem"),
        "the plant parses as {parsed:?}"
    );
}

#[test]
fn a_bending_branch_cut_free_bends_on_as_the_piece_and_rests_as_drawn_on_the_plant() {
    let built = cut_free(STEM_PATH, "branch", "twig").expect("The scene builds.");
    let timeline = built.output.timeline();
    let left = outline(timeline, "plant--bend-1", 0.0);
    for instant in instants(1.1, 3.0) {
        let off = apart(&outline(timeline, "plant--bend-1", instant), &left);
        assert!(
            off < 1e-6,
            "the branch left on the plant moves {off} at {instant} s"
        );
    }
    let twig = outline(timeline, "twig--bend-0", 1.0);
    let bent = instants(1.1, 3.0)
        .map(|instant| apart(&outline(timeline, "twig--bend-0", instant), &twig))
        .fold(0.0, f64::max);
    assert!(bent > 0.5, "the twig bends {bent} once cut free");
}

#[test]
fn a_disc_rests_on_a_tray_drawn_as_a_thick_line() {
    let rest =
        rest_on(r#"<line x1="0" y1="10" x2="100" y2="10" stroke="role:ink" stroke-width="12"/>"#);
    assert!((rest - 182.0).abs() < 1.5, "the disc rests at {rest}");
}

/// The plant built with its root posed by `pose` and tweened by `tween`, cutting its load free
/// at 1 s.
fn scaled_plant(
    pose: PartState,
    tween: Option<Params>,
) -> Result<Built<StandardScene>, BuildError> {
    let theme = theme();
    let mut registry = Registry::standard();
    registry.register_asset(
        "plant".to_owned(),
        plant(STEM_PATH).expect("The plant parses."),
    );
    let mut builder = SceneBuilder::new(
        "spring",
        Rect::new(0.0, 0.0, 240.0, 240.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("plant", "plant", [120.0, 220.0])
            .pose(pose)
            .mechanics(Mechanics::default().hinge("load", Hinge::new(1.5))),
    );
    if let Some(params) = tween {
        builder = builder.step("tween", &["plant"], 0.0, 0.5, params);
    }
    builder
        .step(
            "release",
            &["plant"],
            1.0,
            1.0,
            Params::new().with("part", "load").with("as", "berry"),
        )
        .build()
}

#[test]
fn a_modelled_plant_whose_root_is_posed_or_keyed_at_another_scale_fails_the_build() {
    let doubled = PartState {
        scale_x: 2.0,
        scale_y: 2.0,
        ..PartState::default()
    };
    let grown = Params::new().with("scale", [2.0, 2.0]);
    for (pose, tween) in [(doubled, None), (PartState::default(), Some(grown))] {
        let built = scaled_plant(pose, tween);
        assert!(
            matches!(
                built,
                Err(BuildError::Mechanics {
                    error: MechanicsError::Scaled,
                    ..
                })
            ),
            "the scaled plant builds as {:?}",
            built.map(|built| built.diagnostics)
        );
    }
    assert!(scaled_plant(PartState::default(), None).is_ok());
}
