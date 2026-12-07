//! Composites expanded into scene steps, and marks standing for scene points.

use std::collections::BTreeMap;
use std::time::Duration;

use svgoat::theme::{Role, ThemeSpec};
use svgoat::timeline::{Key, Prop};
use svgoat::{
    AnimError, Animation, AnimationContext, Asset, BuildError, Composite, CompositeError,
    CompositeStep, ParamSpec, ParamValue, Params, Rect, Registry, RenderCtx, Requirements, Scene,
    SceneBuilder, StandardScene, SvgAsset, TargetPath, TargetReq, Theme,
};

const BOX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
  <rect width="20" height="20" fill="role:paper" stroke="role:ink"/>
</svg>"#;

const CAPPER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" data-act="cap-on">
  <rect width="20" height="10" fill="role:ink"/>
</svg>"#;

const FLOWER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <g stroke="role:ink" fill="role:ink/40">
    <path d="M20 40V20" fill="none"/>
    <g id="part-head">
      <circle cx="20" cy="10" r="6"/>
      <g id="part-petal"><path d="M26 10h6"/></g>
      <circle id="anchor-bee" cx="20" cy="4" r="1"/>
    </g>
    <g id="stump-head"><path d="M18 20h4"/></g>
  </g>
  <circle id="anchor-pivot-head" cx="20" cy="16" r="1"/>
  <circle id="anchor-axis-petal" cx="32" cy="16" r="1"/>
</svg>"#;

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

fn theme() -> Theme {
    let role = |hex: &str| Role {
        color: hex.parse().unwrap(),
        pattern: None,
    };
    Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from([
            ("ink".to_owned(), role("#1A1A1A")),
            ("paper".to_owned(), role("#FFFFFF")),
        ]),
    })
    .unwrap()
}

/// Moves its target along the `via` points, one point per equal share of its span.
struct Route;

impl Animation for Route {
    fn requirements(&self, _: &Params) -> Requirements {
        Requirements::exactly(vec![TargetReq::new("subject")])
    }

    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }

    fn apply(&self, context: &mut AnimationContext<'_>) -> Result<(), AnimError> {
        let Some(ParamValue::List(points)) = context.param("via") else {
            return Err(AnimError("`via` needs a list".to_owned()));
        };
        let count = f64::from(u32::try_from(points.len()).unwrap());
        let keys = (1_u32..)
            .map(f64::from)
            .zip(points)
            .map(|(position, point)| match point {
                ParamValue::Pair([x, _]) => Ok(Key::new(context.at(position / count), *x)),
                _ => Err(AnimError("`via` needs points".to_owned())),
            })
            .collect::<Result<_, _>>()?;
        context.animate(TargetPath::Root(0), Prop::TranslateX, keys);
        Ok(())
    }
}

fn inner(animation: &str, roles: &[&str], params: Params, start: f64, end: f64) -> CompositeStep {
    CompositeStep {
        animation: animation.to_owned(),
        roles: roles.iter().map(|&role| role.to_owned()).collect(),
        params,
        start,
        end,
    }
}

/// `nudge` moves its item to `to` over 2 of 4 beats and checks the dock for 1, a hold closing it.
fn nudge() -> Composite {
    Composite {
        roles: vec!["item".to_owned(), "dock".to_owned()],
        beats: 4.0,
        params: Params::new().with("to", [50.0, 50.0]),
        steps: vec![
            inner(
                "move",
                &["item"],
                Params::new().with("to", "param:to"),
                0.0,
                2.0,
            ),
            inner(
                "done",
                &["dock"],
                Params::new().with("role", "ink/60"),
                2.0,
                3.0,
            ),
        ],
    }
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("box", SvgAsset::parse(BOX).unwrap());
    registry.register_asset("capper", SvgAsset::parse(CAPPER).unwrap());
    registry.register_animation("route", Route);
    registry.register_composite("nudge", nudge());
    registry
}

/// A step as animation, targets, start, end and params.
type Step<'a> = (&'a str, &'a [&'a str], f64, f64, Params);

