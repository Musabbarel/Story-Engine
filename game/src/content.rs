//! Everything read once: packages, animation rigs, item, effect and language data.
//!
use std::path::{Path, PathBuf};
use std::sync::Arc;

use angine_engine::anim::{Character, Clip, Skeleton};
use angine_engine::combat::{ClipInfo, ItemSet, Names};
use angine_engine::core::error::{self, AngineError};
use angine_engine::core::input::ActionMap;
use angine_engine::particles::Effect;
use angine_pack::Package;
use glam::Mat4;
use serde::Deserialize;

/// Item names, in slot order.
pub const ITEMS: [&str; 3] = ["pistol", "sword", "cup"];
/// Sound names items and materials may use; `SoundBank` generates them.
pub const SOUNDS: [&str; 9] = ["shot", "step", "hit", "glass", "wood", "brick", "ceramic", "door", "click"];
/// Animation marker names in `characters/*.ron`: the combat markers, then footsteps.
pub const EVENTS: [&str; 5] = ["hit_start", "hit_end", "eject", "reload_done", "foot"];
pub const EFFECTS: [&str; 6] = ["muzzle", "spark", "dust_glass", "dust_wood", "dust_brick", "dust_ceramic"];

/// One model with a skeleton and its actions.
pub struct Rig {
    pub package: Package,
    pub skeleton: Skeleton,
    pub character: Character,
    /// Transform of the nodes above the skeleton's root; draw with `model * armature`.
    pub armature: Mat4,
}

#[derive(Deserialize)]
struct MaterialFx {
    effect: String,
    sound: String,
}

#[derive(Deserialize)]
struct Materials {
    glass: MaterialFx,
    wood: MaterialFx,
    brick: MaterialFx,
    concrete: MaterialFx,
    ceramic: MaterialFx,
}

pub struct Content {
    pub data: PathBuf,
    pub level: Package,
    pub person: Rig,
    pub hands: Rig,
    pub items: ItemSet,
    pub effects: Vec<Arc<Effect>>,
    /// (effect, sound) indices by `fracture::Material`.
    pub materials: [(usize, usize); 5],
    pub map: ActionMap,
}

pub(crate) fn fail(subject: impl Into<String>, measured: impl Into<String>, limit: impl Into<String>) -> AngineError {
    AngineError::new(error::GAME_LOAD, subject.into(), measured.into(), limit.into())
}

fn package(path: &Path) -> Result<Package, Vec<AngineError>> {
    let (package, report) = angine_pack::build(path, true);
    package.filter(|_| report.ok()).ok_or(report.errors)
}

fn read(path: &Path) -> Result<String, Vec<AngineError>> {
    std::fs::read_to_string(path).map_err(|e| vec![fail(path.display().to_string(), e.to_string(), "a readable file")])
}

fn parse_ron<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, Vec<AngineError>> {
    ron::from_str(&read(path)?).map_err(|e| vec![fail(path.display().to_string(), e.to_string(), "valid RON")])
}

/// Skeleton, clips and actions of the first skin of a package.
fn rig(path: &Path, actions: &Path) -> Result<Rig, Vec<AngineError>> {
    let package = package(path)?;
    let one = |e| vec![e];
    let skin = package.skin(0).map_err(one)?;
    let clips = package
        .clip_names()
        .enumerate()
        .map(|(i, name)| Ok((name, package.clip(i, &skin)?)))
        .collect::<Result<Vec<(&str, Clip)>, _>>()
        .map_err(one)?;
    let named: Vec<(&str, &Clip)> = clips.iter().map(|(name, clip)| (*name, clip)).collect();
    let character = Character::load(actions, &named, &EVENTS)?;
    drop(clips);
    Ok(Rig { package, skeleton: skin.skeleton, character, armature: skin.root })
}

impl Content {
    /// `level` is the packed `test_world.glb` when the caller has one (with baked light, say).
    pub fn load(assets: &Path, data: &Path, level: Option<Package>) -> Result<Content, Vec<AngineError>> {
        let level = match level {
            Some(level) => level,
            None => package(&assets.join("test_world.glb"))?,
        };
        let person = rig(&assets.join("person.glb"), &data.join("characters/person.ron"))?;
        let hands = rig(&assets.join("hands.glb"), &data.join("characters/hands.ron"))?;

        let clips: Vec<ClipInfo> =
            hands.character.actions().iter().filter_map(|a| hands.character.clip_info(a.name(), &EVENTS)).collect();
        let names = Names {
            models: &ITEMS,
            sockets: &["hand_r"],
            sounds: &SOUNDS,
            clips: &clips,
            kinds: &["bullet", "blade"],
            events: &[],
        };
        let items = ItemSet::load_dir(data.join("items"), &names)?;
        if let Some(missing) = ITEMS.iter().find(|n| items.get(n).is_none()) {
            return Err(vec![fail(format!("items/{missing}.ron"), "no such item", "one file per slot")]);
        }
        if hands.skeleton.socket("hand_r").is_none() {
            return Err(vec![fail("hands.glb", "no bone hand_r", "a bone named hand_r")]);
        }

        let mut effects = Vec::new();
        for name in EFFECTS {
            effects.push(Arc::new(Effect::load(data.join(format!("effects/{name}.ron")))?));
        }
        let table: Materials = parse_ron(&data.join("tables/materials.ron"))?;
        let mut materials = [(0, 0); 5];
        // Order of `fracture::Material`.
        for (slot, fx) in
            materials.iter_mut().zip([table.glass, table.wood, table.concrete, table.brick, table.ceramic])
        {
            let find = |list: &[&str], name: &str| {
                list.iter()
                    .position(|n| *n == name)
                    .ok_or_else(|| vec![fail("materials.ron", format!("unknown name {name}"), list.join(", "))])
            };
            *slot = (find(&EFFECTS, &fx.effect)?, find(&SOUNDS, &fx.sound)?);
        }
        let map = ActionMap::load(&data.join("input.ron")).map_err(|e| vec![e])?;
        Ok(Content { data: data.to_owned(), level, person, hands, items, effects, materials, map })
    }
}
