//! Command-line project compilation and diagnostics.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

struct ProjectDirectory(PathBuf);

impl ProjectDirectory {
    /// Copies the example into an isolated directory.
    fn new() -> Self {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "cli-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(directory.join("assets")).unwrap();
        fs::create_dir_all(directory.join("scenes")).unwrap();
        for file in [
            "project.toml",
            "theme.toml",
            "values.toml",
            "playlists.toml",
            "assets/flask.svg",
            "scenes/s1-pour.toml",
            "scenes/s2-mix.toml",
        ] {
            fs::copy(example_project().join(file), directory.join(file)).unwrap();
        }
        Self(directory)
    }

    /// Runs a command against the copied project.
    fn run(&self, command: &str, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_svgoat"))
            .current_dir(&self.0)
            .arg(command)
            .arg("project.toml")
            .args(arguments)
            .output()
            .unwrap()
    }

    /// Replaces text in a copied input.
    fn replace(&self, file: &str, original: &str, replacement: &str) {
        let path = self.0.join(file);
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains(original));
        fs::write(path, contents.replace(original, replacement)).unwrap();
    }
}

impl Drop for ProjectDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Returns the checked-in project directory.
fn example_project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/project")
}

/// Decodes the command's diagnostics.
fn diagnostics(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
}

/// Checks that a command failed with an actionable diagnostic.
fn assert_failure(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(1), "{}", diagnostics(output));
    assert!(
        diagnostics(output).contains(message),
        "{}",
        diagnostics(output)
    );
}