/// A scene of screw cap `item`, box `dock` and tool `capper`, with mark `pier`, running `steps`.
fn scene(registry: &Registry, steps: &[Step<'_>]) -> Result<StandardScene, BuildError> {
    let theme = theme();
    let mut builder = SceneBuilder::new("dock", VIEW, Duration::from_secs(4), registry, &theme)
        .instance("item", "screw-cap", [100.0, 100.0])
        .instance("dock", "box", [300.0, 100.0])
        .instance("capper", "capper", [200.0, 250.0])
        .mark("pier", [250.0, 80.0]);
    for (animation, targets, start, end, params) in steps {
        builder = builder.step(*animation, targets, *start, *end, params.clone());
    }
    builder.build().map(|built| built.output)
}

fn svg(scene: &StandardScene) -> String {
    scene.render(&RenderCtx::default()).into_string()
}

#[test]
fn a_composite_plays_its_inner_steps_over_beats_of_the_step_span() {
    let registry = registry();
    let given = Params::new().with("to", [200.0, 60.0]);
    let composed = scene(&registry, &[("nudge", &["item", "dock"], 0.5, 2.5, given)]).unwrap();
    let explicit = scene(
        &registry,
        &[
            (
                "move",
                &["item"],
                0.5,
                1.5,
                Params::new().with("to", [200.0, 60.0]),
            ),
            (
                "done",
                &["dock"],
                1.5,
                2.0,
                Params::new().with("role", "ink/60"),
            ),
        ],
    )
    .unwrap();
    assert_eq!(svg(&composed), svg(&explicit));
    assert_eq!(composed.steps().len(), 1);
    assert_eq!(composed.steps()[0].animation, "nudge");
    let defaulted = scene(
        &registry,
        &[("nudge", &["item", "dock"], 0.0, 4.0, Params::new())],
    )
    .unwrap();
    let exit = &defaulted.exit_state().instances["item"];
    assert!(
        (exit.x - 50.0).abs() < 1e-9 && (exit.y - 50.0).abs() < 1e-9,
        "{exit:?}"
    );
}

#[test]
fn composites_nest_and_pass_params_through() {
    let mut registry = registry();
    registry.register_composite(
        "double",
        Composite {
            roles: vec!["a".to_owned(), "b".to_owned()],
            beats: 2.0,
            params: Params::new(),
            steps: vec![
                inner(
                    "nudge",
                    &["a", "b"],
                    Params::new().with("to", "param:first"),
                    0.0,
                    1.0,
                ),
                inner(
                    "nudge",
                    &["a", "b"],
                    Params::new().with("to", [20.0, 30.0]),
                    1.0,
                    2.0,
                ),
            ],
        },
    );
    let nested = scene(
        &registry,
        &[(
            "double",
            &["item", "dock"],
            0.0,
            4.0,
            Params::new().with("first", "mark:pier"),
        )],
    )
    .unwrap();
    let explicit = scene(
        &registry,
        &[
            (
                "move",
                &["item"],
                0.0,
                1.0,
                Params::new().with("to", [250.0, 80.0]),
            ),
            (
                "done",
                &["dock"],
                1.0,
                1.5,
                Params::new().with("role", "ink/60"),
            ),
            (
                "move",
                &["item"],
                2.0,
                3.0,
                Params::new().with("to", [20.0, 30.0]),
            ),
            (
                "done",
                &["dock"],
                3.0,
                3.5,
                Params::new().with("role", "ink/60"),
            ),
        ],
    )
    .unwrap();
    assert_eq!(svg(&nested), svg(&explicit));
}

#[test]
fn marks_stand_for_points_in_params_and_lists() {
    let registry = registry();
    let marked = scene(
        &registry,
        &[
            (
                "move",
                &["dock"],
                0.0,
                1.0,
                Params::new().with("to", "mark:pier"),
            ),
            (
                "route",
                &["item"],
                1.0,
                3.0,
                Params::new().with(
                    "via",
                    ParamValue::List(vec!["mark:pier".into(), [10.0, 0.0].into()]),
                ),
            ),
        ],
    )
    .unwrap();
    let explicit = scene(
        &registry,
        &[
            (
                "move",
                &["dock"],
                0.0,
                1.0,
                Params::new().with("to", [250.0, 80.0]),
            ),
            (
                "route",
                &["item"],
                1.0,
                3.0,
                Params::new().with(
                    "via",
                    ParamValue::List(vec![[250.0, 80.0].into(), [10.0, 0.0].into()]),
                ),
            ),
        ],
    )
    .unwrap();
    assert_eq!(svg(&marked), svg(&explicit));
    let unknown = |params: Params| {
        scene(
            &registry,
            &[
                ("move", &["dock"], 0.0, 1.0, Params::new()),
                ("route", &["item"], 1.0, 2.0, params),
            ],
        )
    };
    for params in [
        Params::new().with("via", "mark:nowhere"),
        Params::new().with("via", ParamValue::List(vec!["mark:nowhere".into()])),
    ] {
        assert_eq!(
            unknown(params).unwrap_err(),
            BuildError::UnknownMark {
                scene: "dock".to_owned(),
                step: 1,
                mark: "nowhere".to_owned(),
            }
        );
    }
}

/// The error of a scene calling composite `faulty` on `item` and `dock`.
fn faulty(composite: Composite, params: Params) -> BuildError {
    let mut registry = registry();
    registry.register_composite("faulty", composite);
    scene(
        &registry,
        &[
            ("done", &["item"], 0.0, 1.0, Params::new()),
            ("faulty", &["item", "dock"], 1.0, 3.0, params),
        ],
    )
    .unwrap_err()
}

fn failure(error: CompositeError) -> BuildError {
    BuildError::Composite {
        scene: "dock".to_owned(),
        step: 1,
        composite: "faulty".to_owned(),
        error,
    }
}

#[test]
fn a_composite_needs_known_roles_given_params_and_steps_within_its_beats() {
    let with = |steps: Vec<CompositeStep>, beats: f64| Composite {
        roles: vec!["item".to_owned(), "dock".to_owned()],
        beats,
        params: Params::new(),
        steps,
    };
    let moving = |params: Params| vec![inner("move", &["item"], params, 0.0, 1.0)];
    assert_eq!(
        faulty(
            with(
                vec![inner("done", &["crane"], Params::new(), 0.0, 1.0)],
                2.0
            ),
            Params::new()
        ),
        failure(CompositeError::UnknownRole("crane".to_owned()))
    );
    for params in [
        Params::new().with("to", "param:goal"),
        Params::new().with("via", ParamValue::List(vec!["param:goal".into()])),
    ] {
        assert_eq!(
            faulty(with(moving(params), 2.0), Params::new()),
            failure(CompositeError::MissingParam("goal".to_owned()))
        );
    }
    assert_eq!(
        faulty(
            with(moving(Params::new().with("to", "param:goal")), 2.0),
            Params::new().with("goal", "mark:nowhere"),
        ),
        BuildError::UnknownMark {
            scene: "dock".to_owned(),
            step: 1,
            mark: "nowhere".to_owned(),
        }
    );
    for (start, end) in [(-1.0, 1.0), (1.5, 1.0), (1.0, 2.5)] {
        assert_eq!(
            faulty(
                with(
                    vec![inner("done", &["dock"], Params::new(), start, end)],
                    2.0
                ),
                Params::new()
            ),
            failure(CompositeError::Span { start, end })
        );
    }
    for beats in [0.0, f64::INFINITY] {
        assert_eq!(
            faulty(with(Vec::new(), beats), Params::new()),
            failure(CompositeError::Beats(beats))
        );
    }
    assert_eq!(
        faulty(
            Composite {
                roles: vec!["item".to_owned()],
                ..with(Vec::new(), 1.0)
            },
            Params::new()
        ),
        BuildError::TargetCount {
            scene: "dock".to_owned(),
            animation: "faulty".to_owned(),
            got: 2,
            expected: "1".to_owned(),
        }
    );
}

#[test]
fn a_composite_calling_itself_fails_instead_of_recursing() {
    let mut registry = registry();
    let calling = |callee: &str| Composite {
        roles: vec!["item".to_owned()],
        beats: 1.0,
        params: Params::new(),
        steps: vec![inner(callee, &["item"], Params::new(), 0.0, 1.0)],
    };
    registry
        .register_composite("ping", calling("pong"))
        .register_composite("pong", calling("ping"));
    let error = scene(&registry, &[("ping", &["item"], 0.0, 1.0, Params::new())]).unwrap_err();
    assert_eq!(
        error,
        BuildError::Composite {
            scene: "dock".to_owned(),
            step: 0,
            composite: "ping".to_owned(),
            error: CompositeError::Cycle,
        }
    );
}

#[test]
fn composites_load_from_data_and_replace_animations_of_the_same_name() {
    let loaded: Composite = serde_json::from_str(
        r#"{"roles":["item","dock"],"beats":4,"params":{"to":[50,50]},"steps":[
            {"animation":"move","roles":["item"],"params":{"to":"param:to"},"start":0,"end":2},
            {"animation":"done","roles":["dock"],"params":{"role":"ink/60"},"start":2,"end":3}]}"#,
    )
    .unwrap();
    assert_eq!(loaded, nudge());
    assert!(
        serde_json::from_str::<Composite>(r#"{"roles":[],"beats":1,"steps":[],"extra":1}"#)
            .is_err()
    );
    let mut registry = registry();
    registry.register_composite("move", nudge());
    assert!(registry.animation("move").is_none());
    assert!(registry.composites().any(|(name, _)| name == "move"));
    registry.register_animation("nudge", Route);
    assert!(registry.composite("nudge").is_none());
}

