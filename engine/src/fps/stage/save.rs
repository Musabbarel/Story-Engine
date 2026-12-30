//! The state of a stage between two steps.

use glam::Vec3;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::Stage;
use super::content::EVENTS;
use crate::anim::{AnimEvent, PlayerSave};
use crate::combat::{BallisticsSave, ExplosivesSave, Health, MeleeSave, WeaponSave};
use crate::core::error::{EngineError, Errors, SAVED_STATE_INVALID};
use crate::core::pool::{Handle, refill, remake};
use crate::fps::Toss;
use crate::fracture::FracturesSave;
use crate::npc::NpcsBodiesSave;
use crate::physics::{BodiesSave, Body, CharacterSave};
use crate::story::{InteractionSave, SaveState};

/// Room for the JSON of the rules, so that a checkpoint does not grow it.
const RULES_ROOM: usize = 16 * 1024;

/// What the rules of a game add to a save: one value of a type of its own.
#[derive(Clone, Debug, Default)]
pub struct Saved {
    /// JSON; empty when nothing was saved.
    json: Vec<u8>,
    /// Why it could not be written.
    problem: Option<String>,
}

impl Saved {
    /// Up to 16 KB of JSON allocate nothing. A value JSON cannot hold makes the checkpoint fail, and the HUD says so.
    pub fn set<T: Serialize>(&mut self, value: T) {
        self.write(|out| value.serialize(out));
    }

    /// [`set`](Self::set) for a list made on the way: `get` reads it as a `Vec`.
    pub fn set_each<T: Serialize>(&mut self, items: impl IntoIterator<Item = T>) {
        self.write(|out| out.collect_seq(items));
    }

    pub(in crate::fps) fn clear(&mut self) {
        self.json.clear();
        self.problem = None;
    }

    fn write(&mut self, value: impl FnOnce(&mut Json) -> serde_json::Result<()>) {
        self.json.clear();
        self.json.reserve(RULES_ROOM);
        self.problem = value(&mut serde_json::Serializer::new(&mut self.json)).err().map(|e| e.to_string());
    }

    /// `T::default()` when nothing was saved, so a save from before the game kept anything still loads.
    pub fn get<T: DeserializeOwned + Default>(&self) -> Result<T, Errors> {
        if self.json.is_empty() {
            return Ok(T::default());
        }
        Ok(serde_json::from_slice(&self.json).map_err(|e| invalid(&format!("rules: {e}")))?)
    }
}

type Json<'a> = serde_json::Serializer<&'a mut Vec<u8>>;

impl Serialize for Saved {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        if let Some(e) = &self.problem {
            return Err(S::Error::custom(format!("Rules::save: {e}")));
        }
        if self.json.is_empty() {
            return out.serialize_none();
        }
        serde_json::from_slice::<serde_json::Value>(&self.json).map_err(S::Error::custom)?.serialize(out)
    }
}

impl<'de> Deserialize<'de> for Saved {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let mut saved = Saved::default();
        if let Some(value) = Option::<serde_json::Value>::deserialize(from)? {
            saved.set(value);
        }
        Ok(saved)
    }
}

fn invalid(what: &str) -> EngineError {
    EngineError::new(SAVED_STATE_INVALID, "Stage", what, "a save of this level with these data files")
}

/// Saves of a level with one door, one blade and one thrown item hold them bare.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    Many(Vec<T>),
    One(T),
}

impl<T> Default for OneOrMany<T> {
    fn default() -> Self {
        OneOrMany::Many(Vec::new())
    }
}

impl<T> OneOrMany<T> {
    /// Its memory.
    fn into_vec(self) -> Vec<T> {
        match self {
            OneOrMany::Many(all) => all,
            OneOrMany::One(_) => Vec::new(),
        }
    }

