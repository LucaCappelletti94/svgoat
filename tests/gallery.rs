//! Gallery content and navigation contracts.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use svgoat::{
    Diagnostic, DiagnosticCode, Point, Rect, Registry, Scene, SceneState, SequenceBuilder,
    Severity, SvgAsset, Theme, ThemeSpec,
    gallery::{Gallery, GalleryConfig, Site},
    state::{InstanceState, OverlayState, PartState},
    theme::{PaintError, Pattern, Role},
    timeline::{Timeline, Track},
    xml::Element,
};

/// Supplies distinct paper, ink and patterned accent paints.
fn theme() -> Theme {
    Theme::new(ThemeSpec {
        min_delta_e: 0.0,
        roles: BTreeMap::from([
            (
                "ink".into(),
                Role {
                    color: "#000000".parse().unwrap(),
                    pattern: None,
                },
            ),
            (
                "paper".into(),
                Role {
                    color: "#FFFFFF".parse().unwrap(),
                    pattern: None,
                },
            ),
            (
                "accent".into(),
                Role {
                    color: "#FF0000".parse().unwrap(),
                    pattern: Some(Pattern::Dots),
                },
            ),
        ]),
    })
    .unwrap()
}

/// Configures a gallery without external destinations.
fn config() -> GalleryConfig {
    GalleryConfig {
        title: "Equipment <&\"'>".into(),
        issue_url: None,
        issue_template: None,
        player_url: None,
    }
}

/// Finds the generated landing page.
fn page(site: &Site) -> &str {
    std::str::from_utf8(
        &site
            .files
            .iter()
            .find(|file| file.path == "index.html")
            .unwrap()
            .contents,
    )
    .unwrap()
}

#[test]
fn asset_cards_list_features_and_render_each_state_with_isolated_paints() {
    let asset = SvgAsset::parse(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 20 40 60">
        <defs><clipPath id="inner"><rect width="20" height="30"/></clipPath></defs>
        <g id="part-body" clip-path="url(#inner)"><rect width="20" height="30" fill="slot:fluid"/></g>
        <g id="state-open&amp;&quot;&apos;&lt;&gt;"><circle r="4" fill="role:accent"/></g>
        <g id="state-closed"><rect width="10" height="10" style=" fill:role:ink;stroke:none;opacity:0.5; "/></g>
        <circle id="anchor-tip" cx="20" cy="30" r="1"/>
    </svg>"#).unwrap();
    let mut gallery = Gallery::new(config());
    gallery.asset(&asset, "vial <&\"'>", &theme()).unwrap();
    gallery.asset(&asset, "second vial", &theme()).unwrap();
    let site = gallery.build();
    let html = page(&site);
    for expected in [
        "<title>Equipment &lt;&amp;&quot;&#39;&gt;</title>",
        "<h1>Equipment &lt;&amp;&quot;&#39;&gt;</h1>",
        "<h3>vial &lt;&amp;&quot;&#39;&gt;</h3>",
        "<h3>second vial</h3>",
        "<dt>Parts</dt><dd>body</dd>",
        "<dt>States</dt><dd>open&amp;&quot;&#39;&lt;&gt;, closed</dd>",
        "<dt>Anchors</dt><dd>tip</dd>",
        "<dt>Slots</dt><dd>fluid</dd>",
        "<figcaption>open&amp;&quot;&#39;&lt;&gt;</figcaption>",
        "<figcaption>closed</figcaption>",
        "viewBox=\"6 16 48 68\"",
        "fill=\"#FFFFFF\"",
        "fill=\"#E1E1E1\"",
        "style=\"fill:#000000;fill:var(--svgoat-ink, #000000);stroke:none;opacity:0.5\"",
    ] {
        assert!(html.contains(expected), "{expected}");
    }
    for prefix in ["asset0-0-", "asset0-1-", "asset1-0-", "asset1-1-"] {
        assert!(html.contains(&format!("id=\"{prefix}inner\"")));
        assert!(html.contains(&format!("url(#{prefix}inner)")));
        assert!(html.contains(&format!("id=\"{prefix}svgoat-pattern-accent\"")));
        assert!(html.contains(&format!("url(#{prefix}svgoat-pattern-accent)")));
    }
    for (index, figure) in html.split("<figure>").skip(1).enumerate() {
        let svg = format!("{}</svg>", figure.split_once("</svg>").unwrap().0);
        let root = Element::parse(&svg).unwrap();
        let prefix = format!("asset{}-{}-", index / 2, index % 2);
        let open = root.find(&format!("{prefix}state-open&\"'<>")).unwrap();
        let closed = root.find(&format!("{prefix}state-closed")).unwrap();
        assert_eq!(
            open.get("display"),
            if index % 2 == 0 { None } else { Some("none") }
        );
        assert_eq!(
            closed.get("display"),
            if index % 2 == 0 { Some("none") } else { None }
        );
    }
    assert!(!html.contains("slot:fluid"));
    assert!(!html.contains("role:ink"));
    assert!(!html.contains("<footer>"));
}

#[test]
fn stateless_asset_and_issue_links_escape_names_without_changing_destinations() {
    let asset = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="none"/></svg>"#,
    )
    .unwrap();
    for (base, template, expected) in [
        (
            "https://example.test/new",
            None,
            "https://example.test/new?template=improvement.yml&amp;title=Improve%20asset%2Fa%20%3C%26%22%27%3E%20%CE%B2-_.~&amp;item=asset%2Fa%20%3C%26%22%27%3E%20%CE%B2-_.~",
        ),
        (
            "https://example.test/new?labels=review#form",
            Some("asset & scene.yml".into()),
            "https://example.test/new?labels=review&amp;template=asset%20%26%20scene.yml&amp;title=Improve%20asset%2Fa%20%3C%26%22%27%3E%20%CE%B2-_.~&amp;item=asset%2Fa%20%3C%26%22%27%3E%20%CE%B2-_.~#form",
        ),
    ] {
        let mut settings = config();
        settings.issue_url = Some(base.into());
        settings.issue_template = template;
        let mut gallery = Gallery::new(settings);
        gallery.asset(&asset, "a <&\"'> β-_.~", &theme()).unwrap();
        let site = gallery.build();
        let html = page(&site);
        assert!(html.contains(&format!("href=\"{expected}\">Request improvement</a>")));
        assert!(html.contains("<figcaption></figcaption>"));
        assert!(html.contains("<dt>States</dt><dd></dd>"));
        assert!(html.contains("fill=\"none\""));
    }
}