#[test]
fn standard_composites_act_then_check_what_the_act_changed_then_hold() {
    let registry = registry();
    let cases: [(&str, &[&str], Vec<Step<'_>>); 4] = [
        (
            "seal",
            &["dock", "item"],
            vec![
                ("cap-on", &["item"], 0.0, 2.0, Params::new()),
                ("done", &["dock"], 2.0, 3.0, Params::new()),
            ],
        ),
        (
            "photograph",
            &["dock", "item"],
            vec![
                ("snap", &["item"], 0.0, 2.0, Params::new()),
                ("done", &["item"], 2.0, 3.0, Params::new()),
            ],
        ),
        (
            "cool",
            &["dock"],
            vec![
                (
                    "cold",
                    &["dock"],
                    0.0,
                    2.0,
                    Params::new().with("intensity", 1.0),
                ),
                ("done", &["dock"], 2.0, 3.0, Params::new()),
            ],
        ),
        (
            "confirm",
            &["dock"],
            vec![("done", &["dock"], 0.0, 2.0, Params::new())],
        ),
    ];
    for (name, targets, steps) in cases {
        let composed = scene(&registry, &[(name, targets, 0.0, 4.0, Params::new())]).unwrap();
        let explicit = scene(&registry, &steps).unwrap();
        assert_eq!(svg(&composed), svg(&explicit), "{name}");
    }
    let cooler = scene(
        &registry,
        &[(
            "cool",
            &["dock"],
            0.0,
            4.0,
            Params::new().with("intensity", 3.0),
        )],
    )
    .unwrap();
    let explicit = scene(
        &registry,
        &[
            (
                "cold",
                &["dock"],
                0.0,
                2.0,
                Params::new().with("intensity", 3.0),
            ),
            ("done", &["dock"], 2.0, 3.0, Params::new()),
        ],
    )
    .unwrap();
    assert_eq!(svg(&cooler), svg(&explicit));
}

#[test]
fn an_inner_step_plays_the_act_its_tool_drawing_names() {
    let mut registry = registry();
    let apply = Composite {
        roles: vec!["tool".to_owned(), "work".to_owned()],
        beats: 2.0,
        params: Params::new(),
        steps: vec![inner("act:tool", &["work"], Params::new(), 0.0, 1.0)],
    };
    registry.register_composite("apply", apply.clone());
    assert_eq!(
        SvgAsset::parse(CAPPER).unwrap().info().act.as_deref(),
        Some("cap-on")
    );
    let applied = scene(
        &registry,
        &[("apply", &["capper", "item"], 0.0, 2.0, Params::new())],
    )
    .unwrap();
    let explicit = scene(&registry, &[("cap-on", &["item"], 0.0, 1.0, Params::new())]).unwrap();
    assert_eq!(svg(&applied), svg(&explicit));
    let failed = |registry: &Registry, targets: &[&str]| {
        scene(
            registry,
            &[
                ("done", &["item"], 0.0, 1.0, Params::new()),
                ("apply", targets, 1.0, 3.0, Params::new()),
            ],
        )
        .unwrap_err()
    };
    assert_eq!(
        failed(&registry, &["dock", "item"]),
        BuildError::Composite {
            scene: "dock".to_owned(),
            step: 1,
            composite: "apply".to_owned(),
            error: CompositeError::NoAct("dock".to_owned()),
        }
    );
    assert_eq!(
        failed(&registry, &["crane", "item"]),
        BuildError::UnknownInstance {
            scene: "dock".to_owned(),
            step: 1,
            name: "crane".to_owned(),
        }
    );
    registry.register_composite(
        "apply",
        Composite {
            steps: vec![inner("act:hand", &["work"], Params::new(), 0.0, 1.0)],
            ..apply
        },
    );
    assert_eq!(
        failed(&registry, &["capper", "item"]),
        BuildError::Composite {
            scene: "dock".to_owned(),
            step: 1,
            composite: "apply".to_owned(),
            error: CompositeError::UnknownRole("hand".to_owned()),
        }
    );
    let mut unregistered = Registry::standard();
    unregistered.register_asset("box", SvgAsset::parse(BOX).unwrap());
    unregistered.register_asset(
        "capper",
        SvgAsset::parse(&CAPPER.replace("cap-on", "slice")).unwrap(),
    );
    unregistered.register_composite(
        "apply",
        Composite {
            roles: vec!["tool".to_owned(), "work".to_owned()],
            beats: 2.0,
            params: Params::new(),
            steps: vec![inner("act:tool", &["work"], Params::new(), 0.0, 1.0)],
        },
    );
    assert_eq!(
        scene(
            &unregistered,
            &[("apply", &["capper", "item"], 0.0, 2.0, Params::new())]
        )
        .unwrap_err(),
        BuildError::UnknownAnimation {
            scene: "dock".to_owned(),
            name: "slice".to_owned(),
        }
    );
}

#[test]
fn overlapping_inner_moves_report_the_scene_step() {
    let mut registry = registry();
    registry.register_composite(
        "conflicting",
        Composite {
            roles: vec!["item".to_owned()],
            beats: 1.0,
            params: Params::new(),
            steps: vec![
                inner(
                    "move",
                    &["item"],
                    Params::new().with("to", [120.0, 100.0]),
                    0.0,
                    1.0,
                ),
                inner(
                    "move",
                    &["item"],
                    Params::new().with("to", [140.0, 100.0]),
                    0.0,
                    1.0,
                ),
            ],
        },
    );
    let theme = theme();
    let built = SceneBuilder::new("dock", VIEW, Duration::from_secs(4), &registry, &theme)
        .instance("item", "box", [100.0, 100.0])
        .step("confirm", &["item"], 0.0, 1.0, Params::new())
        .step("conflicting", &["item"], 1.0, 3.0, Params::new())
        .build()
        .unwrap();
    let conflict = built
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == svgoat::DiagnosticCode::PropertyConflict)
        .expect("overlapping inner moves must conflict");
    assert!(conflict.message.starts_with("steps 1 and 1 both drive"));
}

