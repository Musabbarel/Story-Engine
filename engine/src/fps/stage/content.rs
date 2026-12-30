//! Everything of a stage that is read once and never changes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use super::{PropDef, PropKind, StageDef};
use crate::combat::{ActionDef, ClipInfo, ExplosiveSet, Item, ItemSet};
use crate::core::error::{EngineError, Errors};
use crate::core::input::ActionMap;
use crate::core::names::{Names, closest};
use crate::fps::level::{self, Rig, fail, files, read_ron, rig};
use crate::fps::sound::SoundSet;
use crate::fps::view::{ModelPaths, pak};
use crate::npc::CharacterNames;
use crate::package::Package;
use crate::particles::Effect;
use crate::story::{Space, Story};

/// What `kind` in items and explosives may be. Blasts of anything are `blast`, whatever else breaks is not.
pub const KINDS: [&str; 3] = ["bullet", "blade", "blast"];
pub(super) const BLAST: u16 = 2;
/// Marker names in `characters/*.ron`: those of combat, a footstep, and the frame a throw lets go.
pub const EVENTS: [&str; 6] = ["hit_start", "hit_end", "eject", "reload_done", "foot", "release"];
/// What NPCs hear: a shot, or a blast.
pub const NOISES: [&str; 1] = ["shot"];
const SOCKETS: [&str; 1] = ["hand_r"];

/// The effect files of a game by name. Ids follow the sorted names.
#[derive(Default)]
pub struct EffectSet {
    names: Vec<String>,
    effects: Vec<Arc<Effect>>,
}

