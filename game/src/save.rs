//! Between-step checkpoints. Build and validate a replacement world before swapping it in.
use crate::{
    Game,
    content::{EVENTS, ITEMS},
    drive::{Away, AwaySave, Place},
    world::{CRATES, TARGET_STEPS, Toss, World},
};
use angine_engine::{
    anim::{AnimEvent, PlayerSave},
    combat::{BallisticsSave, ExplosivesSave, MeleeSave, WeaponSave},
    core::{error::AngineError, pool::Handle},
    fracture::FracturesSave,
    npc::NpcsBodiesSave,
    physics::{BodiesSave, Body, CharacterSave},
    save::SaveStore,
    story::{InteractionSave, SaveState},
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
const SLOT: &str = "auto";
/// The slot of a place away from the yard.
fn slot_of(place: Place) -> &'static str {
    if place == Place::Road { "road" } else { "lake" }
}

#[derive(Serialize, Deserialize)]
struct ActorSave {
    player: PlayerSave,
    action: u16,
    previous: (Vec3, f32),
    dead: bool,
}
#[derive(Serialize, Deserialize)]
struct SaveData {
    steps: u64,
    checkpoints: u32,
    bodies: BodiesSave,
    player: CharacterSave,
    previous_feet: Vec3,
    yaw: f32,
    pitch: f32,
    walked: f32,
    door_open: bool,
    targets: Vec<(u32, u32)>,
    items: Vec<Option<Handle<Body>>>,
    owned: [bool; 4],
    explosives: ExplosivesSave,
    grenades: u8,
    toss: Toss,
    current: Option<usize>,
    wanted: Option<usize>,
    carried: Option<usize>,
    weapons: Vec<WeaponSave>,
    ballistics: BallisticsSave,
    melee: MeleeSave,
    fractures: FracturesSave,
    npcs: NpcsBodiesSave,
    actors: Vec<ActorSave>,
    hands: PlayerSave,
    markers: Vec<(u32, usize)>,
    interaction: InteractionSave,
    prompt: Option<(u16, Option<u16>)>,
    choices: usize,
    #[serde(default)]
    choice_focus: usize,
}
impl SaveData {
    fn capture(w: &World) -> Self {
        Self {
            steps: w.steps,
            checkpoints: w.checkpoints,
            bodies: w.bodies.save(),
            player: w.walker.player.save(),
            previous_feet: w.walker.previous_feet,
            yaw: w.walker.yaw,
            pitch: w.walker.pitch,
            walked: w.walker.walked,
            door_open: w.door_open,
            targets: w.targets.iter().map(|t| (t.left, t.hits)).collect(),
            items: w.items.iter().map(|p| p.body).collect(),
            owned: w.owned,
            explosives: w.explosives.save(),
            grenades: w.grenades,
            toss: w.toss,
            current: w.current,
            wanted: w.wanted,
            carried: w.carried,
            weapons: w.weapons.iter().map(|v| v.save()).collect(),
            ballistics: w.ballistics.save(),
            melee: w.melee.save(),
            fractures: w.fractures.save_with_bodies(&w.bodies),
            npcs: w.npcs.save_with_bodies(),
            actors: w
                .actors
                .iter()
                .map(|a| ActorSave { player: a.player.save(), action: a.action, previous: a.previous, dead: a.dead })
                .collect(),
            hands: w.hands.save(),
            markers: w.anim_events.pending_events().map(|e| (e.character, e.event)).collect(),
            interaction: w.story.interaction_save(),
            prompt: w.prompt,
            choices: w.choices,
            choice_focus: w.choice_focus,
        }
    }

