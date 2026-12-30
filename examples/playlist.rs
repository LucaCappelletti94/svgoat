//! Writes a three-scene playlist with one mismatched join.

use core::time::Duration;
use std::collections::BTreeMap;

use svgoat::playlist::Playlist;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{InstanceSpec, Params, Rect, SceneBuilder, SvgAsset, Theme};

fn main() {
    let destination = std::env::args_os()
        .nth(1)
        .expect("Provide the playlist output path.");
    let role = |color: &str| Role {
        color: color.parse().expect("Valid theme color."),
        pattern: None,
    };
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles: BTreeMap::from([
            ("ink".into(), role("#202020")),
            ("paper".into(), role("#ffffff")),
        ]),
    })
    .expect("Valid demonstration theme.");
    let mut registry = svgoat::Registry::standard();
    registry.register_asset("marker", SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><circle cx="20" cy="20" r="16" fill="role:paper" stroke="role:ink" stroke-width="2"/><path d="M12 20h16M20 12v16" stroke="role:ink" stroke-width="2"/></svg>"#,
    ).expect("Valid demonstration asset."));
    let view = Rect::new(0.0, 0.0, 400.0, 220.0);
    let scene = |identity: &str, description: &str, start: f64, finish: f64| {
        SceneBuilder::new(identity, view, Duration::from_secs(3), &registry, &theme)
            .caption(identity, description)
            .instance_spec(InstanceSpec::scene("marker", "marker", [start, 130.0]))
            .step(
                "move",
                &["marker"],
                0.0,
                2.5,
                Params::new().with("to", [finish, 130.0]),
            )
            .build()
            .expect("Valid demonstration scene.")
            .output
    };
    let first = scene("first", "Move right", 60.0, 180.0);
    let second = scene("second", "Continue from the same position", 180.0, 300.0);
    let third = scene(
        "third",
        "Restart elsewhere with a mismatched join",
        100.0,
        220.0,
    );
    let playlist = Playlist::from_scenes("Synthetic movement", &[&first, &second, &third]);
    let output = std::fs::File::create(destination).expect("Create playlist output.");
    serde_json::to_writer_pretty(output, &playlist).expect("Write playlist output.");
}
