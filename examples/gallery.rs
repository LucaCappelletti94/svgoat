//! Generates a gallery from the standard registry.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};
use svgoat::{
    Animation, Built, InstanceSpec, ParamKind, ParamValue, Params, Rect, Registry, Scene,
    SceneBuilder, SequenceBuilder, StandardScene, Theme, ThemeSpec,
    gallery::{Gallery, GalleryConfig},
    theme::Role,
};

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Build(#[from] svgoat::BuildError),
    #[error(transparent)]
    Theme(#[from] svgoat::theme::ThemeError),
    #[error(transparent)]
    Color(#[from] svgoat::color::ParseColorError),
    #[error(transparent)]
    Paint(#[from] svgoat::theme::PaintError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Asset(#[from] svgoat::asset::AssetError),
}

const VIEW: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

/// Asset shown by an animation's demonstration where the first compatible asset reads poorly.
const DEMO_ASSETS: &[(&str, &str)] = &[
    ("cap-off", "screw-cap"),
    ("cap-on", "screw-cap"),
    ("cold", "tube"),
    ("cross-fade", "tube"),
    ("done", "tube"),
    ("draw-on", "dial"),
    ("drying", "tube"),
    ("fade", "tube"),
    ("hazard", "bottle"),
    ("hot", "beaker"),
    ("move", "tube"),
    ("pulse", "tube"),
    ("scan", "tube"),
    ("set-state", "tube"),
    ("shake", "vial"),
    ("shaking", "vial"),
    ("snap", "phone"),
    ("spin", "rotor"),
    ("spinning", "rotor"),
    ("timer", "beaker"),
    ("vacuum", "box"),
];

/// Container an animation's demonstration attaches its first target to, at the named anchor.
const DEMO_HOSTS: &[(&str, &str, &str)] =
    &[("cap-off", "tube", "mouth"), ("cap-on", "tube", "mouth")];

/// Scale fitting `asset` in a demonstration slot.
fn demo_scale(asset: &dyn svgoat::Asset) -> f64 {
    let bounds = asset.info().view_box;
    (110.0 / bounds.width).min(160.0 / bounds.height).min(2.0)
}

/// Demonstration of an animation whose targets stand in a relation the generic layout cannot
/// place, `None` for every other animation.
fn arranged(
    name: &str,
    registry: &Registry,
    theme: &Theme,
) -> Option<Result<Built<StandardScene>, Error>> {
    let builder = SceneBuilder::new(
        format!("demo-{name}"),
        VIEW,
        Duration::from_secs(3),
        registry,
        theme,
    );
    let filled = |id: &str, asset: &str, at: [f64; 2]| {
        registry
            .asset(asset)
            .into_iter()
            .flat_map(|asset| &asset.info().slots)
            .fold(InstanceSpec::new(id, asset, at), |instance, slot| {
                instance.slot(slot, "fluid")
            })
    };
    let (builder, targets, params): (_, &[&str], _) = match name {
        "drop-in" => (
            builder
                .instance_spec(filled("beaker", "beaker", [200.0, 280.0]).scale(2.0))
                .instance_spec(filled("vial", "vial", [0.0, -80.0]).inside("beaker")),
            &["vial", "beaker"],
            Params::new().with("fall", 80.0),
        ),
        "seat" => {
            let (at, scale) = ([200.0, 285.0], 1.5);
            let tube = registry.asset("tube")?.info();
            let mouth = tube.anchors.get("mouth")?;
            (
                builder
                    .instance_spec(filled("tube", "tube", at).scale(scale))
                    .instance_spec(
                        InstanceSpec::new(
                            "cap",
                            "screw-cap",
                            [
                                at[0] + scale * (mouth.x - tube.origin.x),
                                at[1] + scale * (mouth.y - tube.origin.y),
                            ],
                        )
                        .scale(scale),
                    ),
                &["cap", "tube"],
                Params::new()
                    .with("from", [110.0, -100.0])
                    .with("hover", [8.0, -30.0])
                    .with("turn", -14.0),
            )
        }
        "read-code" => {
            let corners = [
                ("north-west", [148.0, 98.0]),
                ("north-east", [252.0, 98.0]),
                ("south-east", [252.0, 202.0]),
                ("south-west", [148.0, 202.0]),
            ];
            let builder = corners.iter().fold(
                builder
                    .instance_spec(InstanceSpec::new("code", "qr-label", [200.0, 150.0]).scale(5.0))
                    .instance_spec(
                        InstanceSpec::new("line", "scan-line", [200.0, 112.0]).scale(2.5),
                    ),
                |builder, (id, at)| {
                    builder.instance_spec(InstanceSpec::new(*id, "scan-bracket", *at).scale(2.0))
                },
            );
            (
                builder,
                &[
                    "line",
                    "north-west",
                    "north-east",
                    "south-east",
                    "south-west",
                ],
                Params::new().with("travel", 76.0),
            )
        }
        _ => return None,
    };
    Some(
        builder
            .step(name, targets, 0.3, 2.7, params)
            .build()
            .map_err(Error::from),
    )
}

fn demo(
    name: &str,
    animation: &dyn Animation,
    registry: &Registry,
    theme: &Theme,
) -> Result<Option<Built<StandardScene>>, Error> {
    if let Some(built) = arranged(name, registry, theme) {
        return built.map(Some);
    }
    let specifications = animation.params();
    let mut params = Params::new();
    for parameter in &specifications {
        if let Some(value) = &parameter.default {
            params = params.with(parameter.name, value.clone());
        } else if parameter.kind == ParamKind::Point {
            params = params.with(
                parameter.name,
                if parameter.name == "by" {
                    [70.0, -20.0]
                } else {
                    [290.0, 230.0]
                },
            );
        }
    }
    let requirements = animation.requirements(&params);
    let mut builder = SceneBuilder::new(
        format!("demo-{name}"),
        VIEW,
        Duration::from_secs(3),
        registry,
        theme,
    );
    let mut targets = Vec::new();
    let target_count = requirements.required();
    let count = f64::from(u32::try_from(target_count).unwrap_or(u32::MAX));
    for (index, requirement) in requirements.targets.iter().take(target_count).enumerate() {
        let required = |name: &str| {
            specifications.iter().any(|parameter| {
                parameter.kind == ParamKind::Text
                    && parameter.default.is_none()
                    && parameter.name == name
            })
        };
        let (needs_state, needs_part) = (required("to"), required("part"));
        let compatible = |asset: &dyn svgoat::Asset| {
            requirement
                .parts
                .iter()
                .all(|part| asset.info().part(part).is_some())
                && requirement
                    .anchors
                    .iter()
                    .all(|anchor| asset.info().anchors.contains_key(anchor))
                && (!needs_state || asset.info().states.len() > 1)
                && (!needs_part || !asset.info().parts.is_empty())
        };
        let preferred = DEMO_ASSETS
            .iter()
            .filter(|(animation, _)| index == 0 && *animation == name)
            .find_map(|(_, asset_name)| {
                registry
                    .asset(asset_name)
                    .filter(|asset| compatible(*asset))
                    .map(|asset| (*asset_name, asset))
            });
        let Some((asset_name, asset)) =
            preferred.or_else(|| registry.assets().find(|(_, asset)| compatible(*asset)))
        else {
            return Ok(None);
        };
        let identifier = format!("target-{index}");
        let horizontal =
            400.0 * (f64::from(u32::try_from(index).unwrap_or(u32::MAX)) + 1.0) / (count + 1.0);
        let host = DEMO_HOSTS
            .iter()
            .find(|(animation, _, _)| index == 0 && *animation == name);
        let mut instance = if let Some((_, host, anchor)) = host
            && let Some(host_asset) = registry.asset(host)
        {
            builder = builder.instance_spec(
                InstanceSpec::new("host", *host, [horizontal, 235.0]).scale(demo_scale(host_asset)),
            );
            InstanceSpec::new(&identifier, asset_name, [0.0, 0.0]).attach("host", *anchor)
        } else {
            InstanceSpec::new(&identifier, asset_name, [horizontal, 235.0]).scale(demo_scale(asset))
        };
        for slot in &asset.info().slots {
            instance = instance.slot(slot, "fluid");
        }
        if needs_state && let Some(state) = asset.info().states.last() {
            params = params.with("to", ParamValue::Text(state.clone()));
        }
        if needs_part && let Some(part) = asset.info().parts.first() {
            params = params.with("part", ParamValue::Text(part.name.clone()));
        }
        builder = builder.instance_spec(instance);
        targets.push(identifier);
    }
    let target_refs: Vec<&str> = targets.iter().map(String::as_str).collect();
    Ok(Some(
        builder.step(name, &target_refs, 0.3, 2.7, params).build()?,
    ))
}

fn main() -> Result<(), Error> {
    let output = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("site"), PathBuf::from);
    let roles = [
        ("ink", "#1A1A1A"),
        ("paper", "#FFFFFF"),
        ("fluid", "#56B4E9"),
        ("accent", "#CC79A7"),
        ("secondary", "#009E73"),
    ]
    .into_iter()
    .map(|(name, color)| {
        Ok((
            name.to_owned(),
            Role {
                color: color.parse()?,
                pattern: None,
            },
        ))
    })
    .collect::<Result<BTreeMap<_, _>, Error>>()?;
    let theme = Theme::new(ThemeSpec {
        min_delta_e: 10.0,
        roles,
    })?;
    let registry = Registry::standard();
    let mut gallery = Gallery::new(GalleryConfig {
        title: String::from("svgoat gallery"),
        issue_url: Some(String::from(
            "https://github.com/LucaCappelletti94/svgoat/issues/new",
        )),
        issue_template: Some(String::from("improvement.yml")),
        player_url: Some(String::from("player/")),
    });
    for (name, asset) in registry.assets() {
        gallery.asset(asset, name, &theme)?;
    }
    for (name, animation) in registry.animations() {
        match demo(name, animation, &registry, &theme)? {
            Some(built) => gallery.animation(name, animation, &built.output, &built.diagnostics),
            None => eprintln!("Skipping {name}, no compatible registered asset"),
        }
    }
    {
        let mut synthetic = Registry::empty();
        synthetic.register_asset("block", svgoat::SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"><rect x="2" y="2" width="76" height="76" rx="8" fill="slot:body" stroke="role:ink" stroke-width="2"/></svg>"#)?);
        let make_scene = |identifier: &str, horizontal: f64| {
            let instance =
                InstanceSpec::new("subject", "block", [horizontal, 220.0]).slot("body", "fluid");
            SceneBuilder::new(identifier, VIEW, Duration::from_secs(2), &synthetic, &theme)
                .instance_spec(instance)
                .build()
        };
        let first = make_scene("first", 150.0)?;
        let joined = make_scene("joined", 150.0)?;
        let mismatch = make_scene("mismatch", 280.0)?;
        for built in [&first, &joined, &mismatch] {
            gallery.scene(&built.output, &built.diagnostics);
        }
        let first: Arc<dyn Scene> = Arc::new(first.output);
        let joined: Arc<dyn Scene> = Arc::new(joined.output);
        let mismatch: Arc<dyn Scene> = Arc::new(mismatch.output);
        let clean = SequenceBuilder::new("clean-join")
            .scene(Arc::clone(&first))
            .scene(joined)
            .build()?;
        let faded = SequenceBuilder::new("fade-join")
            .scene(first)
            .scene(mismatch)
            .build()?;
        gallery.playlist(&clean.output, &clean.diagnostics)?;
        gallery.playlist(&faded.output, &faded.diagnostics)?;
    }
    std::fs::create_dir_all(&output)?;
    for file in gallery.build().files {
        std::fs::write(output.join(file.path), file.contents)?;
    }
    Ok(())
}
