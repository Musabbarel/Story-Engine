//! The outside names that data files may use.

use crate::combat::ClipInfo;
use crate::npc::CharacterNames;

/// Fill it once and pass it to every loader: items, explosives, vehicles, NPCs. Loaded data keeps the index of a
/// name in its list, so sound 3 is the same sound in all of them. A loader reads only the lists its files can name;
/// a name that is not in the list is an error with the nearest one.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub models: &'a [&'a str],
    /// Bones that hold items.
    pub sockets: &'a [&'a str],
    pub sounds: &'a [&'a str],
    pub effects: &'a [&'a str],
    /// Clips of the hands.
    pub clips: &'a [ClipInfo<'a>],
    /// Damage kinds such as `bullet` or `blade`.
    pub kinds: &'a [&'a str],
    /// Game events an item's `Event` action raises, or that set off an explosive.
    pub events: &'a [&'a str],
    /// Nodes of the vehicle models that move or mark a place.
    pub parts: &'a [&'a str],
    /// Who an NPC file may be.
    pub characters: &'a [CharacterNames<'a>],
    /// What NPCs may react to; the index is the `noise` of `Npcs::noise`.
    pub noises: &'a [&'a str],
}

impl Names<'_> {
    /// For `Names { sounds: &SOUNDS, ..Names::NONE }`.
    pub const NONE: Self = Self {
        models: &[],
        sockets: &[],
        sounds: &[],
        effects: &[],
        clips: &[],
        kinds: &[],
        events: &[],
        parts: &[],
        characters: &[],
        noises: &[],
    };
}
