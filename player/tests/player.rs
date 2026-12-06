//! Host-side playlist loading and join reports.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::playlist::Playlist;
use svgoat::state::CameraState;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{
    CameraMove, Dissolve, Params, Rect, Reframe, Registry, SceneBuilder, SequenceBuilder,
    StandardScene, SvgAsset, Theme,
};
use svgoat_player::Player;

fn fixture() -> (Registry, Theme) {
    let roles = [("ink", "#202020"), ("paper", "#ffffff")].map(|(name, color)| {
        (
            name.to_owned(),
            Role {
                color: color.parse().unwrap(),
                pattern: None,
            },
        )
    });
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from(roles),
    })
    .unwrap();
    let mut registry = Registry::standard();
    registry.register_asset(
        "marker",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="role:ink"/></svg>"#,
        )
        .unwrap(),
    );
    (registry, theme)
}

/// A scene moving the marker from `start` to `finish` along the middle line.
fn moving(
    registry: &Registry,
    theme: &Theme,
    identity: &str,
    start: f64,
    finish: f64,
) -> StandardScene {
    SceneBuilder::new(
        identity,
        Rect::new(0.0, 0.0, 200.0, 100.0),
        Duration::from_secs(2),
        registry,
        theme,
    )
    .caption(identity, "Move marker")
    .instance("marker", "marker", [start, 50.0])
    .step(
        "move",
        &["marker"],
        0.0,
        2.0,
        Params::new().with("to", [finish, 50.0]),
    )
    .build()
    .unwrap()
    .output
}

#[test]
fn player_loads_rendered_scenes_and_compares_exit_to_entry() {
    let (registry, theme) = fixture();
    let scene = |identity: &str, start: f64, finish: f64| {
        moving(&registry, &theme, identity, start, finish)
    };
    let first = scene("first", 20.0, 60.0);
    let second = scene("second", 60.0, 100.0);
    let nearby = scene("nearby", 60.25, 100.0);
    let third = scene("third", 30.0, 80.0);
    let playlist = Playlist::from_scenes("procedure", &[&first, &second, &nearby, &third]);
    let player = Player::new(&serde_json::to_string(&playlist).unwrap()).unwrap();
    let decoded: Playlist = serde_json::from_str(&player.scenes().unwrap()).unwrap();
    assert_eq!(decoded, playlist);
    assert_eq!(player.differences(0, 1).unwrap(), "");
    assert_eq!(player.differences(0, 2).unwrap(), "");
    let difference = player.differences(1, 3).unwrap();
    assert!(
        difference.starts_with("marker — Position — "),
        "{difference}"
    );
    assert!(difference.contains("100"), "{difference}");
    assert!(difference.contains("30"), "{difference}");
    assert_eq!(difference.lines().count(), 1);
    let backwards = player.differences(3, 0).unwrap();
    assert!(backwards.starts_with("marker — Position — "), "{backwards}");
    assert!(backwards.contains("80"), "{backwards}");
    assert!(backwards.contains("20"), "{backwards}");

    let cut = SequenceBuilder::new("cut")
        .scene(Arc::new(first))
        .scene(Arc::new(second))
        .cut(Arc::new(third))
        .build()
        .unwrap()
        .output;
    let player =
        Player::new(&serde_json::to_string(&Playlist::from_sequence(&cut)).unwrap()).unwrap();
    assert_eq!(player.differences(1, 2).unwrap(), "");
    assert!(
        player
            .differences(0, 2)
            .unwrap()
            .starts_with("marker — Position — ")
    );
}

#[test]
fn camera_moves_leave_the_framing_out_of_the_join_report() {
    let (registry, theme) = fixture();
    let zoomed = SceneBuilder::new(
        "zoomed",
        Rect::new(0.0, 0.0, 200.0, 100.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance("marker", "marker", [60.0, 50.0])
    .camera("marker", 2.0)
    .build()
    .unwrap()
    .output;
    let moved = SequenceBuilder::new("moved")
        .scene(Arc::new(moving(&registry, &theme, "first", 20.0, 60.0)))
        .camera(
            Arc::new(zoomed),
            CameraMove::new(Duration::from_millis(500)),
        )
        .build()
        .unwrap()
        .output;
    let player =
        Player::new(&serde_json::to_string(&Playlist::from_sequence(&moved)).unwrap()).unwrap();
    assert_eq!(player.differences(0, 1).unwrap(), "");
    let back = player.differences(1, 0).unwrap();
    assert!(back.contains("camera — Camera — "), "{back}");
}

#[test]
fn reframes_report_no_state_differences_into_the_scene_they_enter() {
    let (registry, theme) = fixture();
    let first = moving(&registry, &theme, "first", 20.0, 60.0);
    let elsewhere = moving(&registry, &theme, "elsewhere", 150.0, 180.0);
    let reframed = SequenceBuilder::new("reframed")
        .scene(Arc::new(first))
        .reframe(
            Arc::new(elsewhere),
            Reframe {
                to: None,
                from: Some(CameraState {
                    x: 190.0,
                    y: 50.0,
                    zoom: 1.0,
                }),
                camera: CameraMove::new(Duration::from_millis(500)),
                fade_out: None,
                dissolve: Dissolve::default(),
            },
        )
        .deny_warnings()
        .build()
        .unwrap()
        .output;
    let player =
        Player::new(&serde_json::to_string(&Playlist::from_sequence(&reframed)).unwrap()).unwrap();
    assert_eq!(player.differences(0, 1).unwrap(), "");
    let back = player.differences(1, 0).unwrap();
    assert!(back.starts_with("marker — Position — "), "{back}");
}