impl EffectSet {
    fn load(dir: &Path) -> Result<EffectSet, Errors> {
        let mut set = EffectSet::default();
        let mut errors = Vec::new();
        for path in files(dir, &["ron"])? {
            match Effect::load(&path) {
                Ok(effect) => {
                    set.names.push(path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
                    set.effects.push(Arc::new(effect));
                }
                Err(e) => errors.extend(e),
            }
        }
        if errors.is_empty() { Ok(set) } else { Err(errors.into()) }
    }

    pub(super) fn find(&self, name: &str) -> Option<u16> {
        self.names.binary_search_by(|n| n.as_str().cmp(name)).ok().map(|i| i as u16)
    }

    /// The error names the closest effect there is.
    pub fn id(&self, name: &str) -> Result<u16, EngineError> {
        self.find(name).ok_or_else(|| {
            fail("effect", format!("no effect `{name}`"), closest(name, self.names.iter().map(String::as_str)))
        })
    }

    /// Of an id from [`id`](Self::id).
    pub fn get(&self, id: u16) -> Arc<Effect> {
        self.effects[usize::from(id)].clone()
    }
}

#[derive(Clone, Copy)]
pub struct Thrown {
    /// Explosive kind.
    pub kind: u16,
    /// In a full stack.
    pub stack: u8,
    /// Index into `Stage::stock`.
    pub(super) stock: usize,
}

/// One item the player can carry.
pub struct Slot {
    /// Id in `Content::items`.
    pub item: u16,
    /// Set when an explosive has the name of the item.
    pub thrown: Option<Thrown>,
    /// Index of its blade.
    pub(super) melee: Option<usize>,
    /// The hands' actions of a throw: hold, throw, idle.
    pub(super) clips: [String; 3],
}

/// Sounds and effects the stage itself uses, when the game has them.
pub(super) struct Own {
    pub step: Option<u16>,
    pub hit: Option<u16>,
    pub door: Option<u16>,
    pub take: Option<u16>,
    pub hurt: Option<u16>,
    pub muzzle: Option<u16>,
    pub spark: Option<u16>,
    pub smoke: Option<u16>,
    pub blast_dust: Option<u16>,
}

pub struct Content {
    pub def: StageDef,
    pub data: PathBuf,
    pub paks: PathBuf,
    pub map: ActionMap,
    pub level: Package,
    pub hands: Option<Rig>,
    /// One per `characters/*.ron` besides the hands, by name.
    pub people: Vec<Rig>,
    people_names: Vec<String>,
    pub items: ItemSet,
    /// What the player can carry, by slot.
    pub slots: Vec<Slot>,
    pub explosives: ExplosiveSet,
    pub effects: EffectSet,
    pub sounds: SoundSet,
    /// (effect, sound) of a breaking thing by `fracture::Material`.
    pub(super) materials: [Option<(u16, u16)>; 5],
    /// Of each sound of the story, its id in `sounds`.
    pub(super) story_sounds: Vec<u16>,
    events: Vec<Arc<str>>,
    interactables: Vec<Arc<str>>,
    pub(super) own: Own,
}

/// `tables/materials.ron`: what is heard and seen when a thing of this material breaks.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Materials {
    glass: Option<MaterialFx>,
    wood: Option<MaterialFx>,
    concrete: Option<MaterialFx>,
    brick: Option<MaterialFx>,
    ceramic: Option<MaterialFx>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialFx {
    effect: String,
    sound: String,
}

impl StageDef {
    /// The file alone, without the names it shares with others.
    pub fn load(path: &Path) -> Result<StageDef, Errors> {
        let (def, mut errors) = (read_ron(path)?, Vec::new());
        check(&def, &mut errors);
        if errors.is_empty() { Ok(def) } else { Err(errors.into()) }
    }
}

/// Numbers of `stage.ron` that no loader looks at.
fn check(def: &StageDef, errors: &mut Vec<EngineError>) {
    let mut need = |field: &str, value: f32, ok: bool, limit: &str| {
        if !ok || !value.is_finite() {
            errors.push(fail(format!("stage.ron {field}"), value.to_string(), limit));
        }
    };
    need("walk_speed", def.walk_speed, def.walk_speed > 0.0, "above 0");
    need("run_speed", def.run_speed, def.run_speed > 0.0, "above 0");
    need("health", def.health, def.health >= 0.0, "0 or more");
    need("reach", def.reach, def.reach > 0.0, "above 0");
    need("throw.speed", def.throw.speed, def.throw.speed >= 0.0, "0 or more");
    need("throw.loft", def.throw.loft, true, "a number");
    for p in &def.props {
        need(&format!("props `{}` density", p.name), p.density, p.density > 0.0, "above 0");
        if let PropKind::Door(degrees) = p.kind {
            need(&format!("props `{}` Door", p.name), degrees, degrees > 0.0 && degrees < 180.0, "between 0 and 180");
        }
    }
}

/// A package by the name of its model. The error names the closest one there is.
fn model(paks: &Path, name: &str) -> Result<Package, Errors> {
    let path = pak(paks, name);
    if !path.exists() {
        let known: Vec<String> = files(paks, &["pak"])?
            .iter()
            .map(|p| p.file_stem().unwrap_or_default().to_string_lossy().into_owned())
            .collect();
        let near = closest(name, known.iter().map(String::as_str));
        return Err(fail(path.display().to_string(), format!("no model `{name}`"), near).into());
    }
    Ok(Package::load(&path)?)
}

/// Collects the problems of loaders that do not need each other.
fn keep<T>(errors: &mut Vec<EngineError>, result: Result<T, impl Into<Errors>>) -> Option<T> {
    result.map_err(|e| errors.extend(e.into())).ok()
}

fn strs<S: AsRef<str>>(names: &[S]) -> Vec<&str> {
    names.iter().map(AsRef::as_ref).collect()
}

/// Names of the items the level has a model of, sorted.
fn item_models(level: &Package) -> Vec<&str> {
    let mut models: Vec<&str> = level::spawns(level).iter().filter_map(|s| s.0.strip_prefix("item_")).collect();
    models.sort_unstable();
    models
}

impl Content {
    pub(super) fn load(data: &Path, paks: &Path) -> Result<Content, Errors> {
        let file = data.join("stage.ron");
        let mut def: StageDef = if file.exists() { read_ron(&file)? } else { StageDef::default() };
        let mut errors = Vec::new();
        let e = &mut errors;
        let map = keep(e, ActionMap::load(&data.join("input.ron")));
        let story = keep(e, Story::load_dir(data.join("story")));
        check(&def, e);
        let level = keep(e, model(paks, &def.level));
        for name in &def.models {
            keep(e, model(paks, name));
        }
        let sounds = keep(e, SoundSet::load(data));
        let effects = keep(e, EffectSet::load(&data.join("effects")));
        let (mut people, mut people_names, mut hands) = (Vec::new(), Vec::new(), None);
        for actions in files(&data.join("characters"), &["ron"])? {
            let name = actions.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let package = model(paks, &name);
            let Some(rig) = keep(e, package.and_then(|p| rig(p, &actions, &EVENTS))) else { continue };
            if name == "hands" {
                hands = Some(rig);
            } else {
                people.push(rig);
                people_names.push(name);
            }
        }
        let (Some(map), Some(story), Some(level), Some(sounds), Some(effects)) = (map, story, level, sounds, effects)
        else {
            return Err(errors.into());
        };
        if !errors.is_empty() {
            return Err(errors.into());
        }

        let clips: Vec<ClipInfo> = hands.iter().flat_map(clip_infos).collect();
        let (models, sound_names, effect_names) = (item_models(&level), strs(sounds.names()), strs(&effects.names));
        let events = story.names(Space::Event).to_vec();
        let event_names = strs(&events);
        let names = Names {
            models: &models,
            sockets: &SOCKETS,
            sounds: &sound_names,
            effects: &effect_names,
            clips: &clips,
            kinds: &KINDS,
            events: &event_names,
            ..Names::NONE
        };
        let has = |folder: &str| data.join(folder).exists();
        let items =
            if has("items") { ItemSet::load_dir(data.join("items"), &names) } else { ItemSet::parse(&[], &names) };
        let explosives = match has("explosives") {
            true => ExplosiveSet::load_dir(data.join("explosives"), &names),
            false => ExplosiveSet::parse(&[], &names),
        };
        let (Some(items), Some(explosives)) = (keep(&mut errors, items), keep(&mut errors, explosives)) else {
            return Err(errors.into());
        };
        let slots = keep(&mut errors, slots(&mut def, &items, &explosives, hands.as_ref()));
        // An explosive that is not thrown stands in the level.
        for e in explosives.all().iter().filter(|e| items.id(&e.name).is_none()) {
            if def.props.iter().all(|p| p.name != e.name) {
                def.props.push(PropDef { name: e.name.clone(), kind: PropKind::Carry, density: 150.0 });
            }
        }

        let table = data.join("tables/materials.ron");
        let mut materials = [None; 5];
        let fx: Materials = match table.exists() {
            true => keep(&mut errors, read_ron(&table)).unwrap_or_default(),
            false => Materials::default(),
        };
        // The order of `fracture::Material`.
        for (slot, fx) in materials.iter_mut().zip([fx.glass, fx.wood, fx.concrete, fx.brick, fx.ceramic]) {
            let Some(fx) = fx else { continue };
            let effect = keep(&mut errors, effects.id(&fx.effect));
            *slot = effect.zip(keep(&mut errors, sounds.id(&fx.sound)));
        }
        let story_sounds: Vec<Option<u16>> =
            story.names(Space::Sound).iter().map(|n| keep(&mut errors, sounds.id(n))).collect();
        let materials_of = || level.materials.iter().map(|m| level.name(m.name));
        for name in def.mirrors.keys().filter(|n| materials_of().all(|m| m != n.as_str())) {
            errors.push(fail("stage.ron mirrors", format!("no material `{name}`"), closest(name, materials_of())));
        }
        let spawns = level::spawns(&level);
        // Those of a stage without a list are only there in case.
        let usual = StageDef::default().props;
        for p in def.props.iter().filter(|p| usual.iter().all(|u| u.name != p.name)) {
            if !spawns.iter().any(|s| p.is(s.0)) {
                let near = closest(&p.name, spawns.iter().map(|s| s.0));
                errors.push(fail("stage.ron props", format!("no spawn `{}`", p.name), near));
            }
        }
        for name in story.names(Space::Camera) {
            keep(&mut errors, level::spawn(&level, name));
        }
        let Some(slots) = slots.filter(|_| errors.is_empty()) else { return Err(errors.into()) };
        let own = Own {
            step: sounds.find("step"),
            hit: sounds.find("hit"),
            door: sounds.find("door"),
            take: sounds.find("click"),
            hurt: sounds.find("hurt"),
            muzzle: effects.find("muzzle"),
            spark: effects.find("spark"),
            smoke: effects.find("smoke"),
            blast_dust: effects.find("blast_dust"),
        };
        drop(clips);
        Ok(Content {
            data: data.into(),
            paks: paks.into(),
            map,
            hands,
            people,
            people_names,
            items,
            slots,
            explosives,
            materials,
            story_sounds: story_sounds.into_iter().flatten().collect(),
            interactables: story.names(Space::Interactable).to_vec(),
            events,
            own,
            def,
            level,
            sounds,
            effects,
        })
    }

