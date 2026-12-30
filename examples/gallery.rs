//! Generates a gallery from the standard registry.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};
use svgoat::{
    Animation, Built, InstanceSpec, ParamKind, ParamSpec, ParamValue, Params, Rect, Registry,
    Scene, SceneBuilder, SequenceBuilder, StandardScene, Theme, ThemeSpec,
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

/// Brackets of the arranged demonstrations, each a `scan-bracket` at its corner of a viewfinder.
const CORNERS: [(&str, [f64; 2]); 4] = [
    ("north-west", [148.0, 98.0]),
    ("north-east", [252.0, 98.0]),
    ("south-east", [252.0, 202.0]),
    ("south-west", [148.0, 202.0]),
];
const BRACKETS: [&str; 4] = ["north-west", "north-east", "south-east", "south-west"];

/// Span of the demonstrated step in most arranged demonstrations.
const WHOLE: (f64, f64) = (0.3, 2.7);

/// Scene of an arranged demonstration, the targets and parameters of its demonstrated step, and
/// the span of the step.
type Arrangement<'a> = (
    SceneBuilder<'a>,
    &'static [&'static str],
    Params,
    (f64, f64),
);

/// Scale fitting `asset` in a demonstration slot.
fn demo_scale(asset: &dyn svgoat::Asset) -> f64 {
    let bounds = asset.info().view_box;
    libm::fminimum_num(
        libm::fminimum_num(110.0 / bounds.width, 160.0 / bounds.height),
        2.0,
    )
}

/// `asset` at `at` as `id`, every colour slot filled.
fn filled(registry: &Registry, id: &str, asset: &str, at: [f64; 2]) -> InstanceSpec {
    registry
        .asset(asset)
        .into_iter()
        .flat_map(|asset| &asset.info().slots)
        .fold(InstanceSpec::scene(id, asset, at), |instance, slot| {
            instance.slot(slot, "fluid")
        })
}

