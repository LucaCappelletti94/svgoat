//! Static galleries of assets, animations, scenes and playlists.

use std::fmt::Write as _;

use crate::{
    Animation, Asset, Diagnostic, Join, MoveFade, RenderCtx, Scene, Sequence, Svg, Theme,
    playlist::Playlist,
    state::SceneState,
    theme::{Paint, PaintError},
    xml::Element,
};

/// One generated file with a relative path.
#[derive(Debug, Clone)]
pub struct SiteFile {
    /// Relative output path.
    pub path: String,
    /// File bytes.
    pub contents: Vec<u8>,
}

/// An in-memory static site.
#[derive(Debug, Clone)]
pub struct Site {
    /// Files to write into one directory.
    pub files: Vec<SiteFile>,
}

/// Gallery page settings.
#[derive(Debug, Clone)]
pub struct GalleryConfig {
    /// Page title.
    pub title: String,
    /// GitHub new-issue URL.
    pub issue_url: Option<String>,
    /// Issue form filename.
    pub issue_template: Option<String>,
    /// Player URL relative to the gallery.
    pub player_url: Option<String>,
}

/// Accumulates cards without filesystem access.
pub struct Gallery {
    config: GalleryConfig,
    cards: String,
    files: Vec<SiteFile>,
    next_id: usize,
}

impl Gallery {
    /// Creates an empty gallery.
    #[must_use]
    pub fn new(config: GalleryConfig) -> Self {
        Self {
            config,
            cards: String::new(),
            files: Vec::new(),
            next_id: 0,
        }
    }

    fn card(&mut self, kind: &str, name: &str, body: &str) {
        let identity = format!("{kind}/{name}");
        let _ = write!(
            self.cards,
            "<article><header><small>{}</small><h2>{}</h2></header>{body}",
            escape(kind),
            escape(name)
        );
        if let Some(base) = &self.config.issue_url {
            let url = query(
                base,
                &[
                    (
                        "template",
                        self.config
                            .issue_template
                            .as_deref()
                            .unwrap_or("improvement.yml"),
                    ),
                    ("title", &format!("Improve {identity}")),
                    ("item", &identity),
                ],
            );
            let _ = write!(
                self.cards,
                "<footer><a href=\"{}\">Request improvement</a></footer>",
                escape(&url)
            );
        }
        self.cards.push_str("</article>");
        self.next_id += 1;
    }

    /// Adds static previews of every asset state and its named features.
    ///
    /// # Errors
    /// Returns an error when the asset uses colours outside the theme.
    pub fn asset(
        &mut self,
        asset: &dyn Asset,
        name: &str,
        theme: &Theme,
    ) -> Result<(), PaintError> {
        let info = asset.info();
        let states: Vec<&str> = if info.states.is_empty() {
            vec![""]
        } else {
            info.states.iter().map(String::as_str).collect()
        };
        let mut body = String::from("<div class=\"states\">");
        for (index, state) in states.iter().enumerate() {
            let mut drawing = asset.render_state(state);
            resolve_paints(&mut drawing, theme)?;
            let bounds = info.view_box;
            let mut root = Element::new("svg")
                .with(
                    "viewBox",
                    format!(
                        "{} {} {} {}",
                        bounds.x - 4.0,
                        bounds.y - 4.0,
                        bounds.width + 8.0,
                        bounds.height + 8.0
                    ),
                )
                .child(
                    Element::new("rect")
                        .with("x", (bounds.x - 4.0).to_string())
                        .with("y", (bounds.y - 4.0).to_string())
                        .with("width", (bounds.width + 8.0).to_string())
                        .with("height", (bounds.height + 8.0).to_string())
                        .with("fill", theme.paper().to_string()),
                );
            for definition in theme.pattern_defs() {
                root.push(definition);
            }
            root.push(drawing);
            root.prefix_ids(&format!("asset{}-{index}-", self.next_id));
            let _ = write!(
                body,
                "<figure>{}<figcaption>{}</figcaption></figure>",
                Svg::from_root(root),
                escape(state)
            );
        }
        body.push_str("</div><dl>");
        for (label, values) in [
            (
                "Parts",
                info.parts
                    .iter()
                    .map(|part| part.name.as_str())
                    .collect::<Vec<_>>(),
            ),
            ("States", info.states.iter().map(String::as_str).collect()),
            ("Anchors", info.anchors.keys().map(String::as_str).collect()),
            ("Slots", info.slots.iter().map(String::as_str).collect()),
        ] {
            let _ = write!(
                body,
                "<dt>{label}</dt><dd>{}</dd>",
                escape(&values.join(", "))
            );
        }
        body.push_str("</dl>");
        self.card("asset", name, &body);
        Ok(())
    }