    fn as_slice(&self) -> &[T] {
        match self {
            OneOrMany::Many(all) => all,
            OneOrMany::One(one) => std::slice::from_ref(one),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct ActorSave {
    player: PlayerSave,
    action: u16,
    previous: (Vec3, f32),
    dead: bool,
}

/// Everything of a [`Stage`] besides the story's own `SaveState`.
#[derive(Serialize, Deserialize)]
pub struct StageSave {
    steps: u64,
    checkpoints: u32,
    bodies: BodiesSave,
    player: CharacterSave,
    previous_feet: Vec3,
    yaw: f32,
    pitch: f32,
    walked: f32,
    /// `None` in older saves: full.
    #[serde(default)]
    health: Option<f32>,
    /// Of each door.
    door_open: OneOrMany<bool>,
    items: Vec<Option<Handle<Body>>>,
    /// Of each prop, empty for one that is gone. `None` in older saves: the bodies the level starts with.
    #[serde(default)]
    props: Option<Vec<Option<Handle<Body>>>>,
    owned: Vec<bool>,
    explosives: ExplosivesSave,
    /// Left of each thrown item.
    grenades: OneOrMany<u8>,
    toss: Toss,
    current: Option<usize>,
    wanted: Option<usize>,
    carried: Option<usize>,
    weapons: Vec<WeaponSave>,
    ballistics: BallisticsSave,
    melee: OneOrMany<MeleeSave>,
    fractures: FracturesSave,
    npcs: NpcsBodiesSave,
    actors: Vec<ActorSave>,
    hands: Option<PlayerSave>,
    markers: Vec<(u32, usize)>,
    interaction: InteractionSave,
    prompt: Option<(u16, Option<u16>)>,
    choices: usize,
    #[serde(default)]
    choice_focus: usize,
    #[serde(default)]
    inspected: Option<u16>,
    #[serde(default)]
    fade: (f32, f32, f32),
    #[serde(default)]
    camera: Option<glam::Mat4>,
    /// Of the game's rules; older saves of the test world hold its targets under that name.
    #[serde(default, alias = "targets")]
    pub rules: Saved,
}

impl Stage {
    pub fn save(&self) -> StageSave {
        self.save_over(None)
    }

    /// `save` in the memory of an older one of the same level, so that a checkpoint allocates nothing.
    pub(in crate::fps) fn save_over(&self, old: Option<StageSave>) -> StageSave {
        // Taken apart field by field: a list left out here would be made anew in every checkpoint.
        let (lists, engine, people, rules) = old
            .map(|o| {
                (
                    (o.door_open.into_vec(), o.items, o.owned, o.grenades.into_vec(), o.weapons, o.melee.into_vec()),
                    (Some(o.bodies), Some(o.explosives), Some(o.ballistics), Some(o.fractures), Some(o.npcs)),
                    (o.actors, o.hands, o.markers, o.props.unwrap_or_default()),
                    o.rules,
                )
            })
            .unwrap_or_default();
        let (doors, items, owned, stock, weapons, melee) = lists;
        let (bodies, explosives, ballistics, fractures, npcs) = engine;
        let (actors, hands, markers, props) = people;
        let open = self.props.iter().filter(|p| p.hinge.is_some()).map(|p| p.open);
        // The rules may have taken a prop out of the world, and a blast does.
        let body = |p: &super::StageProp| p.prop.body.filter(|&h| self.bodies.get(h).is_some());
        StageSave {
            steps: self.steps,
            checkpoints: self.checkpoints,
            bodies: self.bodies.save_over(bodies),
            player: self.walker.player.save(),
            previous_feet: self.walker.previous_feet,
            yaw: self.walker.yaw,
            pitch: self.walker.pitch,
            walked: self.walker.walked,
            health: Some(self.health.current()),
            door_open: OneOrMany::Many(refill(doors, self.props.len(), open)),
            items: refill(items, 0, self.items.iter().map(|p| p.body)),
            props: Some(refill(props, 0, self.props.iter().map(body))),
            owned: refill(owned, 0, self.owned.iter().copied()),
            explosives: self.explosives.save_over(explosives),
            grenades: OneOrMany::Many(refill(stock, 0, self.stock.iter().copied())),
            toss: self.toss,
            current: self.current,
            wanted: self.wanted,
            carried: self.carried,
            weapons: refill(weapons, 0, self.weapons.iter().map(|v| v.save())),
            ballistics: self.ballistics.save_over(ballistics),
            melee: OneOrMany::Many(remake(melee, self.melee.iter(), |old, m| m.save_over(Some(old)))),
            fractures: self.fractures.save_with_bodies_over(&self.bodies, fractures),
            npcs: self.npcs.save_with_bodies_over(npcs),
            actors: remake(actors, self.actors.iter(), |old, a| ActorSave {
                player: a.player.save_over(old.player),
                action: a.action,
                previous: a.previous,
                dead: a.dead,
            }),
            hands: self.hands.as_ref().map(|h| h.save_over(hands.unwrap_or_default())),
            markers: refill(
                markers,
                self.anim_events.capacity(),
                self.anim_events.pending_events().map(|e| (e.character, e.event)),
            ),
            interaction: self.story.interaction_save(),
            prompt: self.prompt,
            choices: self.choices,
            choice_focus: self.choice_focus,
            inspected: self.inspected,
            fade: self.fade,
            camera: self.camera,
            rules,
        }
    }

    /// Makes the stage what it was when saved. A save that does not fit the level changes nothing.
    pub fn restore(&mut self, save: &StageSave, story: &SaveState) -> Result<(), Errors> {
        *self = self.restored(save, story)?;
        Ok(())
    }

    pub(in crate::fps) fn restored(&self, save: &StageSave, story: &SaveState) -> Result<Stage, Errors> {
        let mut fresh = Stage::new(self.content.clone())?;
        fresh.adopt(save, story)?;
        fresh.keep(self);
        Ok(fresh)
    }

    /// On a stage just made. An error leaves it in pieces.
    fn adopt(&mut self, s: &StageSave, story: &SaveState) -> Result<(), Errors> {
        let need = |ok: bool, what: &str| if ok { Ok(()) } else { Err(Errors::from(invalid(what))) };
        let (doors, stock, melee) = (s.door_open.as_slice(), s.grenades.as_slice(), s.melee.as_slice());
        need(doors.len() == self.props.iter().filter(|p| p.hinge.is_some()).count(), "doors")?;
        need(s.items.len() == self.items.len() && s.weapons.len() == self.weapons.len(), "items")?;
        need(s.owned.len() == self.owned.len() && melee.len() == self.melee.len(), "items")?;
        need(s.actors.len() == self.actors.len(), "npcs")?;
        need(s.hands.is_some() == self.hands.is_some(), "hands")?;
        need(s.markers.len() <= self.anim_events.capacity(), "markers")?;
        need(s.markers.iter().all(|&(_, e)| e < EVENTS.len()), "markers")?;
        need(s.checkpoints < i32::MAX as u32, "checkpoints")?;
        need(s.previous_feet.is_finite(), "previous_feet")?;
        need([s.yaw, s.pitch, s.walked, s.fade.0, s.fade.1, s.fade.2].iter().all(|x| x.is_finite()), "yaw, pitch")?;
        need(s.camera.is_none_or(|c| c.is_finite()), "camera")?;
        need(s.carried.is_none_or(|i| i < self.props.len()), "carried")?;
        need([s.current, s.wanted].into_iter().flatten().all(|i| i < self.items.len()), "current, wanted")?;
        let max = self.health.max();
        let health = s.health.unwrap_or(max);
        need((0.0..=max).contains(&health), "health")?;
        self.bodies.restore(&s.bodies, &self.statics)?;
        self.walker.player.adopt(&s.player, self.walker.player.body(), &self.bodies)?;
        need(s.props.as_ref().is_none_or(|all| all.len() == self.props.len()), "props")?;
        for i in 0..self.props.len() {
            let p = &self.props[i];
            let body = s.props.as_ref().map_or(p.prop.body, |all| all[i]);
            // One that explodes may be gone; the explosives check theirs.
            if !self.explodes(p) {
                let hung = p.hinge.is_none_or(|h| self.bodies.hinge_angle(h).is_some());
                need(body.is_none() || hung, "doors")?;
                need(body.is_none_or(|h| self.bodies.get(h).is_some()), "props")?;
            }
            self.props[i].prop.body = body;
        }
        self.fractures.adopt(&s.fractures, &self.bodies)?;
        self.explosives.adopt(&s.explosives, &self.bodies)?;
        if let Toss::Drawn(c) | Toss::Swinging(c) = s.toss {
            need(self.explosives.get(c).is_some_and(|c| c.body.is_none()), "toss")?;
        }
        // Made full, so they hold the size of each stack.
        need(stock.len() == self.stock.len() && stock.iter().zip(&self.stock).all(|(n, most)| n <= most), "stock")?;
        self.npcs.adopt(&s.npcs, &self.bodies)?;
        self.story.restore(story)?;
        let same = self.story.resume_interaction(&s.interaction) && s.choices == self.story.choices().len();
        need(same, "dialogue")?;
        self.steps = s.steps;
        self.checkpoints = s.checkpoints;
        self.walker.previous_feet = s.previous_feet;
        self.walker.yaw = s.yaw;
        self.walker.pitch = s.pitch;
        self.walker.walked = s.walked;
        self.health = Health::from_current(max, health);
        for (p, &open) in self.props.iter_mut().filter(|p| p.hinge.is_some()).zip(doors) {
            p.open = open;
        }
        for (i, (p, &h)) in self.items.iter_mut().zip(&s.items).enumerate() {
            need(h.is_none_or(|h| self.bodies.get(h).is_some()), "items")?;
            p.body = h;
            self.weapons[i].restore(&s.weapons[i], self.content.item(i))?;
        }
        self.owned.copy_from_slice(&s.owned);
        self.stock.copy_from_slice(stock);
        self.toss = s.toss;
        self.current = s.current;
        self.wanted = s.wanted;
        self.carried = s.carried;
        self.ballistics.restore(&s.ballistics)?;
        for (blade, saved) in self.melee.iter_mut().zip(melee) {
            blade.restore(saved)?;
        }
        if let (Some(hands), Some(saved), Some(rig)) = (&mut self.hands, &s.hands, &self.content.hands) {
            hands.restore(saved, &rig.character)?;
            hands.render(1.0, &mut self.palette);
        }
        for (i, (a, s)) in self.actors.iter_mut().zip(&s.actors).enumerate() {
            need(s.previous.0.is_finite() && s.previous.1.is_finite(), "npcs")?;
            a.player.restore(&s.player, &self.content.people[self.npcs.character(i)].character)?;
            a.action = s.action;
            a.previous = s.previous;
            a.dead = s.dead;
        }
        for &(character, event) in &s.markers {
            self.anim_events.push(AnimEvent { character, event });
        }
        self.prompt = s.prompt;
        self.choices = s.choices;
        self.choice_focus = s.choice_focus.min(s.choices.saturating_sub(1));
        self.inspected = s.inspected;
        self.fade = s.fade;
        self.camera = s.camera;
        let resumed = self.scheduler.as_mut().is_some_and(|sched| sched.restore_every_step(s.steps));
        need(resumed, "steps")
    }

    fn explodes(&self, p: &super::StageProp) -> bool {
        self.explosives.iter().any(|(_, c)| c.body == p.prop.body)
    }
}