/// Adds the brackets of [`CORNERS`], which enter and leave the frame when `roaming`.
fn bracketed(builder: SceneBuilder<'_>, roaming: bool) -> SceneBuilder<'_> {
    CORNERS.iter().fold(builder, |builder, (id, at)| {
        let bracket = InstanceSpec::scene(*id, "scan-bracket", *at).scale(2.0);
        builder.instance_spec(if roaming {
            bracket.enters().exits()
        } else {
            bracket
        })
    })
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
    let (builder, targets, params, span): Arrangement<'_> = match name {
        "drop-in" => (
            builder
                .instance_spec(filled(registry, "beaker", "beaker", [200.0, 280.0]).scale(2.0))
                .instance_spec(filled(registry, "vial", "vial", [0.0, -80.0]).inside("beaker")),
            &["vial", "beaker"],
            Params::new().with("fall", 80.0),
            WHOLE,
        ),
        "seat" => {
            let (at, scale) = ([200.0, 285.0], 1.5);
            let tube = registry.asset("tube")?.info();
            let mouth = tube.anchors.get("mouth")?;
            (
                builder
                    .instance_spec(filled(registry, "tube", "tube", at).scale(scale))
                    .instance_spec(
                        InstanceSpec::scene(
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
                WHOLE,
            )
        }
        "read-code" => (
            bracketed(
                builder
                    .instance_spec(
                        InstanceSpec::scene("code", "qr-label", [200.0, 150.0]).scale(5.0),
                    )
                    .instance_spec(
                        InstanceSpec::scene("line", "scan-line", [200.0, 112.0]).scale(2.5),
                    ),
                false,
            ),
            &[
                "line",
                "north-west",
                "north-east",
                "south-east",
                "south-west",
            ],
            Params::new().with("travel", 76.0),
            WHOLE,
        ),
        "connect" => (
            builder
                .instance_spec(filled(registry, "source", "tube", [100.0, 250.0]))
                .instance_spec(InstanceSpec::scene("bend", "glint", [200.0, 70.0]))
                .instance_spec(filled(registry, "sink", "tube", [300.0, 250.0]))
                .step(
                    "tween",
                    &["sink"],
                    0.9,
                    2.1,
                    Params::new().with("translate", [-40.0, -60.0]),
                ),
            &["source", "bend", "sink"],
            Params::new()
                .with("anchor-1", "mouth")
                .with("anchor-3", "mouth")
                .with("width", 3.0),
            WHOLE,
        ),
        "wet" | "fold" | "wipe" | "toss" | "twinkle" => cleaning(name, builder, registry)?,
        "slice" => cutting(builder),
        _ => photographic(name, builder, registry)?,
    };
    Some(
        builder
            .step(name, targets, span.0, span.1, params)
            .build()
            .map_err(Error::from),
    )
}

/// Arrangement of a motion that wets, folds, wipes or throws a tissue or twinkles glints, `None`
/// for every other animation.
fn cleaning<'a>(
    name: &str,
    builder: SceneBuilder<'a>,
    registry: &Registry,
) -> Option<Arrangement<'a>> {
    Some(match name {
        "wet" => (
            builder
                .instance_spec(InstanceSpec::scene("tissue", "tissue", [200.0, 250.0]).scale(2.0))
                .instance_spec(
                    filled(registry, "bottle", "bottle", [222.0, 120.0])
                        .enters()
                        .exits(),
                )
                .instance_spec(InstanceSpec::scene("drop-0", "drop", [186.0, 50.0]).scale(1.5))
                .instance_spec(InstanceSpec::scene("drop-1", "drop", [186.0, 50.0]).scale(1.5)),
            &["bottle", "tissue", "drop-0", "drop-1"],
            Params::new()
                .with("from", [140.0, -140.0])
                .with("tilt", -45.0)
                .with("fall", 108.0),
            WHOLE,
        ),
        "fold" => (
            builder
                .instance_spec(InstanceSpec::scene("tissue", "tissue", [200.0, 230.0]).scale(3.0)),
            &["tissue"],
            Params::new().with("part", "flap"),
            (0.6, 1.4),
        ),
        "wipe" => (
            builder
                .instance_spec(InstanceSpec::scene("box", "box", [200.0, 280.0]).scale(1.5))
                .instance_spec(InstanceSpec::scene("tissue", "tissue", [250.0, 200.0]).scale(1.2)),
            &["tissue", "box"],
            Params::new().with("stroke", [-100.0, 0.0]),
            WHOLE,
        ),
        "toss" => (
            builder.instance_spec(
                InstanceSpec::scene("tissue", "tissue", [140.0, 200.0])
                    .scale(2.0)
                    .exits(),
            ),
            &["tissue"],
            Params::new()
                .with("back", [8.0, -16.0])
                .with("cock", -10.0)
                .with("to", [180.0, 220.0])
                .with("turn", 160.0),
            (0.6, 1.6),
        ),
        "twinkle" => (
            builder
                .instance_spec(filled(registry, "vial", "vial", [200.0, 260.0]).scale(1.5))
                .instance_spec(InstanceSpec::scene("glint-0", "glint", [150.0, 120.0]).scale(3.0))
                .instance_spec(InstanceSpec::scene("glint-1", "glint", [250.0, 100.0]).scale(2.0))
                .instance_spec(InstanceSpec::scene("glint-2", "glint", [265.0, 190.0]).scale(1.5)),
            &["glint-0", "glint-1", "glint-2"],
            Params::new(),
            WHOLE,
        ),
        _ => return None,
    })
}

