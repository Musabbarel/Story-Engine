//! `story-engine new system NAME DIR` writes a small working system file, `new game NAME DIR` a small whole game
//! (`templates/game/`, embedded).

use std::io::Write;
use std::path::{Path, PathBuf};

use story_engine::core::error::{self, EngineError};

/// Also compiled, linted and tested as a module of this crate, see `tests`.
const SYSTEM: &str = include_str!("../templates/system.rs");

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate", "do", "dyn", "else",
    "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "macro", "match", "mod",
    "move", "mut", "override", "priv", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true",
    "try", "type", "typeof", "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

fn check_name(what: &str, name: &str) -> Result<(), EngineError> {
    let ok = name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !KEYWORDS.contains(&name);
    if ok {
        return Ok(());
    }
    let limit = "snake_case, a letter first, at most 40 characters, not a Rust keyword";
    Err(EngineError::new(error::NEW_NAME_INVALID, what, format!("`{name}`"), limit))
}

fn camel(name: &str) -> String {
    name.split('_')
        .flat_map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(chars)
        })
        .collect()
}

fn render(name: &str) -> String {
    SYSTEM.replace("Example", &camel(name)).replace("example", name)
}

/// Writes `dir/name.rs`, never over an existing file, and returns the lines to show.
pub fn system(name: &str, dir: &Path) -> Result<String, EngineError> {
    check_name("new system", name)?;
    let path: PathBuf = dir.join(format!("{name}.rs"));
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::File::create_new(&path))
        .and_then(|mut f| f.write_all(render(name).as_bytes()));
    written.map_err(|e| {
        let at = path.display().to_string();
        EngineError::new(error::NEW_FILE_FAILED, &at, e.to_string(), "a new file in a writable folder")
    })?;
    let system = format!("{}System", camel(name));
    Ok(format!(
        "wrote {}\nadd:      mod {name};\nregister: scheduler.add_system({name}::{system})?;\n\
         world:    impl AsMut<{name}::{}State> for your world, holding a {}State::default()",
        path.display(),
        camel(name),
        camel(name)
    ))
}

/// Where a game's dependencies come from when no engine checkout is at hand.
const REPOSITORY: &str = "https://github.com/Musabbarel/Story-Engine";

macro_rules! files {
    ($($to:literal <= $from:expr),+ $(,)?) => { [$(($to, include_bytes!($from).as_slice())),+] };
}

macro_rules! same {
    ($($path:literal),+) => { files![$($path <= concat!("../templates/game/", $path)),+] };
}

/// The files of a new game. `{name}`, `{title}`, `{engine}` and `{engine_at}` are filled into the text ones.
fn game_files() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    let same = same![
        "AGENTS.md",
        "src/main.rs",
        "src/rules.rs",
        "src/play.rs",
        "data/input.ron",
        "data/stage.ron",
        "data/sounds.ron",
        "data/story/story.ron",
        "data/story/lang/en.ron",
        "data/items/cup.ron",
        "data/items/grenade.ron",
        "data/items/pistol.ron",
        "data/items/sword.ron",
        "data/explosives/grenade.ron",
        "data/effects/blast_dust.ron",
        "data/effects/dust_glass.ron",
        "data/effects/dust_wood.ron",
        "data/effects/explosion.ron",
        "data/effects/muzzle.ron",
        "data/effects/smoke.ron",
        "data/effects/spark.ron",
        "data/characters/hands.ron",
        "data/characters/person.ron",
        "data/npcs/guard.ron",
        "data/npcs/points.ron",
        "data/tables/materials.ron",
        "licenses/THIRD-PARTY.txt"
    ];
    let other = files![
        "Cargo.toml" <= "../templates/game/Cargo.toml.in",
        ".cargo/config.toml" <= "../../.cargo/config.toml",
        ".gitignore" <= "../templates/game/gitignore",
        "licenses/CC0-1.0.txt" <= "../../licenses/CC0-1.0.txt",
        "licenses/STORY-ENGINE.txt" <= "../../LICENSE",
        "assets/level.glb" <= "../../sample/starter/level.glb",
        "assets/hands.glb" <= "../../sample/starter/hands.glb",
        "assets/person.glb" <= "../../sample/starter/person.glb",
    ];
    same.into_iter().chain(other)
}

/// The engine checkout at or above `from`.
fn checkout(from: &Path) -> Option<PathBuf> {
    let is_engine = |dir: &&Path| {
        std::fs::read_to_string(dir.join("engine/Cargo.toml")).is_ok_and(|t| t.contains("name = \"story-engine\""))
            && dir.join("pack/Cargo.toml").is_file()
    };
    from.ancestors().find(is_engine).map(Path::to_owned)
}