/// Checks the SVG document envelope.
fn assert_svg(contents: &str) {
    assert!(contents.starts_with("<svg"), "{contents}");
    assert!(contents.contains("xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(contents.ends_with("</svg>"));
}

#[test]
fn example_passes_strict_check() {
    let output = Command::new(env!("CARGO_BIN_EXE_svgoat"))
        .arg("check")
        .arg(example_project().join("project.toml"))
        .arg("--deny-warnings")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", diagnostics(&output));
    assert_eq!(diagnostics(&output), "done, 0 warning(s)\n");
}

#[test]
fn build_writes_scenes_playlist_storyboard_and_manifest() {
    let project = ProjectDirectory::new();
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    let identifiers: Vec<_> = manifest["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scene| scene["id"].as_str().unwrap())
        .collect();
    assert_eq!(identifiers, ["s1-pour", "s2-mix"]);
    assert_eq!(manifest["playlists"][0]["id"], "demo");
    assert_eq!(
        manifest["playlists"][0]["scenes"],
        json!(["s1-pour", "s2-mix"])
    );
    assert_eq!(manifest["playlists"][0]["fades"], json!([null]));
    for identifier in identifiers {
        let contents =
            fs::read_to_string(project.0.join(format!("output/scenes/{identifier}.svg"))).unwrap();
        assert_svg(&contents);
        assert!(contents.contains("@keyframes"));
    }
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["id"], "demo");
    assert_eq!(playlist["scenes"][0]["id"], "s1-pour");
    assert_eq!(playlist["scenes"][1]["id"], "s2-mix");
    for (scene, duration) in playlist["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .zip([7.0, 4.0])
    {
        assert_eq!(scene["duration"], duration);
        assert_svg(scene["svg"].as_str().unwrap());
    }
    assert_svg(&fs::read_to_string(project.0.join("output/playlists/demo.svg")).unwrap());
    let storyboard = fs::read_to_string(project.0.join("output/storyboards/demo.svg")).unwrap();
    assert_svg(&storyboard);
    assert!(storyboard.contains("svgoat synthetic project"));
    assert!(storyboard.contains("Fluid poured into the flask"));
}

#[test]
fn missing_values_warn_and_strict_build_leaves_no_outputs() {
    let project = ProjectDirectory::new();
    fs::write(project.0.join("values.toml"), "").unwrap();
    for command in ["check", "build"] {
        let arguments = if command == "build" {
            vec!["output"]
        } else {
            vec![]
        };
        let output = project.run(command, &arguments);
        assert!(output.status.success(), "{}", diagnostics(&output));
        assert!(diagnostics(&output).contains("warning[MissingValue]"));
        assert!(diagnostics(&output).contains("oven.temperature"));
        let strict_arguments = if command == "build" {
            vec!["strict-output", "--deny-warnings"]
        } else {
            vec!["--deny-warnings"]
        };
        assert_failure(
            &project.run(command, &strict_arguments),
            "warning(s) denied",
        );
    }
    let rendered = fs::read_to_string(project.0.join("output/scenes/s2-mix.svg")).unwrap();
    assert!(rendered.contains("— °C"));
    assert!(!project.0.join("strict-output").exists());
}

#[test]
fn one_scene_display_warns_about_mismatched_playlist_states() {
    let project = ProjectDirectory::new();
    let scene = project.0.join("scenes/s2-mix.toml");
    let mut contents = fs::read_to_string(&scene).unwrap();
    contents.push_str("\n[[displays]]\nkey = \"oven.temperature\"\nunit = \" °C\"\nstyle = \"lcd\"\nat = [30.0, 40.0]\n");
    fs::write(scene, contents).unwrap();
    let output = project.run("build", &["output"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    assert!(diagnostics(&output).contains("warning[StateMismatch]"));
    assert!(diagnostics(&output).contains("s1-pour"));
    assert!(diagnostics(&output).contains("s2-mix"));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert!(manifest["playlists"][0]["fades"][0].as_f64().unwrap() > 0.0);
    assert_failure(
        &project.run("check", &["--deny-warnings"]),
        "1 warning(s) denied",
    );
}

#[test]
fn missing_inputs_report_the_failing_path() {
    for missing in [
        "theme.toml",
        "values.toml",
        "playlists.toml",
        "assets",
        "scenes",
        "project.toml",
    ] {
        let project = ProjectDirectory::new();
        let path = project.0.join(missing);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
        let output = project.run("check", &[]);
        assert_failure(&output, missing);
        assert!(diagnostics(&output).contains("No such file or directory"));
    }
}

#[test]
fn malformed_toml_reports_the_source_file() {
    for file in [
        "project.toml",
        "theme.toml",
        "values.toml",
        "playlists.toml",
        "scenes/s1-pour.toml",
    ] {
        let project = ProjectDirectory::new();
        fs::write(project.0.join(file), "broken = [").unwrap();
        let output = project.run("check", &[]);
        assert_failure(&output, file);
        assert!(diagnostics(&output).contains("TOML parse error"));
    }
}

#[test]
fn unknown_scene_keys_are_refused_by_name() {
    let display = "[[displays]]\nkey = \"oven.temperature\"\nstyle = \"lcd\"\nat = [30.0, 40.0]\n";
    let scene = "scenes/s2-mix.toml";
    for (original, replacement, named) in [
        (
            "[[displays]]",
            "[[placeholders]]",
            "unknown field `placeholders`",
        ),
        (
            "style = \"lcd\"",
            "display = \"lcd\"",
            "unknown field `display`",
        ),
        (
            "{ value = \"oven",
            "{ placeholder = \"oven",
            "{ placeholder = \"oven.temperature\"",
        ),
    ] {
        let project = ProjectDirectory::new();
        let path = project.0.join(scene);
        let contents = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{contents}\n{display}")).unwrap();
        project.replace(scene, original, replacement);
        let output = project.run("check", &[]);
        assert_failure(&output, scene);
        assert_failure(&output, named);
    }
}

#[test]
fn unknown_assets_and_playlist_scenes_fail_builds() {
    let project = ProjectDirectory::new();
    project.replace(
        "scenes/s1-pour.toml",
        "drawing = \"bottle\"",
        "drawing = \"absent-asset\"",
    );
    fs::write(project.0.join("playlists.toml"), "").unwrap();
    let output = project.run("build", &["output"]);
    assert_failure(&output, "scene `s1-pour`: unknown asset `absent-asset`");
    assert!(diagnostics(&output).contains("1 build error(s)"));
    assert!(!project.0.join("output").exists());

    let project = ProjectDirectory::new();
    project.replace("playlists.toml", "s2-mix", "absent-scene");
    assert_failure(
        &project.run("check", &[]),
        "playlist `demo` names unknown scene `absent-scene`",
    );
}

#[test]
fn invalid_assets_and_unwritable_outputs_fail_with_paths() {
    let project = ProjectDirectory::new();
    fs::write(project.0.join("assets/flask.svg"), "<svg>").unwrap();
    assert_failure(&project.run("check", &[]), "assets/flask.svg");

    let project = ProjectDirectory::new();
    fs::write(project.0.join("output"), "occupied").unwrap();
    assert_failure(&project.run("build", &["output"]), "output/scenes");
    assert_eq!(
        fs::read_to_string(project.0.join("output")).unwrap(),
        "occupied"
    );
}

#[test]
fn assets_with_active_content_fail_listing_each_offence() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("assets/flask.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g><script>alert(1)</script></g><rect width="10" height="10" onload="alert(2)"/></svg>"#,
    )
    .unwrap();
    let output = project.run("check", &[]);
    assert_failure(&output, "assets/flask.svg");
    let reported = diagnostics(&output);
    assert!(
        reported.contains("svg/g/script: element `script` is not allowed")
            && reported.contains("svg/rect: attribute `onload` is not allowed"),
        "{reported}"
    );
}

#[test]
fn frames_writes_numbered_pngs_at_requested_resolution() {
    let project = ProjectDirectory::new();
    let output = project.run(
        "frames",
        &["s1-pour", "frames", "--fps", "1", "--width", "48"],
    );
    assert!(output.status.success(), "{}", diagnostics(&output));
    let mut names: Vec<_> = fs::read_dir(project.0.join("frames"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "s1-pour-00000.png",
            "s1-pour-00001.png",
            "s1-pour-00002.png",
            "s1-pour-00003.png",
            "s1-pour-00004.png",
            "s1-pour-00005.png",
            "s1-pour-00006.png"
        ]
    );
    for name in names {
        let contents = fs::read(project.0.join("frames").join(name)).unwrap();
        assert_eq!(&contents[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&contents[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(contents[16..20].try_into().unwrap()), 48);
        assert_eq!(u32::from_be_bytes(contents[20..24].try_into().unwrap()), 27);
    }
}

#[test]
fn frames_rejects_unknown_scenes_and_zero_dimensions() {
    let project = ProjectDirectory::new();
    assert_failure(
        &project.run("frames", &["absent-scene", "frames"]),
        "no scene `absent-scene`",
    );
    for (arguments, message) in [
        (
            ["s1-pour", "frames", "--fps", "0"],
            "frame rate must be positive",
        ),
        (
            ["s1-pour", "frames", "--width", "0"],
            "invalid raster dimensions",
        ),
    ] {
        assert_failure(&project.run("frames", &arguments), message);
    }
    assert!(!project.0.join("frames").exists());
}

#[test]
fn playlist_rejects_incompatible_view_boxes() {
    let project = ProjectDirectory::new();
    project.replace("scenes/s2-mix.toml", "width = 480.0", "width = 960.0");
    assert_failure(
        &project.run("check", &[]),
        "`s2-mix` uses a different viewBox than `s1-pour`",
    );
    assert_failure(
        &project.run("build", &["output", "--deny-warnings"]),
        "`s2-mix` uses a different viewBox than `s1-pour`",
    );
    assert!(!project.0.join("output").exists());
}

#[test]
fn project_without_optional_files_builds_standard_assets() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("project.toml"),
        "theme = \"theme.toml\"\nscenes = \"scenes\"\n",
    )
    .unwrap();
    fs::remove_dir_all(project.0.join("scenes")).unwrap();
    fs::create_dir(project.0.join("scenes")).unwrap();
    fs::write(
        project.0.join("scenes/minimal.toml"),
        "id = \"minimal\"\nview_box = { x = 0.0, y = 0.0, width = 480.0, height = 270.0 }\nduration = 1.0\n[[instances]]\nid = \"vessel\"\ndrawing = \"bottle\"\nat = [140.0, 230.0]\nslots = { liquid = \"fluid\" }\n[[steps]]\nanimation = \"hold\"\ntargets = []\nstart = 0.0\nend = 1.0\n",
    )
    .unwrap();
    fs::write(project.0.join("scenes/ignored.txt"), "not a scene").unwrap();
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["scenes"][0]["id"], "minimal");
    assert_eq!(manifest["scenes"][0]["assets_used"], json!(["bottle"]));
    assert_eq!(manifest["playlists"], json!([]));
    assert_svg(&fs::read_to_string(project.0.join("output/scenes/minimal.svg")).unwrap());
}

#[test]
fn project_lights_shine_in_scenes_that_state_none() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("project.toml"),
        "theme = \"theme.toml\"\nscenes = \"scenes\"\n[[lights]]\nid = \"sun\"\nfrom = [-1.0, -1.0]\nstrength = 0.5\n",
    )
    .unwrap();
    fs::remove_dir_all(project.0.join("scenes")).unwrap();
    fs::create_dir(project.0.join("scenes")).unwrap();
    let scene = |id: &str, lights: &str| {
        fs::write(
            project.0.join(format!("scenes/{id}.toml")),
            format!("id = \"{id}\"\nview_box = {{ x = 0.0, y = 0.0, width = 480.0, height = 270.0 }}\nduration = 1.0\n{lights}[[instances]]\nid = \"vessel\"\ndrawing = \"bottle\"\nat = [140.0, 230.0]\nslots = {{ liquid = \"fluid\" }}\n"),
        )
        .unwrap();
    };
    scene("unlit", "");
    scene("lamp", "[[lights]]\nid = \"lamp\"\nat = [10.0, 10.0]\n");
    let output = project.run("build", &["output"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    let lights = |id: &str| {
        manifest["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|scene| scene["id"] == id)
            .unwrap()["entry"]["lights"]
            .clone()
    };
    assert_eq!(lights("unlit")["sun"]["strength"], 0.5);
    assert_eq!(lights("lamp")["sun"], Value::Null);
    assert_eq!(lights("lamp")["lamp"]["strength"], 1.0);
}

#[test]
fn output_file_collision_reports_destination() {
    let project = ProjectDirectory::new();
    fs::create_dir_all(project.0.join("output/scenes/s1-pour.svg")).unwrap();
    assert_failure(
        &project.run("build", &["output"]),
        "output/scenes/s1-pour.svg",
    );
    assert!(!project.0.join("output/manifest.json").exists());
}

#[test]
fn visually_different_frames_warn_even_when_states_join() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("assets/flask.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 270"><g id="part-panel"><rect width="480" height="270" fill="white"/></g><circle id="anchor-origin" cx="0" cy="0" r="1"/></svg>"#,
    )
    .unwrap();
    for (identifier, opacity) in [("s1-pour", 1.0), ("s2-mix", 0.99)] {
        fs::write(
            project.0.join(format!("scenes/{identifier}.toml")),
            format!(
                "id = \"{identifier}\"\nview_box = {{ x = 0.0, y = 0.0, width = 480.0, height = 270.0 }}\nduration = 1.0\n[[instances]]\nid = \"panel\"\ndrawing = \"flask\"\nat = [0.0, 0.0]\nparts = {{ panel = {{ opacity = {opacity} }} }}\n[[steps]]\nanimation = \"hold\"\ntargets = []\nstart = 0.0\nend = 1.0\n"
            ),
        )
        .unwrap();
    }
    let output = project.run("check", &[]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    assert!(
        diagnostics(&output).contains(
            "warning[SeamDifference] demo: `s1-pour` → `s2-mix` last and first frames differ"
        ),
        "{}",
        diagnostics(&output),
    );
    assert!(!diagnostics(&output).contains("StateMismatch"));
    assert!(diagnostics(&output).contains("done, 1 warning(s)"));
    assert_failure(
        &project.run("check", &["--deny-warnings"]),
        "1 warning(s) denied",
    );
    assert_failure(
        &project.run("build", &["output", "--deny-warnings"]),
        "1 warning(s) denied",
    );
    assert!(!project.0.join("output").exists());

    project.replace(
        "playlists.toml",
        "\"s2-mix\"",
        "{ scene = \"s2-mix\", cut = true }",
    );
    let output = project.run("check", &["--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    assert_eq!(diagnostics(&output), "done, 0 warning(s)\n");
}

#[test]
fn cut_entries_join_mismatched_scenes_under_deny_warnings() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("playlists.toml"),
        "[[playlist]]\nid = \"demo\"\nscenes = [\"s1-pour\", { scene = \"s1-pour\", cut = true }, \"s2-mix\"]\n",
    )
    .unwrap();
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["playlists"][0]["cuts"], json!([true, false]));
    assert_eq!(manifest["playlists"][0]["fades"], json!([null, null]));
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"], json!({ "kind": "cut" }));

    project.replace("playlists.toml", "cut = true", "cut = false");
    assert_failure(
        &project.run("check", &["--deny-warnings"]),
        "`s1-pour` → `s1-pour` do not join",
    );
}

#[test]
fn fade_out_without_framing_reports_the_missing_framing() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("playlists.toml"),
        "[[playlist]]\nid = \"demo\"\nscenes = [\"s1-pour\", { scene = \"s2-mix\", camera = 1.0, fade-out = { instances = [\"bottle\"], seconds = 0.5 } }]\n",
    )
    .unwrap();
    assert_failure(
        &project.run("check", &[]),
        "a reframe needs a `to` or a `from` framing",
    );
}

#[test]
fn continuations_build_after_their_predecessor_and_cycles_fail() {
    let project = ProjectDirectory::new();
    fs::write(
        project.0.join("scenes/s0-rest.toml"),
        "id = \"s0-rest\"\ncontinues = \"s2-mix\"\nremove = [\"bottle\"]\nview_box = { x = 0.0, y = 0.0, width = 480.0, height = 270.0 }\nduration = 1.0\n",
    )
    .unwrap();
    let output = project.run("build", &["output"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    let rest = manifest["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scene| scene["id"] == "s0-rest")
        .unwrap();
    let mix = manifest["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scene| scene["id"] == "s2-mix")
        .unwrap();
    let mut entry = rest["entry"]["instances"]["flask"].clone();
    let mut exit = mix["exit"]["instances"]["flask"].clone();
    assert_eq!(
        (entry["layer"].take(), exit["layer"].take()),
        (json!(0), json!(1))
    );
    assert_eq!(entry, exit);
    assert!(rest["entry"]["instances"].get("bottle").is_none());

    project.replace("scenes/s0-rest.toml", "s2-mix", "s9-absent");
    assert_failure(
        &project.run("check", &[]),
        "scene `s0-rest` continues unknown scene `s9-absent`",
    );
    project.replace("scenes/s0-rest.toml", "s9-absent", "s2-mix");
    project.replace(
        "scenes/s1-pour.toml",
        "id = \"s1-pour\"",
        "id = \"s1-pour\"\ncontinues = \"s0-rest\"",
    );
    assert_failure(
        &project.run("check", &[]),
        "scenes continue in a cycle: `s0-rest` → `s2-mix` → `s1-pour` → `s0-rest`",
    );
}

#[test]
fn continuation_of_a_failed_scene_is_skipped_without_a_second_error() {
    let project = ProjectDirectory::new();
    project.replace(
        "scenes/s1-pour.toml",
        "drawing = \"bottle\"",
        "drawing = \"absent-asset\"",
    );
    fs::write(project.0.join("playlists.toml"), "").unwrap();
    let output = project.run("build", &["output"]);
    assert_failure(
        &output,
        "note: scene `s2-mix` skipped, it continues `s1-pour`",
    );
    assert!(diagnostics(&output).contains("1 build error(s)"));
}

#[test]
fn project_animations_register_composites_by_file_name() {
    let project = ProjectDirectory::new();
    project.replace(
        "project.toml",
        "scenes = \"scenes\"",
        "animations = \"animations\"\nscenes = \"scenes\"",
    );
    fs::create_dir(project.0.join("animations")).unwrap();
    fs::write(
        project.0.join("animations/decant.toml"),
        "roles = [\"source\", \"destination\"]\nbeats = 8.0\n[[steps]]\nanimation = \"pour\"\nroles = [\"source\", \"destination\"]\nstart = 0.0\nend = 8.0\n[[steps]]\nanimation = \"confirm\"\nroles = [\"destination\"]\nstart = 6.0\nend = 8.0\n",
    )
    .unwrap();
    fs::write(project.0.join("animations/notes.txt"), "not an animation").unwrap();
    project.replace(
        "scenes/s1-pour.toml",
        "animation = \"pour\"",
        "animation = \"decant\"",
    );
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert!(
        manifest["scenes"][0]["assets_used"]
            .as_array()
            .unwrap()
            .contains(&json!("check-mark")),
        "{manifest}"
    );
    fs::write(project.0.join("animations/decant.toml"), "roles = []\n").unwrap();
    assert_failure(&project.run("build", &["output"]), "animations/decant.toml");
}

#[test]
fn camera_entries_move_the_framing_between_playlist_scenes() {
    let project = ProjectDirectory::new();
    project.replace(
        "scenes/s2-mix.toml",
        "duration = 4.0\n",
        "duration = 4.0\ncamera = { target = \"flask\", zoom = 1.5 }\n",
    );
    project.replace(
        "playlists.toml",
        "\"s2-mix\"",
        "{ scene = \"s2-mix\", camera = 0.5 }",
    );
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["playlists"][0]["cameras"], json!([0.5]));
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["kind"], "camera");
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 0.5);
    let smooth = playlist["scenes"][1]["entrance"]["svg"].clone();
    let eased = "{ scene = \"s2-mix\", camera = 0.5, easing = \"bezier(0.65,0,0.35,1)\" }";
    project.replace(
        "playlists.toml",
        "{ scene = \"s2-mix\", camera = 0.5 }",
        eased,
    );
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_ne!(playlist["scenes"][1]["entrance"]["svg"], smooth);
    project.replace(
        "playlists.toml",
        eased,
        "{ scene = \"s2-mix\", camera = 0.5, easing = \"wobbly\" }",
    );
    assert_failure(
        &project.run("build", &["output"]),
        "playlist `demo`: scene `s2-mix` names unknown easing `wobbly`",
    );
    project.replace(
        "playlists.toml",
        "{ scene = \"s2-mix\", camera = 0.5, easing = \"wobbly\" }",
        "{ scene = \"s2-mix\", camera = 0.5 }",
    );
    for entry in [
        "{ scene = \"s2-mix\", camera = 0.5, cut = true }",
        "{ scene = \"s2-mix\", camera = -1.0 }",
        "{ scene = \"s2-mix\", camera = 1e20 }",
        "{ scene = \"s2-mix\", easing = \"linear\" }",
        "{ scene = \"s2-mix\", cut = true, easing = \"linear\" }",
    ] {
        project.replace(
            "playlists.toml",
            "{ scene = \"s2-mix\", camera = 0.5 }",
            entry,
        );
        assert_failure(
            &project.run("build", &["output"]),
            "playlist `demo`: scene `s2-mix` takes a cut or a camera move of positive seconds with an optional easing, `to` and `from` framings and, after a framing, `fade-out` of positive seconds and, after `to`, a `dissolve`",
        );
        project.replace(
            "playlists.toml",
            entry,
            "{ scene = \"s2-mix\", camera = 0.5 }",
        );
    }
}

#[test]
fn reframe_entries_switch_through_their_framing_and_compare_the_pixels() {
    let project = ProjectDirectory::new();
    let whole = "{ scene = \"s2-mix\", camera = 0.5, from = { x = 240.0, y = 135.0, zoom = 1.0 } }";
    project.replace("playlists.toml", "\"s2-mix\"", whole);
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["playlists"][0]["reframes"],
        json!([{ "to": null, "from": { "x": 240.0, "y": 135.0, "zoom": 1.0 }, "camera": 0.5, "fade_out": [], "fade_out_seconds": 0.0, "dissolve": { "fade_in": null, "fade_out": [] } }])
    );
    assert_eq!(manifest["playlists"][0]["cameras"], json!([null]));
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["kind"], "reframe");
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 0.5);

    let closer = whole.replace("zoom = 1.0", "zoom = 1.2");
    project.replace("playlists.toml", whole, &closer);
    let output = project.run("check", &[]);
    assert!(
        diagnostics(&output).contains(
            "warning[SeamDifference] demo: `s1-pour` → `s2-mix` last and first frames differ by"
        ),
        "{}",
        diagnostics(&output)
    );
    project.replace("playlists.toml", &closer, whole);

    let faded = format!(
        "{}, fade-out = {{ instances = [\"bottle\"], seconds = 0.2, easing = \"bezier(0.37,0,0.63,1)\" }} }}",
        whole.strip_suffix(" }").unwrap()
    );
    project.replace("playlists.toml", whole, &faded);
    let output = project.run("build", &["output"]);
    assert!(
        diagnostics(&output).contains("warning[SeamDifference]"),
        "{}",
        diagnostics(&output)
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["playlists"][0]["reframes"][0]["fade_out"],
        json!(["bottle"])
    );
    assert_eq!(
        manifest["playlists"][0]["reframes"][0]["fade_out_seconds"],
        0.2
    );
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 0.7);

    let ghost = faded.replace("\"bottle\"", "\"ghost\"");
    project.replace("playlists.toml", &faded, &ghost);
    assert_failure(
        &project.run("check", &[]),
        "`s1-pour` → `s2-mix`: fade-out names `ghost`, which `s1-pour` does not end with",
    );
    project.replace("playlists.toml", &ghost, whole);

    let invalid = "playlist `demo`: scene `s2-mix` takes a cut or a camera move";
    for (entry, message) in [
        (
            "{ scene = \"s2-mix\", camera = 0.5, fade-out = { instances = [\"bottle\"], seconds = 0.2 } }",
            "a reframe needs a `to` or a `from` framing",
        ),
        (
            "{ scene = \"s2-mix\", camera = 0.5, from = { x = 240.0, y = 135.0, zoom = 1.0 }, fade-out = { instances = [\"bottle\"], seconds = 0.0 } }",
            invalid,
        ),
        (
            "{ scene = \"s2-mix\", cut = true, from = { x = 240.0, y = 135.0, zoom = 1.0 } }",
            invalid,
        ),
        (
            "{ scene = \"s2-mix\", from = { x = 240.0, y = 135.0, zoom = 1.0 } }",
            invalid,
        ),
    ] {
        project.replace("playlists.toml", whole, entry);
        assert_failure(&project.run("check", &[]), message);
        project.replace("playlists.toml", entry, whole);
    }
    let zero = whole.replace("zoom = 1.0", "zoom = 0.0");
    project.replace("playlists.toml", whole, &zero);
    assert_failure(
        &project.run("check", &[]),
        "`s1-pour` → `s2-mix`: framing (240.0, 135.0) ×0.00 needs a finite centre and a positive zoom",
    );
}