/// Arrangement of `slice`, a blade cutting through tissue.
fn cutting(builder: SceneBuilder<'_>) -> Arrangement<'_> {
    (
        builder
            .instance_spec(InstanceSpec::scene("tissue", "tissue", [150.0, 260.0]).scale(2.0))
            .instance_spec(InstanceSpec::scene("scalpel", "scalpel", [260.0, 60.0]).scale(1.5)),
        &["scalpel"],
        Params::new()
            .with("reach", [-70.0, 130.0])
            .with("lean", -12.0)
            .with("press", [-4.0, 8.0])
            .with("dig", 6.0)
            .with("draw", [-80.0, 4.0])
            .with("lift", [30.0, -50.0])
            .with("roll", -4.0),
        WHOLE,
    )
}

/// Arrangement of a motion that photographs a subject or poses a part, `None` for every other
/// animation.
fn photographic<'a>(
    name: &str,
    builder: SceneBuilder<'a>,
    registry: &Registry,
) -> Option<Arrangement<'a>> {
    let framed = |builder: SceneBuilder<'a>, roaming: bool| {
        bracketed(
            builder.instance_spec(filled(registry, "tube", "tube", [200.0, 200.0])),
            roaming,
        )
    };
    let dial = |builder: SceneBuilder<'a>, id: &str, across: f64| {
        builder.instance_spec(InstanceSpec::scene(id, "dial", [across, 150.0]).scale(3.0))
    };
    Some(match name {
        "frame" => (
            framed(builder, true),
            &BRACKETS,
            Params::new().with("margin", 20.0),
            WHOLE,
        ),
        "focus" => (framed(builder, false), &BRACKETS, Params::new(), WHOLE),
        "shutter" => (
            framed(builder, false)
                .instance_spec(InstanceSpec::scene("glint", "glint", [234.0, 116.0]).scale(2.0))
                .step("focus", &BRACKETS, 0.1, 2.9, Params::new()),
            &[
                "glint",
                "north-west",
                "north-east",
                "south-east",
                "south-west",
            ],
            Params::new(),
            (0.8, 1.9),
        ),
        "print" => (
            builder.instance_spec(
                InstanceSpec::scene("card", "photo-card", [250.0, 200.0]).scale(2.0),
            ),
            &["card"],
            Params::new().with("from", [-110.0, -120.0]),
            WHOLE,
        ),
        "copy-pose" => (
            dial(dial(builder, "subject", 130.0), "copy", 270.0).step(
                "tween",
                &["subject"],
                0.0,
                0.6,
                Params::new().with("part", "needle").with("rotate", 70.0),
            ),
            &["copy", "subject"],
            Params::new(),
            WHOLE,
        ),
        "nod" => (
            dial(builder, "subject", 200.0),
            &["subject"],
            Params::new().with("part", "needle").with("dip", -50.0),
            WHOLE,
        ),
        _ => return None,
    })
}