#[test]
fn invalid_asset_paints_return_errors_without_publishing_a_partial_card() {
    for attribute in ["fill=\"role:missing\"", "style=\"fill:role:missing\""] {
        let asset = SvgAsset::parse(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" {attribute}/></svg>"#
        ))
        .unwrap();
        let mut gallery = Gallery::new(config());
        assert_eq!(
            gallery.asset(&asset, "invalid", &theme()),
            Err(PaintError::UnknownRole("missing".into()))
        );
        assert!(!page(&gallery.build()).contains("<article"));
    }
}

/// Every `{attribute}="#ID"` reference in `nav`, each checked to name one element of `main`.
fn references<'a>(nav: &'a str, main: &str, attribute: &str) -> Vec<&'a str> {
    let targets: Vec<&str> = nav
        .split(&format!("{attribute}=\"#"))
        .skip(1)
        .map(|rest| rest.split_once('"').unwrap().0)
        .collect();
    for target in &targets {
        assert_eq!(
            main.matches(&format!(" id=\"{target}\"")).count(),
            1,
            "{target}"
        );
    }
    targets
}

#[test]
fn sidebar_entries_reach_one_card_each_and_tags_feed_the_search() {
    let tagged = SvgAsset::parse(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" data-tags="container glassware"><rect width="10" height="10" fill="role:ink"/></svg>"#,
    )
    .unwrap();
    let mut gallery = Gallery::new(config());
    gallery.asset(&tagged, "Vial <1>", &theme()).unwrap();
    for name in ["vial-1", "β", "γ"] {
        gallery.asset(&tagged, name, &theme()).unwrap();
    }
    gallery.scene(&scene("vial"), &[]);
    let site = gallery.build();
    let html = page(&site);
    let (nav, main) = html.split_once("</nav>").unwrap();
    let links = references(nav, main, "<a href");
    assert_eq!(links.len(), 5);
    assert_eq!(
        links
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5,
        "{links:?}"
    );
    assert_eq!(references(nav, main, "<use href").len(), 4);
    assert!(nav.find(">Assets<").unwrap() < nav.find(">Scenes<").unwrap());
    assert!(main.find(">Assets<").unwrap() < main.find(">Scenes<").unwrap());
    for expected in [
        "data-search=\"asset vial &lt;1&gt; container glassware\"",
        ">glassware</button>",
    ] {
        assert!(main.contains(expected), "{expected}");
    }
    assert!(html.contains("type=\"search\""));
}

