//! Everything read once: packages, animation rigs, item, effect and language data.
//!
//! `anim::Player<'a>` borrows its actions, which borrow clips, which borrow the skeleton, so a game
//! that owns them all would borrow itself. The content is loaded once per `Game::load` and leaked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use angine_engine::anim::{Bone, Character, Clip, Skeleton, Socket, Tracks, Transform};
use angine_engine::combat::{ClipInfo, ItemSet, Names};
use angine_engine::core::error::{self, AngineError};
use angine_engine::core::input::ActionMap;
use angine_engine::particles::Effect;
use angine_pack::Package;
use angine_pack::package::NONE;
use glam::{Mat4, Quat, Vec3};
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
    pub skeleton: &'static Skeleton,
    pub character: &'static Character<'static>,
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
    pub effects: Vec<Effect>,
    /// (effect, sound) indices by `fracture::Material`.
    pub materials: [(usize, usize); 5],
    /// The Turkish language table, for the strings the story does not reference.
    pub text: BTreeMap<String, String>,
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
    let label = path.display().to_string();
    let joints: Vec<_> = package.joints.iter().filter(|j| j.skin == 0).collect();
    let bone_of = |node: u32| joints.iter().position(|j| j.node == node);
    let local = |node: usize| {
        let n = &package.nodes[node];
        Mat4::from_scale_rotation_translation(n.s.into(), Quat::from_array(n.r), n.t.into())
    };
    let mut armature = Mat4::IDENTITY;
    let mut bones = Vec::new();
    for (i, joint) in joints.iter().enumerate() {
        let node = &package.nodes[joint.node as usize];
        let parent = if node.parent == NONE { None } else { bone_of(node.parent) };
        if parent.is_some_and(|p| p >= i) {
            // Skin vertices index joints by position, so they cannot be reordered here.
            return Err(vec![fail(label, "a joint listed before its parent", "parent joints first")]);
        }
        if parent.is_none() {
            let mut above = node.parent;
            armature = Mat4::IDENTITY;
            while above != NONE {
                armature = local(above as usize) * armature;
                above = package.nodes[above as usize].parent;
            }
        }
        bones.push(Bone {
            name: package.name(node.name).to_owned(),
            parent,
            rest: Transform { translation: node.t.into(), rotation: Quat::from_array(node.r), scale: node.s.into() },
            inverse_bind: Mat4::from_cols_array(&joint.inverse_bind),
        });
    }
    let sockets = bones
        .iter()
        .enumerate()
        .filter(|(_, b)| b.name == "hand_r")
        .map(|(bone, _)| Socket { name: "hand_r".into(), bone, offset: Mat4::IDENTITY })
        .collect();
    let skeleton: &'static Skeleton = Box::leak(Box::new(Skeleton::new(bones, sockets).map_err(|e| vec![e])?));

    let mut clips: Vec<(&'static str, &'static Clip<'static>)> = Vec::new();
    let count = package.channels.last().map_or(0, |c| c.clip + 1);
    for clip in 0..count {
        let mut tracks: Vec<Tracks> = (0..skeleton.bones().len())
            .map(|_| Tracks { translation: vec![], rotation: vec![], scale: vec![] })
            .collect();
        let (mut name, mut duration) = (String::new(), 0.0f32);
        for c in package.channels.iter().filter(|c| c.clip == clip) {
            name = package.name(c.clip_name).to_owned();
            let times = &package.anim[c.first_time as usize..(c.first_time + c.count) as usize];
            duration = times.iter().fold(duration, |a, &t| a.max(t));
            let Some(bone) = bone_of(c.node) else { continue };
            let width = if c.path == 1 { 4 } else { 3 };
            let values = &package.anim[c.first_value as usize..][..times.len() * width];
            let keys = times.iter().copied().zip(values.chunks_exact(width));
            let track = &mut tracks[bone];
            match c.path {
                0 => track.translation = keys.map(|(t, v)| (t, Vec3::from_slice(v))).collect(),
                1 => track.rotation = keys.map(|(t, v)| (t, Quat::from_slice(v).normalize())).collect(),
                _ => track.scale = keys.map(|(t, v)| (t, Vec3::from_slice(v))).collect(),
            }
        }
        let clip = Clip::new(skeleton, f64::from(duration), &tracks).map_err(|e| vec![e])?;
        clips.push((name.leak(), Box::leak(Box::new(clip))));
    }
    let character = Character::load(actions, &clips, &EVENTS)?;
    Ok(Rig { package, skeleton, character: Box::leak(Box::new(character)), armature })
}

impl Content {
    pub fn load(assets: &Path, data: &Path) -> Result<Content, Vec<AngineError>> {
        let level = package(&assets.join("test_world.glb"))?;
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
            effects.push(Effect::load(data.join(format!("effects/{name}.ron")))?);
        }
        let table: Materials = parse_ron(&data.join("materials.ron"))?;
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
        let text = parse_ron(&data.join("story/lang/tr.ron"))?;
        let map = ActionMap::load(&data.join("input.ron")).map_err(|e| vec![e])?;
        Ok(Content { data: data.to_owned(), level, person, hands, items, effects, materials, text, map })
    }
}
