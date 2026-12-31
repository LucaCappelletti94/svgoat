//! `svgoat`: compiles a project of theme, values, assets, scenes and playlists into animated SVG.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use serde::Deserialize;
use svgoat::animation::parse_easing;
use svgoat::manifest::Manifest;
use svgoat::playlist::Playlist;
use svgoat::render::{RenderError, Renderer};
use svgoat::sequence::STATE_TOLERANCE;
use svgoat::state::CameraState;
use svgoat::storyboard::{StoryboardOptions, storyboard};
use svgoat::time::Easing;
use svgoat::{
    CameraMove, Cast, Composite, Diagnostic, Dissolve, Fade, FadeOut, Join, Light, Material,
    MoveFade, MoveFadeOut, Reframe, Registry, RenderCtx, Scene, SceneBuilder, SceneSpec, Sequence,
    SequenceBuilder, Severity, StandardScene, SvgAsset, Theme, ThemeSpec, Values,
};

/// Width of the frames compared at a seam.
const SEAM_WIDTH: u32 = 480;
/// Largest normalised pixel difference accepted at a seam.
const SEAM_TOLERANCE: f64 = 1e-3;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compiles every scene and playlist into OUT.
    Build {
        /// Project file.
        project: PathBuf,
        /// Output directory.
        out: PathBuf,
        /// Fail on warnings.
        #[arg(long)]
        deny_warnings: bool,
    },
    /// Builds everything in memory and reports diagnostics.
    Check {
        /// Project file.
        project: PathBuf,
        /// Fail on warnings.
        #[arg(long)]
        deny_warnings: bool,
    },
    /// Writes PNG frames of one scene into OUT.
    Frames {
        /// Project file.
        project: PathBuf,
        /// Scene id.
        scene: String,
        /// Output directory.
        out: PathBuf,
        /// Frames per second.
        #[arg(long, default_value_t = 12)]
        fps: u32,
        /// Frame width in pixels.
        #[arg(long, default_value_t = 960)]
        width: u32,
    },
}