#[test]
fn closing_reframe_entries_move_over_the_outgoing_scene_and_compare_the_pixels() {
    let project = ProjectDirectory::new();
    let whole = "{ scene = \"s2-mix\", camera = 0.5, to = { x = 240.0, y = 135.0, zoom = 1.0 } }";
    project.replace("playlists.toml", "\"s2-mix\"", whole);
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["playlists"][0]["reframes"],
        json!([{ "to": { "x": 240.0, "y": 135.0, "zoom": 1.0 }, "from": null, "camera": 0.5, "fade_out": [], "fade_out_seconds": 0.0, "dissolve": { "fade_in": null, "fade_out": [] } }])
    );
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["kind"], "reframe");
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 0.5);

    let closer = whole.replace("zoom = 1.0", "zoom = 1.2");
    project.replace("playlists.toml", whole, &closer);
    let output = project.run("check", &[]);
    assert!(
        diagnostics(&output).contains(
            "warning[SeamDifference] demo: `s1-pour` → `s2-mix` last and first frames differ by"
        ),
        "{}",
        diagnostics(&output)
    );
    project.replace("playlists.toml", &closer, whole);

    let both = format!(
        "{}, from = {{ x = 240.0, y = 135.0, zoom = 1.0 }} }}",
        whole.strip_suffix(" }").unwrap()
    );
    project.replace("playlists.toml", whole, &both);
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 1.0);
    project.replace("playlists.toml", &both, whole);

    for entry in [
        "{ scene = \"s2-mix\", cut = true, to = { x = 240.0, y = 135.0, zoom = 1.0 } }",
        "{ scene = \"s2-mix\", to = { x = 240.0, y = 135.0, zoom = 1.0 } }",
    ] {
        project.replace("playlists.toml", whole, entry);
        assert_failure(
            &project.run("check", &[]),
            "playlist `demo`: scene `s2-mix` takes a cut or a camera move",
        );
        project.replace("playlists.toml", entry, whole);
    }
}