    fn restore(&self, w: &mut World, story: &SaveState) -> Option<()> {
        if self.targets.len() != w.targets.len()
            || self.items.len() != w.items.len()
            || self.weapons.len() != w.weapons.len()
            || self.actors.len() != w.actors.len()
            || self.markers.len() > w.anim_events.capacity()
            || self.markers.iter().any(|&(_, e)| e >= EVENTS.len())
            || self.targets.iter().any(|&(left, hits)| left > TARGET_STEPS || hits >= i32::MAX as u32)
            || self.checkpoints >= i32::MAX as u32
            || !self.previous_feet.is_finite()
            || ![self.yaw, self.pitch, self.walked].iter().all(|x| x.is_finite())
            || self.carried.is_some_and(|i| i >= w.crates.len())
            || [self.current, self.wanted].into_iter().flatten().any(|i| i >= ITEMS.len())
        {
            return None;
        }
        w.bodies.restore(&self.bodies, &w.statics).ok()?;
        w.walker.player.adopt(&self.player, w.walker.player.body(), &w.bodies).ok()?;
        w.bodies.hinge_angle(w.hinge)?;
        // Barrels may be gone; the explosives check theirs.
        for p in w.crates[..CRATES].iter().chain([&w.ball, &w.door]).chain(w.targets.iter().map(|t| &t.prop)) {
            w.bodies.get(p.body?)?;
        }
        w.fractures.adopt(&w.bodies, &self.fractures).ok()?;
        w.explosives.restore(&self.explosives, &w.bodies).ok()?;
        if let Toss::Drawn(c) | Toss::Swinging(c) = self.toss {
            w.explosives.get(c).filter(|c| c.body.is_none())?;
        }
        if self.grenades > w.content.stack {
            return None;
        }
        w.npcs.adopt(&self.npcs, &w.bodies).ok()?;
        w.story.load(story).ok()?;
        if !w.story.resume_interaction(&self.interaction) || self.choices != w.story.choices().len() {
            return None;
        }
        w.steps = self.steps;
        w.checkpoints = self.checkpoints;
        w.walker.previous_feet = self.previous_feet;
        w.walker.yaw = self.yaw;
        w.walker.pitch = self.pitch;
        w.walker.walked = self.walked;
        w.door_open = self.door_open;
        for (t, &(left, hits)) in w.targets.iter_mut().zip(&self.targets) {
            t.left = left;
            t.hits = hits;
        }
        for (i, (p, &h)) in w.items.iter_mut().zip(&self.items).enumerate() {
            if let Some(h) = h {
                w.bodies.get(h)?;
            }
            p.body = h;
            w.weapons[i].restore(w.content.items.get(ITEMS[i])?, &self.weapons[i]).ok()?;
        }
        w.owned = self.owned;
        w.grenades = self.grenades;
        w.toss = self.toss;
        w.current = self.current;
        w.wanted = self.wanted;
        w.carried = self.carried;
        w.ballistics.restore(&self.ballistics).ok()?;
        w.melee.restore(&self.melee).ok()?;
        w.hands.restore(&w.content.hands.character, &self.hands).ok()?;
        w.hands.render(1., &mut w.palette);
        for (a, s) in w.actors.iter_mut().zip(&self.actors) {
            if !s.previous.0.is_finite() || !s.previous.1.is_finite() {
                return None;
            }
            a.player.restore(&w.content.person.character, &s.player).ok()?;
            a.action = s.action;
            a.previous = s.previous;
            a.dead = s.dead;
        }
        for &(character, event) in &self.markers {
            w.anim_events.push(AnimEvent { character, event });
        }
        w.prompt = self.prompt;
        w.choices = self.choices;
        w.choice_focus = self.choice_focus.min(self.choices.saturating_sub(1));
        Some(())
    }
}
pub(crate) struct Saves {
    store: Option<SaveStore<SaveData>>,
    away: Option<SaveStore<AwaySave>>,
}
impl Saves {
    pub fn new() -> Self {
        Self { store: None, away: None }
    }
    pub fn checkpoint(&self, w: &World) -> bool {
        let Some(store) = &self.store else { return false };
        store.checkpoint(SLOT, "checkpoint_01", w.steps / 60, &w.story, SaveData::capture(w)).is_ok()
    }
    pub fn checkpoint_away(&self, a: &Away, story: &angine_engine::story::Story) -> bool {
        let Some(store) = &self.away else { return false };
        let slot = slot_of(a.place);
        store.checkpoint(slot, slot, a.steps / 60, story, a.save()).is_ok()
    }
    pub fn failed(&self) -> bool {
        self.store.as_ref().and_then(SaveStore::poll).is_some_and(|r| r.result.is_err())
            || self.away.as_ref().and_then(SaveStore::poll).is_some_and(|r| r.result.is_err())
    }
}
impl Game {
    pub fn set_save_dir(&mut self, dir: impl Into<PathBuf>) -> Result<(), AngineError> {
        let dir = dir.into();
        self.saves.store = Some(SaveStore::open_in(dir.clone(), env!("CARGO_PKG_VERSION"))?);
        self.saves.away = Some(SaveStore::open_in(dir, env!("CARGO_PKG_VERSION"))?);
        Ok(())
    }
    /// Loads the save of the place the player is in.
    pub fn load_checkpoint(&mut self) -> bool {
        if let Some(place) = self.away.as_ref().map(|a| a.place) {
            let loaded = self.saves.away.as_ref().and_then(|s| s.load_bounded(slot_of(place), 1024 * 1024).ok());
            let back = loaded.and_then(|s| {
                let mut away = Away::new(self.content.clone(), place).ok()?;
                away.adopt(&s.game)?;
                Some(away)
            });
            let ok = back.is_some();
            if let Some(back) = back {
                self.away = Some(Box::new(back));
            }
            if let Some(a) = &mut self.away {
                a.notice = (if ok { "hud.loaded" } else { "hud.load_failed" }, 180);
            }
            return ok;
        }
        let ok = self
            .saves
            .store
            .as_ref()
            .and_then(|s| s.load_bounded(SLOT, 16 * 1024 * 1024).ok())
            .is_some_and(|s| self.resume(&s.game, &s.story));
        self.world.notice = (if ok { "hud.loaded" } else { "hud.load_failed" }, 180);
        ok
    }
    fn resume(&mut self, s: &SaveData, story: &SaveState) -> bool {
        let Ok(mut world) = World::new(self.content.clone()) else { return false };
        if s.restore(&mut world, story).is_none() || !self.scheduler.restore_every_step(s.steps) {
            return false;
        }
        self.world = world;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use angine_engine::core::input::StepInput;
    use std::path::Path;

    #[test]
    fn a_throw_a_lit_fuse_and_blasted_barrels_resume() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut game = Game::load(root.join("assets"), root.join("data")).unwrap();
        let fire = 1u64 << game.action_map().action_names().iter().position(|a| a == "fire").unwrap();
        let held = StepInput { held: fire, pressed: fire, ..StepInput::default() };
        let still = StepInput::default();
        (game.world.owned[3], game.world.wanted) = (true, Some(3));
        (0..30).for_each(|_| game.step(&still));
        let capture = |g: &Game| serde_json::to_vec(&(SaveData::capture(&g.world), g.world.story.save())).unwrap();
        // Saved with the arm drawn back, on the way out, with the fuse lit and after the barrels.
        let mut seen = Vec::new();
        for n in 0..400u32 {
            let input = if n < 20 { held } else { still };
            if n == 200 {
                let barrel = game.world.explosives.iter().next().unwrap().0;
                game.world.explosives.detonate(barrel);
            }
            if [10, 25, 60, 230].contains(&n) {
                let before = capture(&game);
                let (s, story) = serde_json::from_slice(&before).unwrap();
                seen.push((game.world.toss, game.world.explosives.iter().count(), game.world.grenades));
                (0..30).for_each(|_| game.step(if n + 30 < 20 { &held } else { &still }));
                let expected = capture(&game);
                assert!(game.resume(&s, &story), "load at step {n}");
                assert!(capture(&game) == before, "load changes step {n}");
                // Replays the same, with the button as it was.
                (0..30).for_each(|i| game.step(if n + i < 20 { &held } else { &still }));
                if n >= 20 {
                    assert!(capture(&game) == expected, "differs after step {n}");
                }
                assert!(game.resume(&s, &story));
            }
            game.step(&input);
        }
        assert!(matches!(seen[0], (Toss::Drawn(_), 5, 5)), "{seen:?}");
        assert!(matches!(seen[1], (Toss::Swinging(_), 5, 5)), "{seen:?}");
        assert!(matches!(seen[2], (Toss::Ready, 5, 4)), "{seen:?}");
        assert!(seen[3].1 < 4, "{seen:?}");
    }

