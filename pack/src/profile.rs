use std::path::Path;
use story_engine::core::error::{self, EngineError};

use crate::checks::{MAX_DETAIL_TEXTURE, MAX_TEXTURE, TRIANGLE_BUDGETS, closest};

pub const FILE: &str = "asset-profile.ron";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Retro,
    Detailed,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Retro => "retro",
            Self::Detailed => "detailed",
        }
    }

    pub fn triangles(self, kind: &str) -> usize {
        match (self, kind) {
            (Self::Detailed, "character" | "building") => 8000,
            (Self::Detailed, "hands") => 6000,
            (Self::Detailed, "plant" | "prop") => 2500,
            _ => TRIANGLE_BUDGETS.iter().find(|b| b.0 == kind).map_or(800, |b| b.1),
        }
    }

    pub fn texture(self, detail: bool) -> u32 {
        match (self, detail) {
            (Self::Retro, false) => MAX_TEXTURE,
            (Self::Detailed, true) => 1024,
            _ => MAX_DETAIL_TEXTURE,
        }
    }

    /// Nearest ancestor of the model wins, independent of the working directory.
    pub fn for_model(input: &Path) -> Result<Self, EngineError> {
        let Ok(path) = input.canonicalize() else { return Ok(Self::Retro) };
        for dir in path.ancestors().skip(1) {
            let file = dir.join(FILE);
            match std::fs::read_to_string(&file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => return Self::parse(&file, result),
            }
        }
        Ok(Self::Retro)
    }

    pub fn read(path: &Path) -> Result<Self, EngineError> {
        Self::parse(path, std::fs::read_to_string(path))
    }

    fn parse(path: &Path, data: std::io::Result<String>) -> Result<Self, EngineError> {
        let invalid = |value: String, limit: String| {
            EngineError::new(error::ASSET_PROFILE, path.display().to_string(), value, limit)
        };
        let want = r#"a RON string "retro" or "detailed""#;
        let data = data.map_err(|e| invalid(e.to_string(), want.into()))?;
        let name: String = ron::from_str(&data).map_err(|_| {
            let raw = data.trim();
            invalid(raw.into(), format!("{want}, closest: {}", closest(raw, &["retro", "detailed"])))
        })?;
        match name.as_str() {
            "retro" => Ok(Self::Retro),
            "detailed" => Ok(Self::Detailed),
            _ => Err(invalid(name.clone(), format!("{want}, closest: {}", closest(&name, &["retro", "detailed"])))),
        }
    }
}