#[test]
fn dissolve_entries_fade_while_the_camera_moves_and_warn_of_what_they_leave_on_screen() {
    let project = ProjectDirectory::new();
    let framing = "camera = 0.5, to = { x = 240.0, y = 135.0, zoom = 1.0 }";
    let fades = "fade-in = { start = 0.0, end = 0.25, easing = \"linear\" }, fade-out = [{ instances = [\"bottle\", \"flask\"], start = 0.25, end = 0.5 }]";
    let entry = format!("{{ scene = \"s2-mix\", {framing}, dissolve = {{ {fades} }} }}");
    project.replace("playlists.toml", "\"s2-mix\"", &entry);
    let output = project.run("build", &["output", "--deny-warnings"]);
    assert!(output.status.success(), "{}", diagnostics(&output));
    let manifest: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["playlists"][0]["reframes"][0]["dissolve"],
        json!({
            "fade_in": { "start": 0.0, "end": 0.25 },
            "fade_out": [{ "instances": ["bottle", "flask"], "start": 0.25, "end": 0.5 }]
        })
    );
    let playlist: Value =
        serde_json::from_slice(&fs::read(project.0.join("output/playlists/demo.json")).unwrap())
            .unwrap();
    assert_eq!(playlist["scenes"][1]["entrance"]["duration"], 0.5);

    let leaving = entry.replace("[\"bottle\", \"flask\"]", "[\"bottle\"]");
    project.replace("playlists.toml", &entry, &leaving);
    let output = project.run("check", &[]);
    assert!(
        diagnostics(&output).contains("warning[StillOnScreen] s1-pour→s2-mix flask:"),
        "{}",
        diagnostics(&output)
    );
    project.replace("playlists.toml", &leaving, &entry);

    let unframed = entry.replace("to = {", "from = {");
    project.replace("playlists.toml", &entry, &unframed);
    assert_failure(
        &project.run("check", &[]),
        "`s1-pour` → `s2-mix`: a dissolve needs a `to` framing",
    );
    project.replace("playlists.toml", &unframed, &entry);

    for (original, early) in [
        ("start = 0.25", "start = -0.25"),
        ("start = 0.0", "start = -0.1"),
    ] {
        let early = entry.replace(original, early);
        project.replace("playlists.toml", &entry, &early);
        assert_failure(
            &project.run("check", &[]),
            "playlist `demo`: scene `s2-mix` takes a cut or a camera move",
        );
        project.replace("playlists.toml", &early, &entry);
    }
}