struct ReportScene {
    name: String,
    timeline: Timeline,
    entry: SceneState,
    exit: SceneState,
}

impl Scene for ReportScene {
    fn id(&self) -> &str {
        &self.name
    }
    fn view_box(&self) -> Rect {
        self.timeline.view_box
    }
    fn duration(&self) -> Duration {
        Duration::from_secs(2)
    }
    fn entry_state(&self) -> &SceneState {
        &self.entry
    }
    fn exit_state(&self) -> &SceneState {
        &self.exit
    }
    fn timeline(&self) -> &Timeline {
        &self.timeline
    }
    fn assets_used(&self) -> Vec<&str> {
        vec!["vial<&\"'>"]
    }
}

/// Provides different boundary reports through the public scene interface.
fn scene(name: &str) -> ReportScene {
    let instance = InstanceState {
        asset: "vial<&\"'>".into(),
        parent: None,
        inside: None,
        x: 12.0,
        y: 34.0,
        scale_x: 2.0,
        scale_y: 3.0,
        rotate: 45.0,
        skew_x: 0.0,
        opacity: 0.75,
        layer: 0,
        bounds: Rect::new(0.0, 0.0, 20.0, 30.0),
        state: Some("open<&\"'>".into()),
        slots: BTreeMap::from([("fluid".into(), "accent".into())]),
        role: None,
        part_roles: BTreeMap::new(),
        parts: BTreeMap::from([(
            "lid".into(),
            PartState {
                rotate: 30.0,
                ..PartState::default()
            },
        )]),
        swing: None,
        sediment: None,
        carries: None,
        extract: None,
        bodies: None,
        heap: None,
        piece: None,
    };
    let entry = SceneState {
        view_box: Rect::new(0.0, 0.0, 100.0, 100.0),
        instances: BTreeMap::from([("subject<&\"'>".into(), instance.clone())]),
        overlays: BTreeMap::from([(
            "label<&\"'>".into(),
            OverlayState {
                source: "readout".into(),
                parent: Some("subject".into()),
                x: 5.0,
                y: 6.0,
                scale_x: 1.0,
                scale_y: 2.0,
                rotate: 15.0,
                skew_x: 0.0,
                opacity: 0.5,
                text: Some("5 < 6 & 'safe'".into()),
                content: "digits".into(),
                layer: 0,
            },
        )]),
        camera: None,
        lights: BTreeMap::new(),
    };
    ReportScene {
        name: name.into(),
        timeline: Timeline {
            view_box: Rect::new(0.0, 0.0, 100.0, 100.0),
            duration: 2.0,
            defs: vec![],
            root: Element::new("g").child(
                Element::new("rect")
                    .with("id", "subject")
                    .with("width", "20")
                    .with("height", "30"),
            ),
            tracks: BTreeMap::from([("subject".into(), Track::new(Point::default()))]),
        },
        entry,
        exit: SceneState {
            view_box: Rect::new(0.0, 0.0, 100.0, 100.0),
            instances: BTreeMap::from([(
                "subject<&\"'>".into(),
                InstanceState {
                    x: 56.0,
                    state: None,
                    ..instance
                },
            )]),
            overlays: BTreeMap::new(),
            camera: None,
            lights: BTreeMap::new(),
        },
    }
}

fn animated_scene(name: &str) -> ReportScene {
    let mut scene = scene(name);
    scene.timeline.tracks.insert(
        "subject".into(),
        svgoat::timeline::Track {
            pivot: svgoat::Point::new(0.0, 0.0),
            axis: 0.0,
            to_parent: svgoat::geom::Affine::default(),
            channels: vec![svgoat::timeline::Channel::new(
                svgoat::timeline::Prop::TranslateX,
                svgoat::timeline::Basis::Relative,
                vec![
                    svgoat::timeline::Key::new(0.0, 0.0),
                    svgoat::timeline::Key::new(2.0, 10.0),
                ],
            )],
            poster: Vec::new(),
            outlines: Vec::new(),
            contours: Vec::new(),
            strokes: svgoat::timeline::Strokes::Inherited,
        },
    );
    scene
}

#[test]
fn custom_scene_invalid_id_has_matching_css_identifiers() {
    let rendered = animated_scene("intro.v2")
        .render(&svgoat::RenderCtx::default())
        .to_string();
    let prefix = "svgoat-_696e74726f2e7632--";
    let class = format!("{prefix}a0");
    let keyframes = format!("{prefix}k0x");
    for identifier in [&class, &keyframes] {
        assert!(identifier.starts_with('s'));
        assert!(identifier.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
        }));
    }
    assert!(rendered.contains(&format!("class=\"{prefix}a {class}\"")));
    assert!(rendered.contains(&format!(".{class}{{animation-name:{keyframes}")));
    assert!(rendered.contains(&format!("@keyframes {keyframes}")));
}

