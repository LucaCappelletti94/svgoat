//! Role bindings that turn an instance's or a part's ink into another role.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use svgoat::state::DifferenceKind;
use svgoat::theme::{PaintError, Role, ThemeSpec};
use svgoat::{
    BuildError, InstanceSpec, MismatchPolicy, Rect, Registry, Scene, SceneBuilder, SequenceBuilder,
    StandardScene, SvgAsset, Theme,
};

#[test]
fn translucent_literals_are_outside_the_theme() {
    assert!(matches!(
        theme().resolve("#1A1A1A80", true, &str::to_owned),
        Err(PaintError::NotInTheme(_))
    ));
}

const FLOWER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
  <g id="body" stroke="role:ink" fill="role:ink/40">
    <rect id="pot" x="10" y="30" width="20" height="10"/>
    <g id="part-stem">
      <path id="stalk" d="M20 30V10" fill="none"/>
      <circle id="anchor-leaf" cx="20" cy="20" r="1"/>
      <g id="part-head"><circle id="bloom" cx="20" cy="8" r="6"/></g>
    </g>
  </g>
  <rect id="label" x="12" y="32" width="16" height="6" fill="role:paper" stroke="currentColor"/>
  <rect id="badge" x="2" y="2" width="4" height="4" style="fill:role:ink/20;stroke:role:paper;stroke-width:1"/>
  <circle id="anchor-rim" cx="20" cy="30" r="1"/>
</svg>"#;

const TAG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect id="card" width="10" height="10" fill="role:ink/20" stroke="role:ink"/>
  <circle id="anchor-origin" cx="5" cy="5" r="1"/>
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
            ("sample".to_owned(), role("#1565C0")),
            ("accent".to_owned(), role("#C62828")),
        ]),
    })
    .unwrap()
}

fn registry() -> Registry {
    let mut registry = Registry::standard();
    registry.register_asset("flower", SvgAsset::parse(FLOWER).unwrap());
    registry.register_asset("tag", SvgAsset::parse(TAG).unwrap());
    registry
}

fn flower() -> InstanceSpec {
    InstanceSpec::new("flower", "flower", [100.0, 200.0])
}

fn build(registry: &Registry, theme: &Theme, instances: Vec<InstanceSpec>) -> StandardScene {
    instances
        .into_iter()
        .fold(
            SceneBuilder::new("roles", VIEW, Duration::from_secs(1), registry, theme),
            SceneBuilder::instance_spec,
        )
        .build()
        .unwrap()
        .output
}

/// The `style` of element `id`, where the page's role variables reach the paints.
fn style(scene: &StandardScene, id: &str) -> String {
    scene
        .timeline()
        .root
        .find(id)
        .unwrap_or_else(|| panic!("no element `{id}`"))
        .get("style")
        .unwrap_or_default()
        .to_owned()
}

fn tint(role: &str, hex: &str, percent: u8) -> String {
    format!(
        "color-mix(in srgb-linear, var(--svgoat-{role}, {hex}) {percent}%, var(--svgoat-paper, #FFFFFF))"
    )
}

#[test]
fn an_instance_role_turns_its_ink_and_tints_and_keeps_paper() {
    let (registry, theme) = (registry(), theme());
    let scene = build(&registry, &theme, vec![flower().role("sample")]);
    let body = style(&scene, "flower-body");
    assert!(
        body.contains("stroke:var(--svgoat-sample, #1565C0)"),
        "{body}"
    );
    assert!(
        body.contains(&format!("fill:{}", tint("sample", "#1565C0", 40))),
        "{body}"
    );
    let label = style(&scene, "flower-label");
    assert!(
        label.contains("fill:var(--svgoat-paper, #FFFFFF)"),
        "{label}"
    );
    assert!(
        label.contains("stroke:var(--svgoat-sample, #1565C0)"),
        "{label}"
    );
    assert!(!scene.timeline().root.to_string().contains("--svgoat-ink"));
    let state = &scene.entry_state().instances["flower"];
    assert_eq!(state.role.as_deref(), Some("sample"));
}

#[test]
fn a_part_role_covers_the_paints_it_inherits_and_its_nested_parts() {
    let (registry, theme) = (registry(), theme());
    let scene = build(
        &registry,
        &theme,
        vec![flower().role("sample").part_role("stem", "accent")],
    );
    let stem = style(&scene, "flower-part-stem");
    assert!(
        stem.contains("stroke:var(--svgoat-accent, #C62828)"),
        "{stem}"
    );
    assert!(
        stem.contains(&format!("fill:{}", tint("accent", "#C62828", 40))),
        "{stem}"
    );
    assert_eq!(style(&scene, "flower-bloom"), "");
    let body = style(&scene, "flower-body");
    assert!(
        body.contains("stroke:var(--svgoat-sample, #1565C0)"),
        "{body}"
    );
    let state = &scene.entry_state().instances["flower"];
    assert_eq!(
        state.part_roles,
        BTreeMap::from([("stem".to_owned(), "accent".to_owned())])
    );
}