/// Paths are relative to the project file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    title: Option<String>,
    theme: PathBuf,
    values: Option<PathBuf>,
    /// What fills the placeholders of its scenes.
    cast: Option<PathBuf>,
    /// What its drawings mean by the materials they name.
    materials: Option<PathBuf>,
    assets: Option<PathBuf>,
    animations: Option<PathBuf>,
    scenes: PathBuf,
    playlists: Option<PathBuf>,
    /// Lights of every scene that states none and continues none.
    lights: Option<Vec<Light>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaylistsFile {
    #[serde(rename = "playlist", default)]
    playlists: Vec<PlaylistSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaylistSpec {
    id: String,
    scenes: Vec<PlaylistItem>,
}

/// A playlist scene, as a bare id or as a table that can enter it by a cut or a camera move.
#[derive(Deserialize)]
#[serde(untagged)]
enum PlaylistItem {
    Scene(String),
    Entry(Box<PlaylistEntry>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct PlaylistEntry {
    scene: String,
    #[serde(default)]
    cut: bool,
    /// Seconds of the camera move into the scene.
    camera: Option<f64>,
    /// Curve of the camera move, `quad-in-out` when absent.
    easing: Option<String>,
    /// Framing of the scene before at the switch, onto which the camera moves from its exit framing.
    to: Option<CameraState>,
    /// Framing of the scene at the switch, from which the camera moves onto its entry framing.
    from: Option<CameraState>,
    /// Instances of the scene before faded out ahead of the switch.
    fade_out: Option<FadeOutEntry>,
    /// Fades while the camera moves onto `to`.
    dissolve: Option<DissolveEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FadeOutEntry {
    instances: Vec<String>,
    seconds: f64,
    /// Opacity curve, `quad-in-out` when absent.
    easing: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct DissolveEntry {
    /// The scene fading in over the scene before.
    fade_in: Option<SpanEntry>,
    /// Instances of the scene before faded out.
    #[serde(default)]
    fade_out: Vec<DissolveOutEntry>,
}

/// A fade over seconds into the camera move.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpanEntry {
    start: f64,
    end: f64,
    /// Opacity curve, `quad-in-out` when absent.
    easing: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DissolveOutEntry {
    instances: Vec<String>,
    start: f64,
    end: f64,
    /// Opacity curve, `quad-in-out` when absent.
    easing: Option<String>,
}

impl DissolveEntry {
    /// The dissolve, each fade read through `span` from its start, end and curve.
    fn dissolve(
        &self,
        span: impl Fn(f64, f64, &Option<String>) -> Result<MoveFade, CliError>,
    ) -> Result<Dissolve, CliError> {
        Ok(Dissolve {
            fade_in: self
                .fade_in
                .as_ref()
                .map(|fade_in| span(fade_in.start, fade_in.end, &fade_in.easing))
                .transpose()?,
            fade_out: self
                .fade_out
                .iter()
                .map(|fade_out| {
                    Ok(MoveFadeOut {
                        instances: fade_out.instances.clone(),
                        fade: span(fade_out.start, fade_out.end, &fade_out.easing)?,
                    })
                })
                .collect::<Result<_, CliError>>()?,
        })
    }
}

impl PlaylistItem {
    fn scene(&self) -> &str {
        match self {
            Self::Scene(scene) => scene,
            Self::Entry(entry) => &entry.scene,
        }
    }

    /// `builder` with this scene appended through its entrance.
    fn append(
        &self,
        builder: SequenceBuilder,
        scene: Arc<dyn Scene>,
        playlist: &str,
    ) -> Result<SequenceBuilder, CliError> {
        let Self::Entry(entry) = self else {
            return Ok(builder.scene(scene));
        };
        let invalid = || CliError::Entrance {
            playlist: playlist.to_owned(),
            scene: entry.scene.clone(),
        };
        let duration = |seconds: f64| {
            if seconds.is_finite() && seconds > 0.0 {
                Duration::try_from_secs_f64(seconds).map_err(|_| invalid())
            } else {
                Err(invalid())
            }
        };
        let easing = |text: &Option<String>| match text {
            Some(text) => parse_easing(text).ok_or_else(|| CliError::UnknownEasing {
                playlist: playlist.to_owned(),
                scene: entry.scene.clone(),
                easing: text.clone(),
            }),
            None => Ok(Easing::SMOOTH),
        };
        let span = |start: f64, end: f64, curve: &Option<String>| -> Result<MoveFade, CliError> {
            let offset = |seconds: f64| Duration::try_from_secs_f64(seconds).map_err(|_| invalid());
            Ok(MoveFade {
                start: offset(start)?,
                end: offset(end)?,
                easing: easing(curve)?,
            })
        };
        match entry.as_ref() {
            PlaylistEntry {
                cut,
                camera: None,
                easing: None,
                to: None,
                from: None,
                fade_out: None,
                dissolve: None,
                ..
            } => Ok(if *cut {
                builder.cut(scene)
            } else {
                builder.scene(scene)
            }),
            PlaylistEntry {
                cut: false,
                camera: Some(seconds),
                easing: curve,
                to,
                from,
                fade_out,
                dissolve,
                ..
            } => {
                let moved = CameraMove {
                    duration: duration(*seconds)?,
                    easing: easing(curve)?,
                };
                match (to, from, fade_out, dissolve) {
                    (None, None, None, None) => Ok(builder.camera(scene, moved)),
                    (to, from, fade_out, dissolve) => {
                        let fade_out = match fade_out {
                            Some(fade_out) => Some(FadeOut {
                                instances: fade_out.instances.clone(),
                                fade: Fade {
                                    duration: duration(fade_out.seconds)?,
                                    easing: easing(&fade_out.easing)?,
                                },
                            }),
                            None => None,
                        };
                        let dissolve = dissolve
                            .as_ref()
                            .map(|dissolve| dissolve.dissolve(span))
                            .transpose()?
                            .unwrap_or_default();
                        Ok(builder.reframe(
                            scene,
                            Reframe {
                                to: *to,
                                from: *from,
                                camera: moved,
                                fade_out,
                                dissolve,
                            },
                        ))
                    }
                }
            }
            PlaylistEntry { .. } => Err(invalid()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Toml {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("{path}: {source}")]
    Asset {
        path: PathBuf,
        source: svgoat::asset::AssetError,
    },
    #[error("theme: {0}")]
    Theme(#[from] svgoat::theme::ThemeError),
    #[error("playlist `{playlist}` names unknown scene `{scene}`")]
    UnknownScene { playlist: String, scene: String },
    #[error(
        "playlist `{playlist}`: scene `{scene}` takes a cut or a camera move of positive seconds with an optional easing, `to` and `from` framings and, after a framing, `fade-out` of positive seconds and, after `to`, a `dissolve`"
    )]
    Entrance { playlist: String, scene: String },
    #[error("playlist `{playlist}`: scene `{scene}` names unknown easing `{easing}`")]
    UnknownEasing {
        playlist: String,
        scene: String,
        easing: String,
    },
    #[error("no scene `{0}`")]
    NoScene(String),
    #[error("scene `{scene}` continues unknown scene `{continues}`")]
    UnknownPredecessor { scene: String, continues: String },
    #[error("scenes continue in a cycle: {0}")]
    Cycle(String),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0} build error(s)")]
    Failed(usize),
}

fn read(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|source| CliError::Io {
        path: path.to_owned(),
        source,
    })
}

fn parse_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, CliError> {
    toml::from_str(&read(path)?).map_err(|source| CliError::Toml {
        path: path.to_owned(),
        source,
    })
}

fn write(path: &Path, contents: impl AsRef<[u8]>) -> Result<(), CliError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CliError::Io {
            path: parent.to_owned(),
            source,
        })?;
    }
    fs::write(path, contents).map_err(|source| CliError::Io {
        path: path.to_owned(),
        source,
    })
}

/// File name of `path` without its extension.
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Files with `extension` in `directory`, sorted by name.
fn listing(directory: &Path, extension: &str) -> Result<Vec<PathBuf>, CliError> {
    let entries = fs::read_dir(directory).map_err(|source| CliError::Io {
        path: directory.to_owned(),
        source,
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|source| CliError::Io {
                path: directory.to_owned(),
                source,
            })?
            .path();
        if path.extension().is_some_and(|found| found == extension) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

struct Project {
    title: String,
    theme: Theme,
    values: Values,
    cast: Cast,
    registry: Registry,
    scenes: Vec<SceneSpec>,
    playlists: Vec<PlaylistSpec>,
}

fn load(project_path: &Path) -> Result<Project, CliError> {
    let base = project_path.parent().unwrap_or(Path::new("."));
    let project: ProjectFile = parse_toml(project_path)?;
    let theme = Theme::new(parse_toml::<ThemeSpec>(&base.join(&project.theme))?)?;
    let values = match &project.values {
        Some(path) => parse_toml(&base.join(path))?,
        None => Values::new(),
    };
    let cast = match &project.cast {
        Some(path) => parse_toml(&base.join(path))?,
        None => Cast::new(),
    };
    let mut registry = Registry::standard();
    if let Some(path) = &project.materials {
        for (name, material) in parse_toml::<BTreeMap<String, Material>>(&base.join(path))? {
            registry.register_material(name, material);
        }
    }
    if let Some(directory) = &project.assets {
        for path in listing(&base.join(directory), "svg")? {
            let asset = SvgAsset::parse(&read(&path)?).map_err(|source| CliError::Asset {
                path: path.clone(),
                source,
            })?;
            registry.register_asset(stem(&path), asset);
        }
    }
    if let Some(directory) = &project.animations {
        for path in listing(&base.join(directory), "toml")? {
            let composite: Composite = parse_toml(&path)?;
            registry.register_composite(stem(&path), composite);
        }
    }
    let mut scenes: Vec<SceneSpec> = listing(&base.join(&project.scenes), "toml")?
        .iter()
        .map(|path| parse_toml(path))
        .collect::<Result<_, _>>()?;
    if let Some(lights) = &project.lights {
        for scene in &mut scenes {
            if scene.continues.is_none() && scene.lights.is_none() {
                scene.lights = Some(lights.clone());
            }
        }
    }
    let playlists = match &project.playlists {
        Some(path) => parse_toml::<PlaylistsFile>(&base.join(path))?.playlists,
        None => Vec::new(),
    };
    Ok(Project {
        title: project.title.unwrap_or_else(|| "svgoat".to_owned()),
        theme,
        values,
        cast,
        registry,
        scenes,
        playlists,
    })
}

fn report(diagnostics: &[Diagnostic]) -> usize {
    for diagnostic in diagnostics {
        eprintln!("{diagnostic}");
    }
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Warning)
        .count()
}

/// Scene specs ordered so that each comes after the scene it continues.
fn build_order(scenes: &[SceneSpec]) -> Result<Vec<&SceneSpec>, CliError> {
    let by_id: BTreeMap<&str, &SceneSpec> =
        scenes.iter().map(|spec| (spec.id.as_str(), spec)).collect();
    let mut ordered = Vec::with_capacity(scenes.len());
    let mut placed = BTreeSet::new();
    for spec in scenes {
        let mut chain: Vec<&SceneSpec> = Vec::new();
        let mut current = spec;
        while !placed.contains(current.id.as_str()) {
            if let Some(start) = chain.iter().position(|link| link.id == current.id) {
                let cycle: Vec<String> = chain[start..]
                    .iter()
                    .chain([&current])
                    .map(|link| format!("`{}`", link.id))
                    .collect();
                return Err(CliError::Cycle(cycle.join(" → ")));
            }
            chain.push(current);
            let Some(continues) = &current.continues else {
                break;
            };
            current =
                by_id
                    .get(continues.as_str())
                    .ok_or_else(|| CliError::UnknownPredecessor {
                        scene: current.id.clone(),
                        continues: continues.clone(),
                    })?;
        }
        for link in chain.into_iter().rev() {
            placed.insert(link.id.as_str());
            ordered.push(link);
        }
    }
    Ok(ordered)
}

/// Built scenes and playlists of a project, with the warning count of building them.
struct Compiled {
    project: Project,
    manifest: Manifest,
    scenes: BTreeMap<String, Arc<StandardScene>>,
    sequences: Vec<Sequence>,
    warnings: usize,
}

fn compile(project_path: &Path) -> Result<Compiled, CliError> {
    let project = load(project_path)?;
    let mut warnings = 0;
    let mut errors = 0;
    let mut scenes: BTreeMap<String, Arc<StandardScene>> = BTreeMap::new();
    for spec in build_order(&project.scenes)? {
        let mut builder = SceneBuilder::from_spec(spec.clone(), &project.registry, &project.theme)
            .values(&project.values)
            .cast(&project.cast);
        if let Some(continues) = &spec.continues {
            let Some(previous) = scenes.get(continues) else {
                eprintln!(
                    "note: scene `{}` skipped, it continues `{continues}`",
                    spec.id
                );
                continue;
            };
            builder = builder.continues(previous);
        }
        match builder.build() {
            Ok(scene) => {
                warnings += report(&scene.diagnostics);
                scenes.insert(spec.id.clone(), Arc::new(scene.output));
            }
            Err(error) => {
                eprintln!("error: {error}");
                errors += 1;
            }
        }
    }
    let mut manifest = Manifest::new(&project.registry);
    for scene in scenes.values() {
        manifest.add_scene(scene.as_ref());
    }
    let mut sequences = Vec::new();
    for playlist in &project.playlists {
        let mut builder = SequenceBuilder::new(playlist.id.clone()).tolerance(STATE_TOLERANCE);
        for item in &playlist.scenes {
            let scene = scenes
                .get(item.scene())
                .ok_or_else(|| CliError::UnknownScene {
                    playlist: playlist.id.clone(),
                    scene: item.scene().to_owned(),
                })?;
            builder = item.append(builder, Arc::clone(scene) as Arc<dyn Scene>, &playlist.id)?;
        }
        match builder.build() {
            Ok(sequence) => {
                warnings += report(&sequence.diagnostics);
                manifest.add_playlist(&sequence.output);
                sequences.push(sequence.output);
            }
            Err(error) => {
                eprintln!("error: {error}");
                errors += 1;
            }
        }
    }
    if errors > 0 {
        return Err(CliError::Failed(errors));
    }
    Ok(Compiled {
        project,
        manifest,
        scenes,
        sequences,
        warnings,
    })
}

/// Rasterises the seam of every join whose states match and of every reframe, and warns where the
/// frames differ.
fn check_seams(compiled: &Compiled, renderer: &Renderer) -> Result<usize, CliError> {
    let mut warnings = 0;
    for sequence in &compiled.sequences {
        for (pair, join) in sequence.scenes().windows(2).zip(sequence.joins()) {
            let (outgoing, incoming) = (pair[0].as_ref(), pair[1].as_ref());
            let difference = match join {
                Join::Matched => renderer.seam_difference(outgoing, incoming, SEAM_WIDTH)?,
                Join::Reframe(reframe) => {
                    renderer.reframe_difference(outgoing, incoming, reframe, SEAM_WIDTH)?
                }
                Join::Cut | Join::Fade(_) | Join::Camera(_) => continue,
            };
            if difference > SEAM_TOLERANCE {
                eprintln!(
                    "warning[SeamDifference] {}: `{}` → `{}` last and first frames differ by {difference:.4}",
                    sequence.id(),
                    outgoing.id(),
                    incoming.id()
                );
                warnings += 1;
            }
        }
    }
    Ok(warnings)
}

fn write_outputs(compiled: &Compiled, out: &Path) -> Result<(), CliError> {
    let options = RenderCtx::default();
    for (id, scene) in &compiled.scenes {
        write(
            &out.join("scenes").join(format!("{id}.svg")),
            scene.render(&options).as_str(),
        )?;
    }
    for sequence in &compiled.sequences {
        let id = sequence.id();
        let scenes: Vec<&dyn Scene> = sequence.scenes().iter().map(AsRef::as_ref).collect();
        write(
            &out.join("playlists").join(format!("{id}.svg")),
            sequence.render(&options).as_str(),
        )?;
        write(
            &out.join("playlists").join(format!("{id}.json")),
            serde_json::to_string(&Playlist::from_sequence(sequence))?,
        )?;
        let title = format!("{} · {id}", compiled.project.title);
        let sheet = storyboard(
            &title,
            &scenes,
            &compiled.project.theme,
            &StoryboardOptions::default(),
        );
        write(
            &out.join("storyboards").join(format!("{id}.svg")),
            sheet.as_str(),
        )?;
    }
    write(&out.join("manifest.json"), compiled.manifest.to_json())
}

fn write_frames(
    compiled: &Compiled,
    renderer: &Renderer,
    scene_id: &str,
    out: &Path,
    fps: u32,
    width: u32,
) -> Result<(), CliError> {
    let scene = compiled
        .scenes
        .get(scene_id)
        .ok_or_else(|| CliError::NoScene(scene_id.to_owned()))?;
    for (index, frame) in renderer
        .frames(scene.as_ref(), &RenderCtx::default(), fps, width)?
        .enumerate()
    {
        write(&out.join(format!("{scene_id}-{index:05}.png")), frame?)?;
    }
    Ok(())
}

fn run(command: &Command) -> Result<usize, CliError> {
    let renderer = Renderer::new();
    match command {
        Command::Build {
            project,
            out,
            deny_warnings,
        } => {
            let compiled = compile(project)?;
            let warnings = compiled.warnings + check_seams(&compiled, &renderer)?;
            if !(*deny_warnings && warnings > 0) {
                write_outputs(&compiled, out)?;
            }
            Ok(warnings)
        }
        Command::Check { project, .. } => {
            let compiled = compile(project)?;
            Ok(compiled.warnings + check_seams(&compiled, &renderer)?)
        }
        Command::Frames {
            project,
            scene,
            out,
            fps,
            width,
        } => {
            let compiled = compile(project)?;
            write_frames(&compiled, &renderer, scene, out, *fps, *width)?;
            Ok(compiled.warnings)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let deny_warnings = matches!(
        cli.command,
        Command::Build {
            deny_warnings: true,
            ..
        } | Command::Check {
            deny_warnings: true,
            ..
        }
    );
    match run(&cli.command) {
        Ok(warnings) if deny_warnings && warnings > 0 => {
            eprintln!("error: {warnings} warning(s) denied");
            ExitCode::FAILURE
        }
        Ok(warnings) => {
            eprintln!("done, {warnings} warning(s)");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