#[test]
fn strict_check_reports_every_playlist_warning() {
    let project = ProjectDirectory::new();
    project.replace(
        "playlists.toml",
        r#"scenes = ["s1-pour", "s2-mix"]"#,
        r#"scenes = ["s2-mix", "s1-pour", "s2-mix", "s1-pour"]"#,
    );
    let output = project.run("check", &["--deny-warnings"]);
    let loose = project.run("check", &[]);
    assert!(!output.status.success());
    assert_eq!(
        diagnostics(&output).matches("StateMismatch").count(),
        diagnostics(&loose).matches("StateMismatch").count()
    );
}

#[test]
fn a_cast_file_fills_the_placeholders_of_a_project() {
    let project = ProjectDirectory::new();
    let plain = project.run("build", &["plain"]);
    assert!(plain.status.success(), "{}", diagnostics(&plain));
    project.replace(
        "scenes/s1-pour.toml",
        "drawing = \"flask\"",
        "placeholder = \"container\"",
    );
    let unfilled = project.run("check", &[]);
    assert_failure(&unfilled, "the cast fills no `container`");
    project.replace("project.toml", "assets =", "cast = \"cast.toml\"\nassets =");
    fs::write(
        project.0.join("cast.toml"),
        "[container]\ndrawing = \"flask\"\nviews = { above = \"dot\" }\n",
    )
    .unwrap();
    let filled = project.run("build", &["filled"]);
    assert!(filled.status.success(), "{}", diagnostics(&filled));
    for scene in ["s1-pour", "s2-mix"] {
        let read = |out: &str| fs::read(project.0.join(format!("{out}/scenes/{scene}.svg")));
        assert_eq!(read("plain").unwrap(), read("filled").unwrap(), "{scene}");
    }
}

