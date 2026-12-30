//! `story-engine new system NAME DIR`: writes a small working system file.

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

fn check_name(name: &str) -> Result<(), EngineError> {
    let ok = name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !KEYWORDS.contains(&name);
    if ok {
        return Ok(());
    }
    let limit = "snake_case, a letter first, at most 40 characters, not a Rust keyword";
    Err(EngineError::new(error::NEW_NAME_INVALID, "new system", format!("`{name}`"), limit))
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
    check_name(name)?;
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
}