#[test]
fn unused_composite_roles_require_known_instances() {
    assert_eq!(
        scene(
            &registry(),
            &[("photograph", &["ghost", "item"], 0.0, 4.0, Params::new())]
        )
        .unwrap_err(),
        BuildError::UnknownInstance {
            scene: "dock".to_owned(),
            step: 0,
            name: "ghost".to_owned(),
        }
    );
}

#[test]
fn composites_target_released_parts_and_reject_unknown_instances() {
    let (mut registry, theme) = (registry(), theme());
    registry.register_asset("flower", SvgAsset::parse(FLOWER).unwrap());
    let build = |target| {
        SceneBuilder::new("release", VIEW, Duration::from_secs(4), &registry, &theme)
            .instance("flower", "flower", [100.0, 100.0])
            .step(
                "release",
                &["flower"],
                0.0,
                0.0,
                Params::new().with("part", "head").with("as", "bloom"),
            )
            .step("confirm", &[target], 1.0, 3.0, Params::new())
            .build()
    };
    let scene = build("bloom").unwrap().output;
    assert!(scene.exit_state().instances.contains_key("bloom"));
    assert_eq!(
        build("blom").unwrap_err(),
        BuildError::UnknownInstance {
            scene: "release".to_owned(),
            step: 1,
            name: "blom".to_owned(),
        }
    );
}

#[test]
fn composite_spans_must_fit_the_scene_even_without_inner_steps() {
    let mut registry = registry();
    registry.register_composite(
        "empty",
        Composite {
            roles: vec!["item".to_owned()],
            beats: 1.0,
            params: Params::new(),
            steps: Vec::new(),
        },
    );
    for animation in ["confirm", "empty"] {
        for (start, end) in [(0.0, 6.0), (-1.0, 2.0), (2.0, 1.0)] {
            assert_eq!(
                scene(
                    &registry,
                    &[(animation, &["item"], start, end, Params::new())]
                )
                .unwrap_err(),
                BuildError::InvalidSpan {
                    scene: "dock".to_owned(),
                    step: 0,
                    start,
                    end,
                    duration: 4.0,
                }
            );
        }
        scene(
            &registry,
            &[(animation, &["item"], -0.5e-9, 4.0 + 0.5e-9, Params::new())],
        )
        .unwrap();
    }
}