    fn preview(&self, scene: &dyn Scene) -> String {
        let options = RenderCtx {
            prefix: format!("gallery{}-", self.next_id),
            ..RenderCtx::default()
        };
        format!("<div class=\"preview\">{}</div>", scene.render(&options))
    }

    /// Adds an animated demonstration and its parameter defaults.
    pub fn animation(
        &mut self,
        name: &str,
        animation: &dyn Animation,
        demo: &dyn Scene,
        diagnostics: &[Diagnostic],
    ) {
        let mut body = self.preview(demo);
        body.push_str("<table><thead><tr><th>Parameter</th><th>Default</th></tr></thead><tbody>");
        for parameter in animation.params() {
            let default = parameter.default.map_or_else(
                || String::from("required"),
                |value| serde_json::to_string(&value).unwrap_or_default(),
            );
            let _ = write!(
                body,
                "<tr><td title=\"{}\">{}</td><td>{}</td></tr>",
                escape(parameter.doc),
                escape(parameter.name),
                escape(&default)
            );
        }
        body.push_str("</tbody></table>");
        warnings(&mut body, diagnostics);
        self.card("animation", name, &body);
    }

    /// Adds an animated scene with its boundary states and diagnostics.
    pub fn scene(&mut self, scene: &dyn Scene, diagnostics: &[Diagnostic]) {
        let mut body = self.preview(scene);
        let _ = write!(
            body,
            "<p>{} elements · {}</p>",
            scene.element_count(),
            escape(&scene.assets_used().join(", "))
        );
        states(&mut body, "Entry", scene.entry_state());
        states(&mut body, "Exit", scene.exit_state());
        warnings(&mut body, diagnostics);
        self.card("scene", scene.id(), &body);
    }

    /// Adds a composed sequence and an adjacent player playlist file.
    ///
    /// # Errors
    /// Returns serialization errors for playlist data.
    pub fn playlist(
        &mut self,
        sequence: &Sequence,
        diagnostics: &[Diagnostic],
    ) -> Result<(), serde_json::Error> {
        let scenes: Vec<&dyn Scene> = sequence.scenes().iter().map(AsRef::as_ref).collect();
        let playlist = Playlist::from_sequence(sequence);
        let path = format!("playlist-{}.json", self.next_id);
        let contents = serde_json::to_vec_pretty(&playlist)?;
        let mut body = self.preview(sequence);
        body.push_str("<ol>");
        for (index, scene) in scenes.iter().enumerate() {
            let _ = write!(body, "<li>{}", escape(scene.id()));
            match sequence.joins().get(index) {
                Some(Join::Fade(fade)) => {
                    let _ = write!(body, " · fade {} s", fade.duration.as_secs_f64());
                }
                Some(Join::Cut) => body.push_str(" · cut"),
                Some(Join::Camera(camera)) => {
                    let _ = write!(body, " · camera {} s", camera.duration.as_secs_f64());
                }
                Some(Join::Reframe(reframe)) => {
                    body.push_str(" · reframe");
                    let seconds = reframe.camera.duration.as_secs_f64();
                    let moves = [("to", reframe.to), ("from", reframe.from)];
                    for (index, (word, framing)) in moves
                        .into_iter()
                        .filter_map(|(word, framing)| Some((word, framing?)))
                        .enumerate()
                    {
                        let separator = if index == 0 { "" } else { "," };
                        let _ = write!(body, "{separator} {word} {framing} in {seconds} s");
                    }
                    let span = |fade: &MoveFade| {
                        format!("{}–{} s", fade.start.as_secs_f64(), fade.end.as_secs_f64())
                    };
                    if let Some(fade_in) = &reframe.dissolve.fade_in {
                        let _ = write!(body, ", fading in over {}", span(fade_in));
                    }
                    for fade_out in &reframe.dissolve.fade_out {
                        let _ = write!(
                            body,
                            ", fading out {} over {}",
                            escape(&fade_out.instances.join(", ")),
                            span(&fade_out.fade)
                        );
                    }
                    if let Some(fade_out) = &reframe.fade_out {
                        let _ = write!(
                            body,
                            " after fading out {} in {} s",
                            escape(&fade_out.instances.join(", ")),
                            fade_out.fade.duration.as_secs_f64()
                        );
                    }
                }
                Some(Join::Matched) | None => {}
            }
            body.push_str("</li>");
        }
        body.push_str("</ol>");
        if let Some(player) = &self.config.player_url {
            let url = query(player, &[("playlist", &format!("../{path}"))]);
            let _ = write!(
                body,
                "<p><a href=\"{}\">Open in player</a></p>",
                escape(&url)
            );
        }
        let _ = write!(
            body,
            "<p><a href=\"{}\">Download playlist</a></p>",
            escape(&path)
        );
        warnings(&mut body, diagnostics);
        self.card("playlist", sequence.id(), &body);
        self.files.push(SiteFile { path, contents });
        Ok(())
    }