/// Value a demo gives `parameter` when it takes two numbers.
fn demo_pair(parameter: &ParamSpec) -> Option<[f64; 2]> {
    match parameter.kind {
        ParamKind::Place | ParamKind::Offset | ParamKind::Pair => Some(if parameter.name == "by" {
            [70.0, -20.0]
        } else {
            [290.0, 230.0]
        }),
        _ => None,
    }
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
        } else if let Some(pair) = demo_pair(parameter) {
            params = params.with(parameter.name, pair);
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
                InstanceSpec::scene("host", *host, [horizontal, 235.0])
                    .scale(demo_scale(host_asset)),
            );
            InstanceSpec::scene(&identifier, asset_name, [0.0, 0.0]).attach("host", *anchor)
        } else {
            InstanceSpec::scene(&identifier, asset_name, [horizontal, 235.0])
                .scale(demo_scale(asset))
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

/// A plant on its foot whose cluster of berries, rocked by a gust, is cut free and falls into a
/// dish held on a spring.
fn plant_cut(theme: &Theme) -> Result<Built<StandardScene>, Error> {
    let mut registry = Registry::empty();
    registry.register_asset(
        "plant",
        svgoat::SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 300">
<circle id="anchor-origin" cx="160" cy="280" r="1"/>
<circle id="anchor-pivot-leaf" cx="160" cy="215" r="1"/>
<circle id="anchor-pivot-berries" cx="250" cy="150" r="1"/>
<g id="part-stem"><path d="M156 280L156 110L164 110L164 280Z" fill="role:secondary"/>
<path id="spine-stem" d="M160 280L160 110" fill="none"/>
<g id="part-leaf"><path d="M160 215Q130 190 100 200Q130 222 160 215Z" fill="role:secondary"/></g>
<g id="part-branch"><path d="M160 167L250 147L250 153L160 173Z" fill="role:secondary"/>
<path id="spine-branch" d="M160 170L250 150" fill="none"/>
<g id="part-berries"><path d="M249 150L251 150L251 168L249 168Z" fill="role:ink"/>
<circle cx="244" cy="174" r="8" fill="role:accent"/><circle cx="257" cy="175" r="8" fill="role:accent"/>
<circle cx="250" cy="187" r="8" fill="role:accent"/></g></g></g>
</svg>"#,
        )?,
    );
    registry.register_asset(
        "dish",
        svgoat::SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 30">
<circle id="anchor-origin" cx="50" cy="20" r="1"/>
<rect x="0" y="22" width="100" height="6" fill="role:ink"/>
<rect x="0" y="4" width="5" height="24" fill="role:ink"/><rect x="95" y="4" width="5" height="24" fill="role:ink"/>
</svg>"#,
        )?,
    );
    let scene = SceneBuilder::new("plant-cut", VIEW, Duration::from_secs(4), &registry, theme)
        .instance_spec(
            InstanceSpec::scene("plant", "plant", [160.0, 280.0]).mechanics(
                svgoat::Mechanics::default()
                    .damping(0.15)
                    .hinge("leaf", svgoat::Hinge::new(2.0))
                    .hinge("berries", svgoat::Hinge::new(1.5)),
            ),
        )
        .instance_spec(
            InstanceSpec::scene("dish", "dish", [250.0, 270.0])
                .mechanics(svgoat::Mechanics::default().hold(svgoat::Hold::new(5.0, 0.3))),
        )
        .step(
            "wind",
            &["plant"],
            0.3,
            1.3,
            Params::new().with("strength", 1500.0),
        )
        .step(
            "release",
            &["plant"],
            1.8,
            1.8,
            Params::new().with("part", "berries").with("as", "cluster"),
        )
        .build()?;
    Ok(scene)
}

/// A beaker holding 800 grains of powder tipped until they flow and set back.
fn powder_tip(theme: &Theme) -> Result<Built<StandardScene>, Error> {
    let mut registry = Registry::standard();
    registry.register_asset(
        "powder",
        svgoat::SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40">
<circle id="anchor-origin" cx="20" cy="20" r="1"/>
<circle cx="20" cy="20" r="0.5" fill="role:accent"/>
</svg>"#,
        )?,
    );
    let scene = SceneBuilder::new("powder-tip", VIEW, Duration::from_secs(4), &registry, theme)
        .instance_spec(
            InstanceSpec::scene("beaker", "beaker", [200.0, 280.0])
                .scale(2.0)
                .slot("liquid", "paper")
                .mechanics(svgoat::Mechanics::default()),
        )
        .instance_spec(
            InstanceSpec::scene("powder", "powder", [0.0, 0.0])
                .grains(svgoat::Grains::new(800))
                .inside("beaker")
                .mechanics(svgoat::Mechanics::default()),
        )
        .step(
            "tween",
            &["beaker"],
            0.5,
            1.5,
            Params::new().with("rotate", 50.0),
        )
        .step(
            "tween",
            &["beaker"],
            2.0,
            3.0,
            Params::new().with("rotate", -50.0),
        )
        .build()?;
    Ok(scene)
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
                InstanceSpec::scene("subject", "block", [horizontal, 220.0]).slot("body", "fluid");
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
    let cut = plant_cut(&theme)?;
    gallery.scene(&cut.output, &cut.diagnostics);
    let powder = powder_tip(&theme)?;
    gallery.scene(&powder.output, &powder.diagnostics);
    std::fs::create_dir_all(&output)?;
    for file in gallery.build().files {
        std::fs::write(output.join(file.path), file.contents)?;
    }
    Ok(())
}