#[test]
fn a_part_role_applies_without_an_instance_role() {
    let (registry, theme) = (registry(), theme());
    let scene = build(
        &registry,
        &theme,
        vec![flower().part_role("head", "accent")],
    );
    let head = style(&scene, "flower-part-head");
    assert!(
        head.contains("stroke:var(--svgoat-accent, #C62828)"),
        "{head}"
    );
    let body = style(&scene, "flower-body");
    assert!(body.contains("stroke:var(--svgoat-ink, #1A1A1A)"), "{body}");
}

#[test]
fn attachments_take_the_binding_where_they_ride_unless_bound_themselves() {
    let (registry, theme) = (registry(), theme());
    let scene = build(
        &registry,
        &theme,
        vec![
            flower().role("sample").part_role("stem", "accent"),
            InstanceSpec::new("leaf-tag", "tag", [0.0, 0.0]).attach("flower", "leaf"),
            InstanceSpec::new("rim-tag", "tag", [0.0, 0.0]).attach("flower", "rim"),
            InstanceSpec::new("own-tag", "tag", [0.0, 0.0])
                .attach("flower", "leaf")
                .role("ink"),
        ],
    );
    let card = |id: &str| style(&scene, &format!("{id}-card"));
    assert!(card("leaf-tag").contains("var(--svgoat-accent, #C62828)"));
    assert!(card("rim-tag").contains("var(--svgoat-sample, #1565C0)"));
    assert!(card("own-tag").contains("var(--svgoat-ink, #1A1A1A)"));
    let instances = &scene.entry_state().instances;
    assert_eq!(instances["leaf-tag"].role.as_deref(), Some("accent"));
    assert_eq!(instances["rim-tag"].role.as_deref(), Some("sample"));
}

#[test]
fn a_binding_needs_a_known_part_and_role() {
    let (registry, theme) = (registry(), theme());
    let unknown_part = SceneBuilder::new("roles", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(flower().part_role("petal", "accent"))
        .build();
    assert!(
        matches!(&unknown_part, Err(BuildError::UnknownPart { part, .. }) if part == "petal"),
        "{unknown_part:?}"
    );
    let unknown_role = SceneBuilder::new("roles", VIEW, Duration::from_secs(1), &registry, &theme)
        .instance_spec(flower().role("glow"))
        .build();
    assert!(
        matches!(
            &unknown_role,
            Err(BuildError::Paint { error: PaintError::UnknownRole(role), .. }) if role == "glow"
        ),
        "{unknown_role:?}"
    );
}

#[test]
fn a_binding_changed_at_a_join_is_a_roles_difference() {
    let (registry, theme) = (registry(), theme());
    let first = build(
        &registry,
        &theme,
        vec![
            flower().role("sample"),
            InstanceSpec::new("rim-tag", "tag", [0.0, 0.0]).attach("flower", "rim"),
        ],
    );
    let second = SceneBuilder::new("second", VIEW, Duration::from_secs(1), &registry, &theme)
        .continues(&first)
        .instance_spec(flower().role("accent"))
        .build()
        .unwrap()
        .output;
    assert_eq!(
        second.entry_state().instances["rim-tag"].role.as_deref(),
        Some("accent")
    );
    let joined = SequenceBuilder::new("joined")
        .scene(Arc::new(first))
        .scene(Arc::new(second))
        .on_mismatch(MismatchPolicy::Error)
        .build();
    let Err(BuildError::StateMismatch { differences, .. }) = joined else {
        panic!("the join passes");
    };
    let mut roles: Vec<&str> = differences
        .iter()
        .filter(|difference| difference.kind == DifferenceKind::Roles)
        .map(|difference| difference.instance.as_str())
        .collect();
    roles.sort_unstable();
    assert_eq!(roles, ["flower", "rim-tag"]);
}

#[test]
fn a_role_turns_the_ink_written_in_a_style_attribute() {
    let (registry, theme) = (registry(), theme());
    let scene = build(&registry, &theme, vec![flower().role("sample")]);
    let badge = style(&scene, "flower-badge");
    assert!(
        badge.contains(&format!("fill:{}", tint("sample", "#1565C0", 20))),
        "{badge}"
    );
    assert!(
        badge.contains("stroke:var(--svgoat-paper, #FFFFFF)"),
        "{badge}"
    );
    assert_eq!(
        scene
            .timeline()
            .root
            .find("flower-badge")
            .unwrap()
            .get("stroke-width"),
        Some("1")
    );
}