/// Writes a whole game into `dir`, which must be empty or absent, and returns the lines to show. It depends on the
/// checkout found from the current folder or the running program, else on the main branch of the repository.
pub fn game(name: &str, dir: &Path) -> Result<String, EngineError> {
    let from = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    game_on(name, dir, from.iter().flatten().find_map(|p| checkout(p)).as_deref())
}

fn game_on(name: &str, dir: &Path, checkout: Option<&Path>) -> Result<String, EngineError> {
    check_name("new game", name)?;
    let failed = |path: &Path, got: String, limit: &str| {
        EngineError::new(error::NEW_FILE_FAILED, path.display().to_string(), got, limit)
    };
    match std::fs::read_dir(dir).map(|mut entries| entries.next().is_none()) {
        Ok(false) => return Err(failed(dir, "the folder is not empty".into(), "an empty or absent folder")),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(failed(dir, e.to_string(), "an empty or absent folder"));
        }
        _ => {}
    }
    let title: String = name
        .split('_')
        .map(|word| word[..word.len().min(1)].to_ascii_uppercase() + &word[word.len().min(1)..])
        .collect::<Vec<_>>()
        .join(" ");
    let (engine, engine_at) = match checkout {
        Some(root) => {
            let dep = |name: &str, folder: &str| format!("{name} = {{ path = {:?} }}", root.join(folder));
            let both = format!("{}\n{}", dep("story-engine", "engine"), dep("story-engine-pack", "pack"));
            (both, root.display().to_string())
        }
        None => {
            // Not a release tag: no released version has the kit yet. Cargo.lock then pins the commit.
            let dep = |name: &str| format!("{name} = {{ git = \"{REPOSITORY}\", branch = \"main\" }}");
            (format!("{}\n{}", dep("story-engine"), dep("story-engine-pack")), REPOSITORY.to_owned())
        }
    };
    let write = |to: &str, bytes: &[u8]| {
        let path = dir.join(to);
        std::fs::create_dir_all(path.parent().unwrap_or(dir))
            .and_then(|()| std::fs::File::create_new(&path))
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| failed(&path, e.to_string(), "a new file in a writable folder"))
    };
    let mut count = 0;
    for (to, bytes) in game_files() {
        // Models and licence texts are copied as they are.
        match std::str::from_utf8(bytes) {
            Ok(text) if !to.starts_with("licenses/") => {
                let text = text.replace("{name}", name).replace("{title}", &title);
                write(to, text.replace("{engine}", &engine).replace("{engine_at}", &engine_at).as_bytes())?;
            }
            _ => write(to, bytes)?,
        }
        count += 1;
    }
    // The versions the checkout was built and tested with, so the first build needs no newer ones.
    if let Some(lock) = checkout.and_then(|root| std::fs::read(root.join("Cargo.lock")).ok()) {
        write("Cargo.lock", &lock)?;
        count += 1;
    }
    Ok(format!(
        "wrote {count} files to {}\nengine:  {engine_at}\nplay:    cd {} && cargo run --release\n\
         then:    read AGENTS.md there",
        dir.display(),
        dir.display()
    ))
}

