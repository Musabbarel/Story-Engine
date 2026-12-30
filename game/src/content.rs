//! Everything read once: packages, animation rigs, item, effect and language data.
//!
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use story_engine::combat::{ActionDef, ClipInfo, ExplosiveSet, Item, ItemSet};
use story_engine::core::error::Errors;
use story_engine::core::input::ActionMap;
use story_engine::core::names::Names;
pub use story_engine::fps::Rig;
use story_engine::fps::level::{fail, rig};
use story_engine::particles::Effect;
use story_engine::vehicle::VehicleSet;
use story_engine_pack::Package;

/// Item names, in slot order.
pub const ITEMS: [&str; 4] = ["pistol", "sword", "cup", "grenade"];
pub const SWORD: usize = 1;
/// The slot of the thrown item.
pub const GRENADE: usize = 3;
/// Damage kinds of items and explosives.
pub const KINDS: [&str; 3] = ["bullet", "blade", "blast"];
/// `KINDS` index of blast damage.
pub const BLAST: u16 = 2;
/// Sound names items and materials may use; `SoundBank` generates them.
pub const SOUNDS: [&str; 19] = [
    "shot",
    "step",
    "hit",
    "glass",
    "wood",
    "brick",
    "ceramic",
    "door",
    "click",
    "boom",
    "car_engine",
    "boat_engine",
    "tire_skid",
    "water_spray",
    "car_door_open",
    "car_door_close",
    "boat_board",
    "boat_step",
    "concrete",
];
/// Vehicle models and the moving parts their files may name.
const VEHICLES: [&str; 2] = ["car", "boat"];
const PARTS: [&str; 4] = ["driver_seat", "steering_wheel", "speed_needle", "rpm_needle"];
/// Animation marker names in `characters/*.ron`: the combat markers, footsteps, and the frame a throw lets go.
pub const EVENTS: [&str; 6] = ["hit_start", "hit_end", "eject", "reload_done", "foot", "release"];
pub const EFFECTS: [&str; 10] = [
    "muzzle",
    "spark",
    "dust_glass",
    "dust_wood",
    "dust_brick",
    "dust_ceramic",
    "explosion",
    "smoke",
    "blast_dust",
    "dust_concrete",
];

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
    /// Of each slot, in `items`.
    slots: [u16; ITEMS.len()],
    pub explosives: ExplosiveSet,
    /// Kinds of `explosives`.
    pub barrel: u16,
    pub grenade: u16,
    /// Grenades in a stack, from `items/grenade.ron`.
    pub stack: u8,
    pub effects: Vec<Arc<Effect>>,
    /// (effect, sound) indices by `fracture::Material`.
    pub materials: [(usize, u16); 5],
    pub map: ActionMap,
    pub vehicles: VehicleSet,
}

fn package(path: &Path) -> Result<Package, Errors> {
    let (package, report) = story_engine_pack::build(path, true);
    package.ok_or(Errors(report.errors))
}

fn read(path: &Path) -> Result<String, Errors> {
    Ok(std::fs::read_to_string(path).map_err(|e| fail(path.display().to_string(), e.to_string(), "a readable file"))?)
}

fn parse_ron<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, Errors> {
    Ok(ron::from_str(&read(path)?).map_err(|e| fail(path.display().to_string(), e.to_string(), "valid RON"))?)
}

impl Content {
    /// `level` is the packed `test_world.glb` when the caller has one (with baked light, say).
    pub fn load(assets: &Path, data: &Path, level: Option<Package>) -> Result<Content, Errors> {
        let level = match level {
            Some(level) => level,
            None => package(&assets.join("test_world.glb"))?,
        };
        let rig_of = |model: &str, actions: &str| rig(package(&assets.join(model))?, &data.join(actions), &EVENTS);
        let person = rig_of("person.glb", "characters/person.ron")?;
        let hands = rig_of("hands.glb", "characters/hands.ron")?;

        let clips: Vec<ClipInfo> =
            hands.character.actions().iter().filter_map(|a| hands.character.clip_info(a.name(), &EVENTS)).collect();
        let names = Names {
            models: &ITEMS,
            sockets: &["hand_r"],
            sounds: &SOUNDS,
            clips: &clips,
            kinds: &KINDS,
            effects: &EFFECTS,
            parts: &PARTS,
            ..Names::NONE
        };
        let items = ItemSet::load_dir(data.join("items"), &names)?;
        let mut slots = [0; ITEMS.len()];
        for (slot, name) in slots.iter_mut().zip(ITEMS) {
            let missing = || fail(format!("items/{name}.ron"), "no such item", "one file per slot");
            *slot = items.id(name).ok_or_else(missing)?;
        }
        let ActionDef::Consume { uses, .. } = items[slots[GRENADE]].action else {
            return Err(fail("items/grenade.ron", "not Consume", "use: Consume(..)").into());
        };
        let stack = u8::try_from(uses).map_err(|_| fail("items/grenade.ron", uses.to_string(), "1..=255"))?;
        if hands.character.action("grenade_hold").is_none() {
            return Err(fail("hands.ron", "no grenade_hold", "an action grenade_hold").into());
        }
        let lets_go = |(_, event): (_, usize)| EVENTS.get(event) == Some(&"release");
        if !hands.character.action("grenade_throw").is_some_and(|a| a.markers().any(lets_go)) {
            return Err(fail("hands.ron", "no release in grenade_throw", "an event `release`").into());
        }
        let explosives = ExplosiveSet::load_dir(data.join("explosives"), &names)?;
        let kind = |name: &str| {
            let missing = || fail(format!("explosives/{name}.ron"), "no such explosive", "barrel and grenade");
            explosives.id(name).ok_or_else(missing)
        };
        let (barrel, grenade) = (kind("barrel")?, kind("grenade")?);
        if hands.skeleton.socket("hand_r").is_none() {
            return Err(fail("hands.glb", "no bone hand_r", "a bone named hand_r").into());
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
                    .ok_or_else(|| fail("materials.ron", format!("unknown name {name}"), list.join(", ")))
            };
            *slot = (find(&EFFECTS, &fx.effect)?, find(&SOUNDS, &fx.sound)? as u16);
        }
        let map = ActionMap::load(&data.join("input.ron"))?;
        let vehicles = VehicleSet::load_dir(data.join("vehicles"), &Names { models: &VEHICLES, ..names })?;
        let data = data.to_owned();
        Ok(Content {
            data,
            level,
            person,
            hands,
            items,
            slots,
            explosives,
            barrel,
            grenade,
            stack,
            effects,
            materials,
            map,
            vehicles,
        })
    }

    pub fn item(&self, slot: usize) -> &Item {
        &self.items[self.slots[slot]]
    }
}