#[test]
fn a_materials_file_says_what_the_drawings_of_a_project_are_made_of() {
    let project = ProjectDirectory::new();
    project.replace("assets/flask.svg", "<svg ", "<svg data-material=\"glass\" ");
    project.replace(
        "project.toml",
        "assets =",
        "cast = \"cast.toml\"\nmaterials = \"materials.toml\"\nassets =",
    );
    fs::write(
        project.0.join("cast.toml"),
        "[container]\ndrawing = \"flask\"\n",
    )
    .unwrap();
    fs::write(
        project.0.join("scenes/s9-stand.toml"),
        "id = \"s9-stand\"\nduration = 1.0\nview_box = { x = 0, y = 0, width = 400, height = 300 }\n\n[[instances]]\nid = \"block\"\ndrawing = \"flask\"\nat = [200, 200]\nmechanics = { material = \"container\" }\n",
    )
    .unwrap();
    let materials = project.0.join("materials.toml");
    fs::write(&materials, "[steel]\ndensity = 8.0\n").unwrap();
    let unknown = project.run("check", &[]);
    assert_failure(&unknown, "material `glass` of `flask` is not registered");
    fs::write(&materials, "[glass]\ndensity = 2.5\n").unwrap();
    let known = project.run("check", &[]);
    assert!(known.status.success(), "{}", diagnostics(&known));
}