    /// Finishes the page and its companion files.
    #[must_use]
    pub fn build(mut self) -> Site {
        let title = escape(&self.config.title);
        let page = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><style>{STYLE}</style></head><body><h1>{title}</h1><main>{}</main></body></html>",
            self.cards
        );
        self.files.push(SiteFile {
            path: String::from("index.html"),
            contents: page.into_bytes(),
        });
        Site { files: self.files }
    }
}

fn states(body: &mut String, title: &str, state: &SceneState) {
    let _ = write!(
        body,
        "<details><summary>{title}</summary><div class=\"scroll\"><table><tr><th>Instance</th><th>Asset</th><th>Position</th><th>State</th><th>Transform</th><th>Slots / parts</th></tr>"
    );
    for (name, instance) in &state.instances {
        let _ = write!(
            body,
            "<tr><td>{}</td><td>{}</td><td>{}, {}</td><td>{}</td><td>{} × {}, {}°, opacity {}</td><td>{}</td></tr>",
            escape(name),
            escape(&instance.asset),
            instance.x,
            instance.y,
            escape(instance.state.as_deref().unwrap_or("")),
            instance.scale_x,
            instance.scale_y,
            instance.rotate,
            instance.opacity,
            escape(&format!("{:?} / {:?}", instance.slots, instance.parts))
        );
    }
    body.push_str("</table>");
    if !state.overlays.is_empty() {
        body.push_str("<table><tr><th>Overlay</th><th>Shown</th></tr>");
        for (name, overlay) in &state.overlays {
            let _ = write!(
                body,
                "<tr><td>{}</td><td>{}</td></tr>",
                escape(name),
                escape(&overlay.to_string())
            );
        }
        body.push_str("</table>");
    }
    body.push_str("</div></details>");
}

fn warnings(body: &mut String, diagnostics: &[Diagnostic]) {
    if diagnostics.is_empty() {
        return;
    }
    body.push_str("<ul class=\"warnings\">");
    for diagnostic in diagnostics {
        let _ = write!(body, "<li>{}</li>", escape(&diagnostic.message));
    }
    body.push_str("</ul>");
}

fn escape(text: &str) -> String {
    let mut output = String::new();
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
    output
}

fn encode(text: &str) -> String {
    let mut output = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            output.push(char::from(byte));
        } else {
            let _ = write!(output, "%{byte:02X}");
        }
    }
    output
}

fn query(base: &str, pairs: &[(&str, &str)]) -> String {
    let (base, fragment) = base
        .split_once('#')
        .map_or((base, None), |(base, fragment)| (base, Some(fragment)));
    let mut output = base.to_owned();
    for (key, value) in pairs {
        output.push(if output.contains('?') { '&' } else { '?' });
        let _ = write!(output, "{}={}", encode(key), encode(value));
    }
    if let Some(fragment) = fragment {
        output.push('#');
        output.push_str(fragment);
    }
    output
}