    pub fn item(&self, slot: usize) -> &Item {
        &self.items[self.slots[slot].item]
    }

    /// Name of an event of the story.
    pub fn event(&self, id: u16) -> &str {
        &self.events[usize::from(id)]
    }

    /// Name of an interactable of the story.
    pub fn interactable(&self, id: u16) -> &str {
        &self.interactables[usize::from(id)]
    }

    /// Name of the level's model of an item, without `item_`.
    pub(super) fn item_model(&self, slot: &Slot) -> &str {
        item_models(&self.level)[usize::from(self.items[slot.item].model)]
    }

    /// Every name the stage knows, for a loader of the game's own, such as `VehicleSet::load_dir`: ids of sounds and
    /// effects are those of the stage.
    pub fn with_names<T>(&self, f: impl FnOnce(&Names) -> T) -> T {
        let actions: Vec<Vec<(&str, f32)>> = self
            .people
            .iter()
            .map(|p| p.character.actions().iter().map(|a| (a.name(), a.seconds())).collect())
            .collect();
        let characters: Vec<CharacterNames> = self
            .people_names
            .iter()
            .zip(&actions)
            .map(|(name, actions)| CharacterNames { name: name.as_str(), actions })
            .collect();
        let clips: Vec<ClipInfo> = self.hands.iter().flat_map(clip_infos).collect();
        f(&Names {
            models: &item_models(&self.level),
            sockets: &SOCKETS,
            sounds: &strs(self.sounds.names()),
            effects: &strs(&self.effects.names),
            clips: &clips,
            kinds: &KINDS,
            events: &strs(&self.events),
            parts: &[],
            characters: &characters,
            noises: &NOISES,
        })
    }

