//! Standard assets compose through their public geometry contracts.

use std::collections::BTreeMap;
use std::time::Duration;

use svgoat::state::PartState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{InstanceSpec, Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, Theme};

type Contract = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    &'static [&'static str],
);

const CONTRACTS: &[Contract] = &[
    (
        "tube",
        &["liquid", "powder", "solid"],
        &[],
        &["mouth", "inside", "label", "bottom", "pivot-liquid"],
    ),
    (
        "vial",
        &["liquid", "powder", "solid"],
        &[],
        &["mouth", "inside", "label", "bottom", "pivot-liquid"],
    ),
    (
        "bottle",
        &["liquid"],
        &[],
        &["mouth", "inside", "label", "pivot-liquid"],
    ),
    (
        "beaker",
        &["liquid"],
        &[],
        &["mouth", "inside", "label", "pivot-liquid"],
    ),
    ("box", &[], &[], &["mouth", "inside", "label"]),
    (
        "screw-cap",
        &["grip", "rib-0", "rib-1", "rib-2", "rib-3"],
        &[],
        &[],
    ),
    (
        "vented-cap",
        &["grip", "rib-0", "rib-1", "rib-2", "rib-3"],
        &[],
        &[],
    ),
    ("plug-lid", &[], &[], &[]),
    (
        "pipette",
        &["bulb", "liquid"],
        &[],
        &["tip", "pivot-bulb", "pivot-liquid"],
    ),
    (
        "dispenser",
        &["plunger", "liquid"],
        &[],
        &["tip", "intake", "pivot-liquid"],
    ),
    ("rotor", &["rotor"], &[], &["pivot-rotor"]),
    ("surface", &[], &[], &[]),
    ("lcd", &[], &[], &[]),
    ("dial", &["needle"], &[], &["pivot-needle"]),
    ("tag", &[], &[], &[]),
    ("qr-label", &[], &["blank", "coded"], &[]),
    ("barcode-label", &[], &["blank", "coded"], &[]),
    ("data-matrix-label", &[], &["blank", "coded"], &[]),
    ("scan-line", &[], &[], &[]),
    ("scan-bracket", &[], &[], &["pivot"]),
    ("glint", &[], &[], &["pivot"]),
    ("photo-card", &[], &[], &["pivot", "inside"]),
    ("drop", &[], &[], &["pivot"]),
    ("tissue", &["flap"], &[], &["pivot", "pivot-flap"]),
    ("scalpel", &[], &[], &["pivot"]),
    (
        "phone",
        &["screen"],
        &["idle", "viewfinder"],
        &["lens", "screen"],
    ),
    ("hand", &[], &["open", "pinch", "point"], &["grip"]),
    (
        "person",
        &["leg-left", "leg-right", "arm-left", "arm-right"],
        &["standing", "crouching", "walking", "carrying"],
        &[
            "pivot-leg-left",
            "pivot-leg-right",
            "pivot-arm-left",
            "pivot-arm-right",
        ],
    ),
    ("arrow", &[], &[], &[]),
    ("loop-arrow", &[], &[], &[]),
];

fn theme() -> Theme {
    let roles = [
        ("ink", "#1A1A1A"),
        ("paper", "#FFFFFF"),
        ("sample", "#56B4E9"),
    ]
    .into_iter()
    .map(|(name, colour)| {
        (
            name.to_owned(),
            Role {
                color: colour.parse().unwrap(),
                pattern: None,
            },
        )
    })
    .collect::<BTreeMap<_, _>>();
    Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles,
    })
    .unwrap()
}

#[test]
fn standard_assets_compose_in_every_state() {
    let registry = Registry::standard();
    let theme = theme();
    for &(name, parts, states, anchors) in CONTRACTS {
        let asset = registry
            .asset(name)
            .unwrap_or_else(|| panic!("missing asset {name}"));
        let information = asset.info();
        for part in parts {
            assert!(information.part(part).is_some(), "{name} lacks part {part}");
        }
        for anchor in anchors.iter().copied().chain(["origin"]) {
            assert!(
                information.anchors.contains_key(anchor),
                "{name} lacks anchor {anchor}"
            );
        }
        for state in states {
            assert!(information.has_state(state), "{name} lacks state {state}");
        }
        let variants =
            std::iter::once(None).chain(states.iter().map(|state| Some((*state).to_owned())));
        for state in variants {
            let mut instance = InstanceSpec::new("subject", name, [350.0, 200.0]);
            instance.state = state;
            for slot in &information.slots {
                instance = instance.slot(slot, "sample");
            }
            let scene = SceneBuilder::new(
                "asset",
                Rect::new(0.0, 0.0, 700.0, 250.0),
                Duration::from_secs(1),
                &registry,
                &theme,
            )
            .instance_spec(instance)
            .build()
            .unwrap_or_else(|error| panic!("{name} cannot compose {error}"))
            .output;
            let rendered = scene.render(&RenderCtx::default()).into_string();
            assert!(!rendered.contains("role:"), "{name} has unresolved roles");
            assert!(!rendered.contains("slot:"), "{name} has unresolved slots");
        }
    }
}

#[test]
fn moving_tube_reshapes_its_liquid() {
    let registry = Registry::standard();
    let theme = theme();
    let scene = SceneBuilder::new(
        "move",
        Rect::new(0.0, 0.0, 400.0, 200.0),
        Duration::from_secs(3),
        &registry,
        &theme,
    )
    .instance_spec(
        InstanceSpec::new("tube", "tube", [60.0, 150.0])
            .slot("liquid", "sample")
            .slot("powder", "sample")
            .slot("solid", "sample")
            .part(
                "liquid",
                PartState {
                    scale_y: 0.8,
                    ..PartState::default()
                },
            ),
    )
    .step(
        "move",
        &["tube"],
        0.0,
        2.0,
        Params::new().with("to", [300.0, 150.0]),
    )
    .build()
    .unwrap()
    .output;
    assert!(scene.timeline().tracks["tube--surface-liquid"].reshapes());
    let rendered = scene.render(&RenderCtx::default()).into_string();
    assert!(rendered.contains("d:path(\"M"), "{rendered}");
    let parts = &scene.exit_state().instances["tube"].parts;
    assert_eq!(parts.keys().collect::<Vec<_>>(), ["liquid"]);
    assert!((parts["liquid"].scale_y - 0.8).abs() < 1e-9);
}