const STYLE: &str = "body{font:16px/1.5 system-ui,sans-serif;margin:0;padding:2rem;background:#eee;color:#222}h1{max-width:1400px;margin:0 auto 2rem}main{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,360px),1fr));gap:1.5rem;max-width:1400px;margin:auto}article{min-width:0;background:#fff;border:1px solid #bbb;border-radius:12px;overflow:hidden;padding:1.25rem}h2{margin:.2rem 0 1rem;overflow-wrap:anywhere}small{text-transform:uppercase;letter-spacing:.1em}a{color:#075b9c}footer{margin-top:1rem;border-top:1px solid #aaa;padding-top:.75rem}.preview{background:white;border:1px solid #ddd}.preview>svg{display:block;width:100%;height:auto}.states{display:flex;flex-wrap:wrap;gap:1rem}.states figure{margin:0;flex:1;min-width:90px;text-align:center}.states svg{width:100%;height:160px}table{border-collapse:collapse;font-size:.8rem;width:100%}td,th{text-align:left;padding:.3rem;border-bottom:1px solid #aaa;overflow-wrap:anywhere}dl{font-size:.85rem}dt{font-weight:bold}dd{margin:0 0 .4rem;overflow-wrap:anywhere}.scroll{overflow:auto}.warnings{font-size:.85rem;padding-left:1.2rem}details{margin:.75rem 0}@media(prefers-color-scheme:dark){body{background:#181818;color:#eee}article{background:#252525;border-color:#555}a{color:#86c9ff}}";

/// Role token drawn for colour slots in asset previews, where no instance binds them.
const UNBOUND_SLOT: &str = "ink/25";

fn resolve_paints(drawing: &mut Element, theme: &Theme) -> Result<(), PaintError> {
    let mut failure = None;
    drawing.walk_mut(&mut |element| {
        for (attribute, value) in &mut element.attrs {
            if crate::asset::paint_attributes().contains(&attribute.as_str()) {
                match theme.resolve(value, attribute == "fill", &|_| String::from(UNBOUND_SLOT)) {
                    Ok(Paint::Value(resolved)) => *value = resolved.literal,
                    Ok(Paint::Keep) => (),
                    Err(error) => failure = Some(error),
                }
            } else if attribute == "style" {
                let mut resolved = String::new();
                for declaration in value.split(';').filter(|text| !text.trim().is_empty()) {
                    if let Some((key, paint)) = declaration.split_once(':') {
                        let key = key.trim();
                        let paint = if crate::asset::paint_attributes().contains(&key) {
                            match theme
                                .resolve(paint, key == "fill", &|_| String::from(UNBOUND_SLOT))
                            {
                                Ok(Paint::Value(value)) => value.literal,
                                Ok(Paint::Keep) => paint.to_owned(),
                                Err(error) => {
                                    failure = Some(error);
                                    paint.to_owned()
                                }
                            }
                        } else {
                            paint.to_owned()
                        };
                        let _ = write!(resolved, "{key}:{paint};");
                    }
                }
                *value = resolved;
            }
        }
    });
    failure.map_or(Ok(()), Err)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_escapes_titles_and_card_names() {
        let mut gallery = Gallery::new(GalleryConfig {
            title: String::from("<script>\"&'"),
            issue_url: None,
            issue_template: None,
            player_url: None,
        });
        gallery.card("asset", "<img onerror='x'>", "");
        let site = gallery.build();
        let page = String::from_utf8(site.files[0].contents.clone()).unwrap();
        assert!(page.contains("&lt;script&gt;&quot;&amp;&#39;"));
        assert!(!page.contains("<img"));
    }

    #[test]
    fn gallery_issue_query_encodes_unicode_and_preserves_fragment() {
        assert_eq!(
            query(
                "https://example.test/new?labels=review#form",
                &[("item", "asset/a & β")]
            ),
            "https://example.test/new?labels=review&item=asset%2Fa%20%26%20%CE%B2#form"
        );
    }
}