    /// Packages of the models, for a [`View`](crate::fps::View).
    pub fn model_paths(&self) -> ModelPaths {
        let pak = |name: &String| pak(&self.paks, name);
        ModelPaths {
            level: pak(&self.def.level),
            people: self.people_names.iter().map(pak).collect(),
            hands: self.hands.as_ref().map(|_| pak(&"hands".into())),
            more: self.def.models.iter().map(pak).collect(),
        }
    }
}

fn clip_infos(hands: &Rig) -> impl Iterator<Item = ClipInfo<'_>> {
    hands.character.actions().iter().filter_map(|a| hands.character.clip_info(a.name(), &EVENTS))
}

fn slots(
    def: &mut StageDef,
    items: &ItemSet,
    explosives: &ExplosiveSet,
    hands: Option<&Rig>,
) -> Result<Vec<Slot>, Errors> {
    let mut errors = Vec::new();
    let names: Vec<&str> = items.all().iter().map(|i| i.name.as_str()).collect();
    if def.slots.is_empty() {
        def.slots = names.iter().map(|&n| n.into()).collect();
    }
    let most = crate::fps::hands::SLOTS.len();
    if def.slots.len() > most {
        errors.push(fail("slots", def.slots.len().to_string(), format!("<= {most}")));
    }
    if !items.all().is_empty() {
        match hands {
            None => errors.push(fail("characters", "items but no hands.ron", "hands.ron and hands.glb")),
            Some(h) if h.skeleton.socket(SOCKETS[0]).is_none() => {
                errors.push(fail("hands.glb", "no bone hand_r", "a bone named hand_r"));
            }
            Some(_) => {}
        }
    }
    if hands.is_some_and(|h| h.character.action("idle").is_none()) {
        errors.push(fail("hands.ron", "no idle", "an action idle"));
    }
    let (mut slots, mut thrown_items, mut blades) = (Vec::new(), 0, 0);
    for name in &def.slots {
        let Some(item) = items.id(name) else {
            errors.push(fail("stage.ron slots", format!("no item `{name}`"), closest(name, names.iter().copied())));
            continue;
        };
        let mut slot =
            Slot { item, thrown: None, melee: None, clips: ["hold", "throw", "idle"].map(|c| format!("{name}_{c}")) };
        if matches!(items[item].action, ActionDef::Melee(_)) {
            slot.melee = Some(blades);
            blades += 1;
        }
        if let Some(kind) = explosives.id(name) {
            let stack = match items[item].action {
                ActionDef::Consume { uses, .. } => u8::try_from(uses).ok(),
                _ => None,
            };
            let Some(stack) = stack else {
                errors.push(fail(format!("items/{name}.ron"), "thrown, but no stack", "use: Consume(uses: 1..=255)"));
                continue;
            };
            slot.thrown = Some(Thrown { kind, stack, stock: thrown_items });
            thrown_items += 1;
            let action = |clip: &str| hands.and_then(|h| h.character.action(clip));
            for clip in &slot.clips {
                if action(clip).is_none() {
                    errors.push(fail("hands.ron", format!("no {clip}"), format!("an action {clip}")));
                }
            }
            let lets_go = |(_, event): (_, usize)| EVENTS.get(event) == Some(&"release");
            if action(&slot.clips[1]).is_some_and(|a| !a.markers().any(lets_go)) {
                errors.push(fail("hands.ron", format!("no release in {}", slot.clips[1]), "an event `release`"));
            }
        }
        slots.push(slot);
    }
    if errors.is_empty() { Ok(slots) } else { Err(errors.into()) }
}