#[cfg(test)]
#[path = "../templates/system.rs"]
mod template;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_once_with_the_name_everywhere() {
        let dir = std::env::temp_dir().join(format!("story-engine-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let said = system("door_timer", &dir).unwrap();
        assert!(said.contains("scheduler.add_system(door_timer::DoorTimerSystem)?;"), "{said}");
        let text = std::fs::read_to_string(dir.join("door_timer.rs")).unwrap();
        assert!(text.contains("name: \"door_timer\"") && text.contains("struct DoorTimerState"));
        assert!(!text.contains("xample"));
        assert_eq!(system("door_timer", &dir).unwrap_err().info.code, "E0007");
        for bad in ["", "Door", "1a", "a-b", "fn", "../x"] {
            assert_eq!(system(bad, &dir).unwrap_err().info.code, "E0006", "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The workspace, and a fresh folder beside the test binary (on disk, not in /tmp).
    fn places(name: &str) -> (PathBuf, PathBuf) {
        let root = checkout(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("the engine checkout");
        let exe = std::env::current_exe().unwrap();
        (root, exe.with_file_name(format!("{name}-{}", std::process::id())))
    }

    #[test]
    fn writes_a_game_only_into_an_empty_folder() {
        let (root, dir) = places("new-game");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mine.txt"), "kept").unwrap();
        assert_eq!(game_on("night_shift", &dir, Some(&root)).unwrap_err().info.code, "E0007");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "something was written");
        assert_eq!(game_on("Night", &dir, Some(&root)).unwrap_err().info.code, "E0006");

        let new = dir.join("released");
        game_on("night_shift", &new, None).unwrap();
        let read = |file: &str| std::fs::read_to_string(new.join(file)).unwrap();
        assert!(read("Cargo.toml").contains(&format!("git = \"{REPOSITORY}\", branch = \"main\"")));
        assert!(read("data/stage.ron").contains("game: \"Night Shift\""));
        for (file, _) in game_files().filter(|(file, _)| !file.ends_with(".glb") && !file.contains("licenses/")) {
            let text = read(file);
            for left in ["{name}", "{title}", "{engine}", "{engine_at}"] {
                assert!(!text.contains(left), "{file}: {left}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `cargo test -p story-engine-cli -- --ignored generated_game`
    #[test]
    #[ignore = "builds the engine again, minutes"]
    fn generated_game_passes_its_own_test() {
        let (root, dir) = places("generated-game");
        game_on("generated", &dir, Some(&root)).unwrap();
        let status = std::process::Command::new(env!("CARGO"))
            .args(["test", "--offline", "--release"])
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(status.success(), "see {}", dir.display());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Every crate a game links, with the licence files it ships. `STORY_ENGINE_BLESS=1` writes the file anew.
    #[test]
    fn third_party_licences_cover_every_dependency() {
        let (root, _) = places("");
        let output = std::process::Command::new(env!("CARGO"))
            .args(["metadata", "--offline", "--format-version", "1"])
            .args(["--filter-platform", "x86_64-unknown-linux-gnu"])
            .args(["--filter-platform", "x86_64-pc-windows-msvc"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        let array = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
        let packages = array(&meta["packages"]);
        let nodes = array(&meta["resolve"]["nodes"]);
        let mut todo: Vec<String> = packages
            .iter()
            .filter(|p| ["story-engine", "story-engine-pack"].contains(&p["name"].as_str().unwrap_or("")))
            .map(|p| text(&p["id"]))
            .collect();
        let mut linked = std::collections::BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !linked.insert(id.clone()) {
                continue;
            }
            let node = nodes.iter().find(|n| text(&n["id"]) == id).expect("a node");
            for dep in array(&node["deps"]) {
                // Dev and build dependencies are not in the game.
                if array(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                    todo.push(text(&dep["pkg"]));
                }
            }
        }
        // Licence text -> the crates that ship it.
        let mut texts = std::collections::BTreeMap::<String, Vec<String>>::new();
        let mut list = std::collections::BTreeSet::new();
        for p in packages.iter().filter(|p| linked.contains(&text(&p["id"])) && !p["source"].is_null()) {
            let name = format!("{} {}", text(&p["name"]), text(&p["version"]));
            let manifest = PathBuf::from(text(&p["manifest_path"]));
            let authors: Vec<String> = array(&p["authors"]).iter().map(text).collect();
            list.insert(format!(
                "{name} | {} | {} | {}",
                text(&p["license"]),
                authors.join(", "),
                text(&p["repository"])
            ));
            for entry in std::fs::read_dir(manifest.parent().unwrap()).unwrap().flatten() {
                let file = entry.file_name().to_string_lossy().to_ascii_uppercase();
                let is_licence = ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"];
                if is_licence.iter().any(|l| file.starts_with(l)) && entry.path().is_file() {
                    let body = std::fs::read_to_string(entry.path()).unwrap().replace('\r', "");
                    let users = texts.entry(body.trim().to_owned()).or_default();
                    if !users.contains(&name) {
                        users.push(name.clone());
                    }
                }
            }
        }
        let font = std::fs::read_to_string(root.join("engine/src/ui/LICENSE")).unwrap().replace('\r', "");
        texts.entry(font.trim().to_owned()).or_default().push("DejaVu Sans (the font of the engine's UI)".into());
        let mut want = String::from(
            "Third-party components of a game on Story Engine. Ship this file with the game.\n\
             Components under the Mozilla Public License 2.0 (Symphonia) are used unchanged; their source code is at\n\
             the address beside their name and on https://crates.io.\n\n\
             == Components: name version | licence | authors | source ==\n\n",
        );
        for line in list {
            want.push_str(&line);
            want.push('\n');
        }
        for (body, mut users) in texts {
            users.sort();
            want.push_str(&format!("\n\n== Licence text of: {} ==\n\n{body}\n", users.join(", ")));
        }
        let want = want.lines().map(str::trim_end).collect::<Vec<_>>().join("\n") + "\n";
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/game/licenses/THIRD-PARTY.txt");
        if std::env::var_os("STORY_ENGINE_BLESS").is_some() {
            std::fs::write(&shipped, &want).unwrap();
        }
        let have = std::fs::read_to_string(&shipped).unwrap().replace('\r', "");
        assert!(have == want, "dependencies changed: STORY_ENGINE_BLESS=1 cargo test -p story-engine-cli third_party");
    }
}
