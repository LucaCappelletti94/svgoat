//! Static galleries of assets, animations, scenes and playlists.

use std::collections::BTreeSet;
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

/// What a card shows, naming its section and sidebar group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Asset,
    Animation,
    Scene,
    Playlist,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Animation => "animation",
            Self::Scene => "scene",
            Self::Playlist => "playlist",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Asset => "Assets",
            Self::Animation => "Animations",
            Self::Scene => "Scenes",
            Self::Playlist => "Playlists",
        }
    }
}

/// The cards of one kind and their sidebar entries.
struct Section {
    kind: Kind,
    cards: String,
    entries: String,
}

/// Accumulates cards without filesystem access.
pub struct Gallery {
    config: GalleryConfig,
    sections: Vec<Section>,
    anchors: BTreeSet<String>,
    files: Vec<SiteFile>,
    next_id: usize,
}

impl Gallery {
    /// Creates an empty gallery.
    #[must_use]
    pub fn new(config: GalleryConfig) -> Self {
        Self {
            config,
            sections: Vec::new(),
            anchors: BTreeSet::new(),
            files: Vec::new(),
            next_id: 0,
        }
    }

    /// An id for the card of `name` no earlier card holds, the kind followed by the letters and
    /// digits of `name` lowercased, every other run of characters one hyphen.
    fn anchor(&mut self, kind: Kind, name: &str) -> String {
        let mut slug = String::new();
        for character in name.chars() {
            if character.is_ascii_alphanumeric() {
                slug.push(character.to_ascii_lowercase());
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
        }
        let slug = slug.trim_end_matches('-');
        let base = if slug.is_empty() {
            kind.label().to_owned()
        } else {
            format!("{}-{slug}", kind.label())
        };
        let mut anchor = base.clone();
        let mut copy = 1;
        while self.anchors.contains(&anchor) {
            copy += 1;
            anchor = format!("{base}-{copy}");
        }
        self.anchors.insert(anchor.clone());
        anchor
    }

    /// Adds a card to the section of `kind` and its entry to the sidebar, `icon` drawn beside the
    /// entry's name.
    fn card(&mut self, kind: Kind, name: &str, body: &str, tags: &[String], icon: Option<&str>) {
        let anchor = self.anchor(kind, name);
        let mut search = format!("{} {name}", kind.label());
        for tag in tags {
            search.push(' ');
            search.push_str(tag);
        }
        let mut card = format!(
            "<article id=\"{anchor}\" data-search=\"{}\"><header><small>{}</small><h3>{}</h3></header>",
            escape(&search.to_lowercase()),
            kind.label(),
            escape(name)
        );
        if !tags.is_empty() {
            card.push_str("<ul class=\"tags\">");
            for tag in tags {
                let _ = write!(
                    card,
                    "<li><button type=\"button\" class=\"tag\">{}</button></li>",
                    escape(tag)
                );
            }
            card.push_str("</ul>");
        }
        card.push_str(body);
        if let Some(base) = &self.config.issue_url {
            let identity = format!("{}/{name}", kind.label());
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
                card,
                "<footer><a href=\"{}\">Request improvement</a></footer>",
                escape(&url)
            );
        }
        card.push_str("</article>");
        let index = self
            .sections
            .iter()
            .position(|section| section.kind == kind)
            .unwrap_or_else(|| {
                self.sections.push(Section {
                    kind,
                    cards: String::new(),
                    entries: String::new(),
                });
                self.sections.len() - 1
            });
        let section = &mut self.sections[index];
        section.cards.push_str(&card);
        let _ = write!(
            section.entries,
            "<a href=\"#{anchor}\">{}<span>{}</span></a>",
            icon.unwrap_or_default(),
            escape(name)
        );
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
        let shown = info
            .default_state
            .as_deref()
            .and_then(|default| states.iter().position(|state| *state == default))
            .unwrap_or(0);
        let bounds = info.view_box;
        let mut body = String::from("<div class=\"states\">");
        for (index, state) in states.iter().enumerate() {
            let mut drawing = asset.render_state(state);
            resolve_paints(&mut drawing, theme)?;
            if index == shown {
                drawing = Element::new("g").with("id", "drawing").child(drawing);
            }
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
        let icon = format!(
            "<svg class=\"icon\" viewBox=\"{} {} {} {}\" aria-hidden=\"true\"><use href=\"#asset{}-{shown}-drawing\"/></svg>",
            bounds.x, bounds.y, bounds.width, bounds.height, self.next_id
        );
        self.card(Kind::Asset, name, &body, &info.tags, Some(&icon));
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
        self.card(Kind::Animation, name, &body, &[], None);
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
        self.card(Kind::Scene, scene.id(), &body, &[], None);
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
        self.card(Kind::Playlist, sequence.id(), &body, &[], None);
        self.files.push(SiteFile { path, contents });
        Ok(())
    }

    /// Finishes the page and its companion files.
    #[must_use]
    pub fn build(mut self) -> Site {
        let title = escape(&self.config.title);
        let (mut groups, mut sections) = (String::new(), String::new());
        for section in &self.sections {
            let heading = section.kind.title();
            let _ = write!(
                groups,
                "<div class=\"group\"><strong>{heading}</strong>{}</div>",
                section.entries
            );
            let _ = write!(
                sections,
                "<section><h2>{heading}</h2><div class=\"cards\">{}</div></section>",
                section.cards
            );
        }
        let page = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><style>{STYLE}</style></head><body><header class=\"top\"><h1>{title}</h1><input id=\"search\" type=\"search\" placeholder=\"Search names and tags\" aria-label=\"Search names and tags\"></header><div class=\"layout\"><nav>{groups}</nav><main>{sections}<p id=\"empty\" hidden>Nothing matches the search.</p></main></div><script>{SCRIPT}</script></body></html>"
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

const STYLE: &str = "*{box-sizing:border-box}[hidden]{display:none!important}body{font:16px/1.5 system-ui,sans-serif;margin:0;background:#eee;color:#222}.top{position:sticky;top:0;z-index:1;display:flex;flex-wrap:wrap;align-items:center;gap:.75rem 2rem;padding:1rem 2rem;background:#eee;border-bottom:1px solid #ccc}h1{margin:0;font-size:1.6rem}#search{flex:1;max-width:28rem;font:inherit;padding:.4rem .8rem;border:1px solid #bbb;border-radius:8px;background:#fff;color:inherit}.layout{display:grid;grid-template-columns:240px minmax(0,1fr);gap:2rem;max-width:1700px;margin:auto;padding:1.5rem 2rem 4rem}nav{position:sticky;top:5.5rem;align-self:start;max-height:calc(100vh - 7rem);overflow-y:auto;font-size:.85rem}nav strong{display:block;margin:1rem 0 .25rem;padding:0 .5rem}nav .group:first-child strong{margin-top:0}nav a{display:flex;align-items:center;gap:.5rem;padding:.15rem .5rem;border-radius:6px;color:inherit;opacity:.8;text-decoration:none}nav a:hover,nav a:focus-visible{opacity:1;background:#0000000f}nav .icon{flex:none;width:1.25rem;height:1.25rem}section+section{margin-top:2.5rem}section>h2{margin:0 0 1rem;padding-bottom:.4rem;font-size:1.3rem;border-bottom:1px solid #bbb}.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(min(100%,340px),1fr));gap:1.5rem}article{min-width:0;background:#fff;border:1px solid #bbb;border-radius:12px;overflow:hidden;padding:1.25rem;scroll-margin-top:6rem}h3{margin:.2rem 0 .75rem;font-size:1.4rem;overflow-wrap:anywhere}.tags{display:flex;flex-wrap:wrap;gap:.35rem;list-style:none;margin:0 0 1rem;padding:0}.tag{font:inherit;font-size:.75rem;padding:.05rem .6rem;border:1px solid #bbb;border-radius:999px;background:#f3f3f3;color:inherit;cursor:pointer}.tag:hover,.tag:focus-visible{border-color:#075b9c}small{text-transform:uppercase;letter-spacing:.1em}a{color:#075b9c}footer{margin-top:1rem;border-top:1px solid #aaa;padding-top:.75rem}.preview{background:white;border:1px solid #ddd}.preview>svg{display:block;width:100%;height:auto}.states{display:flex;flex-wrap:wrap;gap:1rem}.states figure{margin:0;flex:1;min-width:90px;text-align:center}.states svg{width:100%;height:160px}table{border-collapse:collapse;font-size:.8rem;width:100%}td,th{text-align:left;padding:.3rem;border-bottom:1px solid #aaa;overflow-wrap:anywhere}dl{font-size:.85rem}dt{font-weight:bold}dd{margin:0 0 .4rem;overflow-wrap:anywhere}.scroll{overflow:auto}.warnings{font-size:.85rem;padding-left:1.2rem}details{margin:.75rem 0}@media(max-width:900px){.top{padding:1rem}.layout{grid-template-columns:minmax(0,1fr);padding:1rem}nav{display:none}}@media(prefers-color-scheme:dark){body,.top{background:#181818;color:#eee}.top{border-color:#333}#search{background:#252525;border-color:#555}nav a:hover,nav a:focus-visible{background:#ffffff14}nav .icon{padding:2px;border-radius:4px;background:#fff}section>h2{border-color:#555}article{background:#252525;border-color:#555}.tag{background:#2e2e2e;border-color:#555}.tag:hover,.tag:focus-visible{border-color:#86c9ff}a{color:#86c9ff}}";

/// Hides the cards whose names, kinds and tags miss a word of the search, with their sidebar
/// entries and emptied groups, and searches a tag when its button is pressed.
const SCRIPT: &str = "const search=document.getElementById(\"search\"),empty=document.getElementById(\"empty\");function filter(){const words=search.value.toLowerCase().split(/\\s+/).filter(Boolean);let shown=0;for(const card of document.querySelectorAll(\"main article\")){const hit=words.every(word=>card.dataset.search.includes(word));card.hidden=!hit;document.querySelector(`nav a[href=\"#${card.id}\"]`).hidden=!hit;shown+=hit}for(const [groups,entry] of [[\"main section\",\"article\"],[\"nav .group\",\"a\"]])for(const group of document.querySelectorAll(groups))group.hidden=!group.querySelector(`:scope>*>${entry}:not([hidden]),:scope>${entry}:not([hidden])`);empty.hidden=shown>0}search.addEventListener(\"input\",filter);document.addEventListener(\"click\",event=>{const tag=event.target.closest(\".tag\");if(tag){search.value=tag.textContent;filter()}});";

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
    fn gallery_escapes_titles_card_names_and_tags() {
        let mut gallery = Gallery::new(GalleryConfig {
            title: String::from("<script>\"&'"),
            issue_url: None,
            issue_template: None,
            player_url: None,
        });
        gallery.card(
            Kind::Asset,
            "<img onerror='x'>",
            "",
            &[String::from("<b>\"")],
            None,
        );
        let site = gallery.build();
        let page = String::from_utf8(site.files[0].contents.clone()).unwrap();
        assert!(page.contains("&lt;script&gt;&quot;&amp;&#39;"));
        assert!(!page.contains("<img"));
        assert!(!page.contains("<b>"));
        assert!(
            page.contains("data-search=\"asset &lt;img onerror=&#39;x&#39;&gt; &lt;b&gt;&quot;\"")
        );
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