#[test]
fn custom_scene_invalid_ids_have_distinct_prefixes() {
    let dotted = animated_scene("intro.v2")
        .render(&svgoat::RenderCtx::default())
        .to_string();
    let slashed = animated_scene("intro/v2")
        .render(&svgoat::RenderCtx::default())
        .to_string();
    assert!(dotted.contains("class=\"svgoat-_696e74726f2e7632--a svgoat-_696e74726f2e7632--a0\""));
    assert!(slashed.contains("class=\"svgoat-_696e74726f2f7632--a svgoat-_696e74726f2f7632--a0\""));
    assert_ne!(dotted, slashed);
}

#[test]
fn custom_scene_valid_id_keeps_render_prefix() {
    let rendered = animated_scene("intro-v2")
        .render(&svgoat::RenderCtx::default())
        .to_string();
    assert!(rendered.contains("class=\"svgoat-intro-v2--a svgoat-intro-v2--a0\""));
    assert!(rendered.contains(".svgoat-intro-v2--a0{animation-name:svgoat-intro-v2--k0x"));
    assert!(rendered.contains("@keyframes svgoat-intro-v2--k0x"));
}

#[test]
fn scene_cards_report_both_boundaries_overlays_and_escaped_diagnostics() {
    let scene = scene("mix<&\"'>");
    let diagnostic = Diagnostic {
        code: DiagnosticCode::Animation,
        severity: Severity::Warning,
        message: "Check <level> & \"dose\" 'now'".into(),
        location: svgoat::diagnostic::Location::default(),
    };
    let mut gallery = Gallery::new(config());
    gallery.scene(&scene, &[diagnostic]);
    gallery.scene(&scene, &[]);
    let site = gallery.build();
    let html = page(&site);
    for expected in [
        "<h3>mix&lt;&amp;&quot;&#39;&gt;</h3>",
        "<p>2 elements · vial&lt;&amp;&quot;&#39;&gt;</p>",
        "<td>subject&lt;&amp;&quot;&#39;&gt;</td><td>vial&lt;&amp;&quot;&#39;&gt;</td><td>12, 34</td><td>open&lt;&amp;&quot;&#39;&gt;</td><td>2 × 3, 45°, opacity 0.75</td>",
        "{&quot;fluid&quot;: &quot;accent&quot;} / {&quot;lid&quot;: PartState",
        "rotate: 30.0",
        "<td>label&lt;&amp;&quot;&#39;&gt;</td><td>readout on subject at (5.0, 6.0) scale 1.00×2.00 rot 15.0° skew 0.0° opacity 0.50 drawing digits showing &quot;5 &lt; 6 &amp; &#39;safe&#39;&quot;</td>",
        "<ul class=\"warnings\"><li>Check &lt;level&gt; &amp; &quot;dose&quot; &#39;now&#39;</li></ul>",
        "id=\"gallery0-_6d69783c2622273e--subject\"",
        "id=\"gallery1-_6d69783c2622273e--subject\"",
    ] {
        assert!(html.contains(expected), "{expected}");
    }
    let entry = html
        .split_once("<summary>Entry</summary>")
        .unwrap()
        .1
        .split_once("</details>")
        .unwrap()
        .0;
    let exit = html
        .split_once("<summary>Exit</summary>")
        .unwrap()
        .1
        .split_once("</details>")
        .unwrap()
        .0;
    assert!(entry.contains("<td>12, 34</td>"));
    assert!(entry.contains("<th>Overlay</th>"));
    assert!(exit.contains("<td>56, 34</td><td></td>"));
    assert!(!exit.contains("<th>Overlay</th>"));
    assert_eq!(html.matches("class=\"warnings\"").count(), 1);
}

#[test]
fn animation_cards_show_required_and_default_parameters() {
    let registry = Registry::standard();
    let mut gallery = Gallery::new(config());
    gallery.animation(
        "move<&",
        registry.animation("move").unwrap(),
        &scene("demo"),
        &[],
    );
    let site = gallery.build();
    let html = page(&site);
    assert!(html.contains("<h3>move&lt;&amp;</h3>"));
    assert!(html.contains(">to</td><td>required</td>"));
    assert!(html.contains(">easing</td><td>&quot;quad-in-out&quot;</td>"));
}