    #[test]
    fn twenty_checkpoints_match_continuous_play() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut game = Game::load(root.join("assets"), root.join("data")).unwrap();
        let axis = |name: &str| game.action_map().axis_names().iter().position(|a| a == name).unwrap();
        let (walk, turn) = (axis("move_y"), axis("look_x"));
        let jump = 1u64 << game.action_map().action_names().iter().position(|a| a == "jump").unwrap();
        let input = |i: u64| {
            let mut step = StepInput::default();
            step.axes[walk] = if i % 240 < 170 { 1. } else { -1. };
            step.axes[turn] = if i % 90 < 30 { 5. } else { -1. };
            if i % 80 == 1 {
                step.held = jump;
                step.pressed = jump;
            }
            step
        };
        let capture = |g: &Game| serde_json::to_vec(&(SaveData::capture(&g.world), g.world.story.save())).unwrap();
        let mut seed = 71u32;
        for _ in 0..20 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            for _ in 0..1 + seed % 36 {
                game.step(&input(game.world.steps));
            }
            let before = capture(&game);
            let (s, story) = serde_json::from_slice(&before).unwrap();
            for _ in 0..8 {
                game.step(&input(game.world.steps));
            }
            let expected = capture(&game);
            assert!(game.resume(&s, &story), "load at {}", s.steps);
            assert_eq!(game.scheduler.step_count(), s.steps);
            for _ in 0..8 {
                game.step(&input(game.world.steps));
            }
            let got = capture(&game);
            if got != expected {
                let a: serde_json::Value = serde_json::from_slice(&expected).unwrap();
                let b: serde_json::Value = serde_json::from_slice(&got).unwrap();
                for (key, value) in a[0].as_object().unwrap() {
                    assert!(value == &b[0][key], "step {} differs at {key}", s.steps);
                }
                panic!("story or float bits differ at {}", s.steps);
            }
        }
    }
}
