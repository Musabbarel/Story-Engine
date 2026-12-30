//! Story system: flags, triggers, interaction, dialogue, sequences, subtitles, localisation,
//! saves and headless playthroughs, all from RON data. Logic only; see docs/ai/story.md.

mod data;
mod load;
mod play;
mod run;
mod save;
mod subtitle;

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;

use crate::core::error::Errors;

pub use data::StoryConfig;
pub use load::Space;
pub use play::{Command, play};
pub use run::{ChoiceView, Input, InteractionSave, Story, StoryEvent};
pub use save::{SAVE_VERSION, SaveState};
pub use subtitle::wrap as wrap_subtitle;

impl Story {
    /// Loads `dir/*.ron` and `dir/lang/<code>.ron`. Reports every problem at once.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Story, Errors> {
        let files = load::read_dir(dir.as_ref())?;
        let refs: Vec<(&str, &str)> = files.iter().map(|f| (f.0.as_str(), f.1.as_str())).collect();
        Story::from_sources(&refs)
    }

    /// Like `load_dir`, from `(file name, content)` pairs.
    pub fn from_sources(sources: &[(&str, &str)]) -> Result<Story, Errors> {
        let (program, warnings) = load::compile(sources)?;
        Ok(Story::new(Arc::new(program), Arc::new(warnings)))
    }
}