#[test]
fn playlist_links_point_to_downloaded_data_and_preserve_player_queries() {
    let sequence = SequenceBuilder::new("route")
        .scene(Arc::new(scene("first<&")))
        .scene(Arc::new(scene("second<&")))
        .cut(Arc::new(scene("third<&")))
        .build()
        .unwrap();
    let mut settings = config();
    settings.player_url = Some("player/?mode=loop#screen".into());
    let mut gallery = Gallery::new(settings);
    gallery
        .playlist(&sequence.output, &sequence.diagnostics)
        .unwrap();
    let site = gallery.build();
    let html = page(&site);
    assert!(html.contains("<h3>route</h3>"));
    assert!(html.contains("<li>first&lt;&amp; · fade "));
    assert!(html.contains("<li>second&lt;&amp; · cut</li>"));
    assert!(html.contains("<li>third&lt;&amp;</li>"));
    assert!(html.contains(
        "href=\"player/?mode=loop&amp;playlist=..%2Fplaylist-0.json#screen\">Open in player</a>"
    ));
    assert!(html.contains("href=\"playlist-0.json\">Download playlist</a>"));
    let downloaded = &site
        .files
        .iter()
        .find(|file| file.path == "playlist-0.json")
        .unwrap()
        .contents;
    let playlist: serde_json::Value = serde_json::from_slice(downloaded).unwrap();
    assert_eq!(playlist["id"], "route");
    assert_eq!(playlist["scenes"][0]["id"], "first<&");
    assert_eq!(playlist["scenes"][1]["id"], "second<&");
    assert_eq!(playlist["scenes"][2]["entrance"]["kind"], "cut");
}

#[test]
fn animated_previews_on_one_page_keep_their_own_keyframes() {
    use svgoat::timeline::{Basis, Channel, Key, Prop, Track};
    let mut moving = scene("moving");
    moving.timeline.tracks.insert(
        "subject".into(),
        Track {
            pivot: svgoat::Point::new(0.0, 0.0),
            axis: 0.0,
            to_parent: svgoat::geom::Affine::default(),
            channels: vec![Channel::new(
                Prop::TranslateX,
                Basis::Relative,
                vec![Key::new(0.0, 0.0), Key::new(2.0, 40.0)],
            )],
            poster: Vec::new(),
            outlines: Vec::new(),
            contours: Vec::new(),
            strokes: svgoat::timeline::Strokes::Inherited,
        },
    );
    let mut gallery = Gallery::new(config());
    gallery.scene(&moving, &[]);
    gallery.scene(&moving, &[]);
    let site = gallery.build();
    let html = page(&site);
    let names: Vec<&str> = html
        .split("@keyframes ")
        .skip(1)
        .map(|chunk| chunk.split('{').next().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{html}");
    assert_ne!(names[0], names[1]);
    for name in names {
        assert_eq!(html.matches(&format!("animation-name:{name}")).count(), 1);
    }
}

#[test]
fn seamed_gallery_previews_hold_and_fade_with_isolated_ids() {
    let mut registry = Registry::standard();
    registry.register_asset(
        "jar",
        SvgAsset::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 60"><rect width="40" height="60" fill="role:ink"/></svg>"#,
        )
        .unwrap(),
    );
    let theme = theme();
    let scene = svgoat::SceneBuilder::new(
        "looped",
        Rect::new(0.0, 0.0, 400.0, 300.0),
        Duration::from_secs(2),
        &registry,
        &theme,
    )
    .instance_spec(svgoat::InstanceSpec::new("jar", "jar", [100.0, 250.0]))
    .step(
        "move",
        &["jar"],
        0.0,
        2.0,
        svgoat::Params::new().with("to", [300.0, 250.0]),
    )
    .seam(Duration::from_secs(1), Duration::from_millis(500))
    .build()
    .unwrap()
    .output;
    let mut gallery = Gallery::new(config());
    gallery.scene(&scene, &[]);
    gallery.scene(&scene, &[]);
    let site = gallery.build();
    let html = page(&site);
    for (index, preview) in html.split("<div class=\"preview\">").skip(1).enumerate() {
        let preview = preview.split_once("</div>").unwrap().0;
        assert!(
            preview.contains(&format!("id=\"gallery{index}-looped--scene--seam\"")),
            "{preview}"
        );
        assert!(preview.contains("animation-duration:4s"), "{preview}");
        assert!(preview.contains(&format!("id=\"gallery{index}-looped--jar\"")));
    }
}
