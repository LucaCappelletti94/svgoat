# svgoat

[![CI](https://github.com/LucaCappelletti94/svgoat/actions/workflows/ci.yml/badge.svg)](https://github.com/LucaCappelletti94/svgoat/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/LucaCappelletti94/svgoat/graph/badge.svg)](https://codecov.io/gh/LucaCappelletti94/svgoat)
[![Gallery](https://img.shields.io/badge/gallery-GitHub%20Pages-blue)](https://lucacappelletti94.github.io/svgoat/)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](https://github.com/LucaCappelletti94/svgoat/blob/main/LICENSE)

A generic SVG compositing engine. Assets (SVG files with named parts, states and anchors) and scene descriptions go in, standalone SVGs animated with CSS `@keyframes` come out. The crate knows no domain: applications bring their own assets, animations, scenes and theme, and do their own storage.

```rust
use std::time::Duration;
use svgoat::theme::{Role, ThemeSpec};
use svgoat::{InstanceSpec, Params, Rect, Registry, RenderCtx, Scene, SceneBuilder, SvgAsset, Theme};

let jar = SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60">
  <g id="part-liquid"><rect x="4" y="30" width="32" height="28" fill="slot:content"/></g>
  <rect x="4" y="12" width="32" height="46" fill="none" stroke="role:ink" stroke-width="2"/>
</svg>"#)?;
let mut registry = Registry::standard();
registry.register_asset("jar", jar);

let role = |hex: &str| Role { color: hex.parse().unwrap(), pattern: None };
let theme = Theme::new(ThemeSpec {
    min_delta_e: 10.0,
    roles: [("ink", "#1A1A1A"), ("paper", "#FFFFFF"), ("fluid", "#56B4E9")]
        .into_iter()
        .map(|(name, hex)| (name.to_owned(), role(hex)))
        .collect(),
})?;

let built = SceneBuilder::new("s1", Rect::new(0.0, 0.0, 400.0, 300.0), Duration::from_secs(3), &registry, &theme)
    .caption("S1", "The jar moves right")
    .instance_spec(InstanceSpec::scene("jar", "jar", [100.0, 250.0]).slot("content", "fluid"))
    .step("move", &["jar"], 0.5, 2.5, Params::new().with("to", [300.0, 250.0]))
    .build()?;
assert!(built.diagnostics.is_empty());
assert_eq!(built.output.exit_state().instances["jar"].x, 300.0);
let svg = built.output.render(&RenderCtx::default());
assert!(svg.as_str().contains("@keyframes"));
# Ok::<(), Box<dyn std::error::Error>>(())
```

- **Assets** follow an id convention: `part-NAME` groups animate on their own, `state-NAME` groups are exclusive states, `read-NAME` groups hold what the viewer must read and warn when another drawing covers them, `anchor-NAME` markers name points, and a container marks the shape its contents show through with `inside` and the group drawn over them with `front`. Colours are theme roles (`role:ink`, `role:ink/40`) or per-instance slots (`slot:content`), and any other colour fails the build.
- **Animations** implement [`Animation`] and are looked up by name in a [`Registry`], which starts with a standard library of generic motions, indicators and assets.
- **Liquids** drawn in a container's `liquid` part, inside a clip shaped like the container's inside, answer how the container moves, jolts and turns. The surface swings and bends at the pace the width and depth set, keeps the amount of liquid and lies level in a turned container, and [`liquid::Liquid`] tunes it per instance. Bodies lying in it are lifted by the area they take under its surface and slowed by its drag, and they raise and stir it. A liquid that carries solids, as [`liquid::Carried`] states each, settles them into a pellet under a clear layer as fast as the pull of gravity and the container's motion drives each, the fastest packed lowest, and a `spin` whose `axis` is `upright` adds the outward pull of a rotor drawn in section. Liquid over the lip of an open `mouth` falls as a stream into the mouth it lands in unless a drawing, part or shown state marked `data-closure` sits on it. A tool, an instance with an `anchor-tip`, takes liquid up in a `draw` step at its `anchor-intake`, else its tip, and lets it fall from the tip in an `expel` step, moving a `bulb` or `plunger` part. A liquid outside such a clip rides its container unchanged, and Safari, which does not animate the CSS `d` property, shows the surface still.
- **Bodies** move by themselves in an instance that states [`Mechanics`]. Each part is a rigid body with the mass of what it paints, hung on its pivot, and a part that draws a `spine-NAME` path bends along it as a beam of the drawn width, its outline reshaped as it bends. A part without a spine is welded to the body it is drawn in unless [`Mechanics::hinge`] hangs it on a joint of its own. A body is what its drawing shows in its state, and a `set-state` step gives it the mass and outline of the new state while it moves on. The drawn pose is the balance under gravity, joints bent past their yield strain keep the new set and stiffen by the hardening of their material, so a bent spine keeps a smooth curve, a `release` step cuts a part free or drops the whole instance, a `wind` step pushes on what is drawn, and bodies of different instances meet at their painted outlines and part at the share of their speed their `restitution` keeps. A `pull` step draws the `anchor-NAME` its `point` names `to` a place or `by` an offset, rigidly or on a spring of `ring` swings a second and `damping`, and lets go at its end unless a pull of the same point starts then and carries on from its place. A body stating a [`Fracture`] cracks into pieces under a blow whose energy pays for the cracks, or under a `fragment` step, each piece an instance named after it (`chip-1`, `jar-lid-2`) that breaks again down to the smallest size. A fracture that `grinds_into` a mass of [`Grains`] turns a piece too small to halve into as many of its grains as paint it, under a blow that pays for the cracks between them.
- **Grains** heap, flow and give way as one instance whose asset draws one grain and which states [`Grains`], loose or `inside` a container that states [`Mechanics`]. The mass may state [`Mechanics`] of its own grains. Each grain keeps the size of the state its mass starts in. Grains under 2 scene units in radius lying in their container are drawn as one powder clipped to its inside, and an `add-grains` step adds `count` grains around the point `at`. A solid a liquid carries whose [`liquid::Uptake`] names the mass takes up the grains the liquid covers while it is stirred, tinting it by its [`liquid::Extract`].
- **Lights** are directions or points a scene lists in [`SceneSpec::lights`], or `anchor-light` markers a drawing carries, shining while their state shows. A drawing marks its shine with a `shine` or `shine-NAME` element and its shaded side with `shade`, and each slides along the outline of its body to face the lights however the body turns, mirrors, bends or pours. A `light` step moves or dims a light, and a join between scenes whose lights differ fades.
- **Scenes** declare their entry and exit states. An instance states a [`depth`](InstanceSpec::depth) to answer the camera by a share, far ones passing slowly and near ones fast. [`SequenceBuilder`] chains scenes, inserting a fade and a warning where one scene's last frame differs from the next one's first.
- **Casts** let one scene play with other drawings. An instance is a [`Placeholder`] that a [`Cast`] fills, a [`Redraw`] of the scene's own standing for placeholders, or a scene drawing. A [`Fit`] scales a fill to its room, and an [`AnchorPoint`] places or moves an instance to an anchor of another, wherever the drawing has it. A scene reads the colour a drawing states for its powder with `data-paints="powder:bark"` as `paint:KEY/powder`, and how it breaks from the [`Material`] its `data-material` names. [`SceneSpec::needs`] lists what a fill must offer, and a build whose fills lack any of it fails naming all of it.
- **Themes** run a colour-blind check (CIEDE2000 under simulated protanopia, deuteranopia and tritanopia) when built. An inlined SVG takes its role colours from the page's `--svgoat-ROLE` CSS variables, falling back to the theme's, and every id, class and keyframe it carries starts with `RenderCtx::prefix` and the scene id. A render names every element its timeline animates (instances, moving parts, states, overlays, the camera) with that prefix and the track's key, and drops every other id unless something in the file points to it.

The `svgoat` command line tool (`cli/`) compiles a project of scene files into scenes, playlists, storyboards and `manifest.json`, checks that joined scenes meet pixel for pixel, and writes PNG frames (`cargo run --release -p svgoat-cli -- build examples/project/project.toml out`). The WebAssembly player (`player/`) plays playlists with controls, and the gallery generator builds the [engine gallery](https://lucacappelletti94.github.io/svgoat/).
