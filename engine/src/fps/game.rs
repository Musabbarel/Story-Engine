//! A whole first-person game: a [`Stage`] from data files, drawn, heard and saved, with [`Rules`] for what the
//! data cannot say.

use std::path::Path;

use glam::Vec3;

use super::hud;
use super::run::{FirstPerson, MenuChoice};
use super::sound::SoundBank;
use super::stage::{Happened, Saved, Stage, StageSave};
use super::view::View;
use super::walk::Pad;
use crate::audio::Audio;
use crate::combat::Damage;
use crate::core::error::{EngineError, Errors};
use crate::core::input::{ActionMap, StepInput};
use crate::core::measure::Scopes;
use crate::render::{Mirror, Outcome, Renderer};
use crate::save::{SaveStore, Settings, SubtitleSize};
use crate::ui::{DEFAULT_FONT, Font, Size, Ui};

const SLOT: &str = "auto";
const MAX_SAVE: u64 = 16 * 1024 * 1024;

/// What a game adds to its [`Stage`]. Every method has a default: `impl Rules for MyGame {}` is a game.
///
/// Steps are 1/60 s. Look names up once, in [`start`](Self::start): `stage.prop("target_01")?`, `stage.slot`,
/// `stage.event`, `stage.content.sounds.id`, `stage.content.effects.id`; an unknown one is an error with the
/// closest name. Nothing here may allocate after `start`, `load` and `loaded`.
#[allow(unused_variables)]
pub trait Rules {
    /// The stage is as its files say: at the start of the game and again after every reset.
    fn start(&mut self, stage: &mut Stage) -> Result<(), Errors> {
        Ok(())
    }

    // ------------------------------------------------------------ a step, in this order

    /// First in every step. `Some(feet of the player)`: the game is somewhere else, and the stage stands still with
    /// its keys for reset and load; [`draw`](Self::draw), [`hud`](Self::hud) and [`sounds`](Self::sounds) should
    /// then return true.
    fn away(&mut self, stage: &mut Stage, pad: Pad) -> Option<Vec3> {
        None
    }
    /// Before the stage's step. Move `Still` props here.
    fn step(&mut self, stage: &mut Stage, pad: Pad) {}
    /// After the stage's step: a prop (index into `stage.props`) was hit.
    fn hit(&mut self, stage: &mut Stage, prop: usize, damage: &Damage) {}
    /// The player used the interactable of this name. Doors, items and carrying are done already.
    fn interacted(&mut self, stage: &mut Stage, name: &str) {}
    /// The story, an item or [`Stage::raise`] raised this event of the story.
    fn event(&mut self, stage: &mut Stage, name: &str) {}
    /// The player has no health left. False: back to the last checkpoint, or to the start without one.
    fn died(&mut self, stage: &mut Stage) -> bool {
        false
    }

    // ------------------------------------------------------------ picture and sound

    /// Once, when the models are on the GPU. [`Models::more`](super::Models::more) holds those of `models` in
    /// `stage.ron`; `view.env` is the light.
    fn loaded(&mut self, stage: &Stage, view: &mut View, renderer: &mut Renderer) -> Result<(), Errors> {
        Ok(())
    }
    /// Before the stage is drawn. True: it is not, and `view.camera` is set here.
    fn draw(&mut self, stage: &Stage, view: &mut View, aspect: f32, alpha: f32) -> Result<bool, EngineError> {
        Ok(false)
    }
    /// Before the stage's HUD. True: leave that out.
    fn hud(&mut self, stage: &Stage, ui: &mut Ui, fps: u32) -> bool {
        false
    }
    /// Before the stage's sounds of this frame. True: leave them, and place the listener here.
    fn sounds(&mut self, stage: &mut Stage, audio: &mut Audio, bank: &SoundBank) -> bool {
        false
    }
    /// A row in the pause menu.
    fn menu(&self) -> Option<MenuChoice> {
        None
    }

    // ------------------------------------------------------------ saves

    /// Puts what must outlast a save into `out`, at every checkpoint: `out.set(&self.state)`. On the frame thread: no allocation.
    fn save(&self, out: &mut Saved) {}
    /// The stage is as it was when saved. `self.state = saved.get()?`; what is not taken from there stays as it
    /// is now. On an error nothing may have changed here; the stage goes back too.
    fn load(&mut self, stage: &mut Stage, saved: &Saved) -> Result<(), Errors> {
        Ok(())
    }
    /// Where saves go, for a game with slots of its own.
    fn open_saves(&mut self, dir: &Path, version: &str) -> Result<(), Errors> {
        Ok(())
    }
}

/// A game without rules of its own.
impl Rules for () {}

pub struct Game<R> {
    pub stage: Stage,
    pub rules: R,
    /// Where the player is while the rules are `away`.
    away: Option<Vec3>,
    /// Event of `end_event` in `stage.ron`.
    end: Option<u16>,
    /// The end was raised; its subtitle is still up.
    ending: bool,
    /// The end screen is up and the stage stands still, until a reset or a load.
    pub ended: bool,
    /// Of the whole session: it moves what is animated in shaders.
    steps: u64,
    saves: Option<SaveStore<StageSave>>,
    /// This run has written or loaded a checkpoint; death goes back there.
    saved: bool,
    language: String,
    bank: Option<SoundBank>,
    view: Option<View>,
    ui: Ui<'static>,
}

impl<R: Rules> Game<R> {
    pub fn new(stage: Stage, mut rules: R) -> Result<Game<R>, Errors> {
        let mut stage = stage;
        rules.start(&mut stage)?;
        let name = &stage.content.def.end_event;
        let end = if name.is_empty() { None } else { Some(stage.event(name)?) };
        let mut ui = Ui::new(Font::load(DEFAULT_FONT, 1080, false)?, 1920, 4096);
        ui.clear();
        Ok(Game {
            stage,
            rules,
            away: None,
            end,
            ending: false,
            ended: false,
            steps: 0,
            saves: None,
            saved: false,
            language: String::new(),
            bank: None,
            view: None,
            ui,
        })
    }

    /// The stage and the rules as they started. Allocates.
    pub fn reset(&mut self) {
        self.saved = false;
        (self.ending, self.ended) = (false, false);
        // The files were read once already: this only fails when they changed under the running game.
        if let Err(e) = self.stage.reset().and_then(|()| self.rules.start(&mut self.stage)) {
            eprintln!("{e}");
        }
        self.stage.story.set_language(&self.language);
    }

    /// Back to the last save. Prints why not and shows it, and then nothing has changed. Allocates.
    pub fn load_checkpoint(&mut self) -> bool {
        let loaded = self.load();
        self.saved |= loaded.is_ok();
        if let Err(e) = &loaded {
            eprintln!("{e}");
        }
        self.stage.show(if loaded.is_ok() { "hud.loaded" } else { "hud.load_failed" }, 3.0);
        loaded.is_ok()
    }

    fn load(&mut self) -> Result<(), Errors> {
        let store = self.saves.as_ref().ok_or_else(|| super::level::fail("saves", "no folder yet", "set_save_dir"))?;
        let save = store.load_bounded(SLOT, MAX_SAVE)?;
        self.resume(&save.game, &save.story)
    }

    /// What `load_checkpoint` does with the save once it is read.
    pub fn resume(&mut self, save: &StageSave, story: &crate::story::SaveState) -> Result<(), Errors> {
        let mut before = self.stage.restored(save, story)?;
        std::mem::swap(&mut self.stage, &mut before);
        if let Err(e) = self.rules.load(&mut self.stage, &save.rules) {
            self.stage = before;
            return Err(e);
        }
        self.stage.story.set_language(&self.language);
        (self.ending, self.ended) = (false, false);
        Ok(())
    }

    /// Everything a save holds besides the story's part.
    pub fn save(&self) -> StageSave {
        save_over(&self.stage, &self.rules, None)
    }

    /// All simulation state as text: two runs are the same when this is. Allocates; for tests.
    pub fn snapshot(&mut self) -> String {
        let mut rules = Saved::default();
        self.rules.save(&mut rules);
        format!("{}\nrules {}", self.stage.snapshot(), serde_json::to_string(&rules).unwrap_or_default())
    }

    /// Makes the HUD of this frame.
    pub fn draw_ui(&mut self, fps: u32) -> &Ui<'static> {
        self.ui.clear();
        if self.ended {
            let credits = &self.stage.content.def.credits;
            let hint = hud::line(&self.stage.story, "end.hint");
            hud::credits(&mut self.ui, &credits.game, &credits.author, if hint == "?" { "" } else { hint });
        } else if !self.rules.hud(&self.stage, &mut self.ui, fps) {
            self.stage.hud(&mut self.ui, fps);
        }
        &self.ui
    }

    fn checkpoint(&mut self) {
        self.stage.checkpoints += 1;
        let written = self.saves.as_ref().is_some_and(|store| {
            let (stage, rules) = (&self.stage, &self.rules);
            store
                .checkpoint_with(SLOT, SLOT, stage.steps / 60, &stage.story, |old| save_over(stage, rules, old))
                .is_ok()
        });
        self.saved |= written;
        self.stage.show(if written { "hud.saved" } else { "hud.save_failed" }, 3.0);
    }

    fn dispatch(&mut self) {
        // The names are borrowed from the stage's story, which the rules may change.
        let content = self.stage.content.clone();
        // Bounded: an event whose rule raises it again would never end.
        for _ in 0..self.stage.happened.capacity() {
            let Some(happened) = self.stage.happened.drain().next() else { return };
            match happened {
                Happened::Interacted(id, _) => self.rules.interacted(&mut self.stage, content.interactable(id)),
                Happened::Event(id) => {
                    self.ending |= self.end == Some(id);
                    self.rules.event(&mut self.stage, content.event(id));
                }
                Happened::Hit(prop, damage) => self.rules.hit(&mut self.stage, prop, &damage),
                Happened::Died => {
                    if !self.rules.died(&mut self.stage) {
                        if !self.saved || !self.load_checkpoint() {
                            self.reset();
                        }
                        return;
                    }
                }
            }
        }
    }
}

fn save_over(stage: &Stage, rules: &impl Rules, old: Option<StageSave>) -> StageSave {
    let mut save = stage.save_over(old);
    // Rules that save nothing any more must not leave what they saved before.
    save.rules.clear();
    rules.save(&mut save.rules);
    save
}

impl<R: Rules> FirstPerson for Game<R> {
    fn action_map(&self) -> &ActionMap {
        &self.stage.content.map
    }

    fn step(&mut self, input: &StepInput) {
        self.steps += 1;
        let content = self.stage.content.clone();
        let pad = Pad { map: &content.map, input: *input };
        self.away = self.rules.away(&mut self.stage, pad);
        if self.away.is_some() {
            return;
        }
        // A game may do without these two.
        let pressed = |name: &str| content.map.action(name).is_some_and(|a| input.pressed(a));
        if pressed("reset") {
            return self.reset();
        }
        if pressed("load") {
            self.load_checkpoint();
            return;
        }
        if self.ended {
            return;
        }
        self.rules.step(&mut self.stage, pad);
        // What they raised; the stage's step starts a new list.
        self.dispatch();
        self.stage.step(*input);
        self.dispatch();
        // The last words are heard out first.
        self.ended = self.ending && self.stage.story.subtitle().is_none();
        // Without health to lose nobody is dead.
        let dead = self.stage.health.is_dead() && self.stage.health.max() > 0.0;
        if std::mem::take(&mut self.stage.checkpoint) && !dead {
            self.checkpoint();
        }
        if self.saves.as_ref().and_then(SaveStore::poll).is_some_and(|r| r.result.is_err()) {
            self.stage.show("hud.save_failed", 3.0);
        }
    }

    fn text(&self, key: &str) -> &str {
        hud::line(&self.stage.story, key)
    }

    fn position(&self) -> Vec3 {
        self.away.unwrap_or(self.stage.walker.player.position)
    }

    fn set_save_dir(&mut self, dir: &Path, version: &str) -> Result<(), Errors> {
        let store = SaveStore::open_in(dir, version)?;
        store.prime(&self.stage.story, || self.save());
        self.saves = Some(store);
        self.rules.open_saves(dir, version)
    }

    fn settings(&mut self, settings: &Settings) {
        self.stage.camera_effects = settings.camera_dip;
        self.stage.story.hold_to_press = settings.hold_to_press;
        self.ui.subtitle_size = match settings.subtitle_size {
            SubtitleSize::Small => Size::Body,
            SubtitleSize::Medium => Size::Subtitle,
            SubtitleSize::Large => Size::SubtitleLarge,
        };
        self.ui.subtitle_background = settings.subtitle_background;
        self.language.clone_from(&settings.language);
        self.stage.story.set_language(&self.language);
    }

    fn credits(&self) -> (&str, &str) {
        let credits = &self.stage.content.def.credits;
        (&credits.game, &credits.author)
    }

    fn menu_choice(&self) -> Option<MenuChoice> {
        self.rules.menu()
    }

    fn open_audio(&mut self, audio: &Audio) {
        self.bank = Some(self.stage.content.sounds.open(audio));
    }

    fn sounds(&mut self, audio: &mut Audio) {
        if let Some(bank) = &self.bank
            && !self.rules.sounds(&mut self.stage, audio, bank)
        {
            self.stage.play(audio, bank);
        }
    }

    fn load(&mut self, renderer: &mut Renderer) -> Result<(), Errors> {
        self.view = Some(View::new(renderer, self.stage.content.model_paths())?);
        Ok(())
    }

    fn ready(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.models.is_some())
    }

    fn ui(&mut self) -> &mut Ui<'static> {
        &mut self.ui
    }

    fn prepare(&mut self, renderer: &mut Renderer, size: (u32, u32), alpha: f32) -> Result<(), Errors> {
        let Some(view) = &mut self.view else { return Ok(()) };
        if view.collect(renderer, |node| self.stage.is_dynamic(node))? {
            for (material, &(reflectance, roughness, distortion)) in &self.stage.content.def.mirrors {
                view.mirror(renderer, material, Some(Mirror { reflectance, roughness, distortion }))?;
            }
            self.rules.loaded(&self.stage, view, renderer)?;
        }
        view.fit_ui(renderer, &mut self.ui, size)?;
        view.begin((self.steps as f64 + f64::from(alpha)) as f32 / 60.0);
        if view.models.is_none() || self.rules.draw(&self.stage, view, renderer.aspect(), alpha)? {
            return Ok(());
        }
        Ok(self.stage.draw(view, renderer.aspect(), alpha)?)
    }

    fn present(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        hud_fps: Option<u32>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, Errors> {
        if let Some(fps) = hud_fps {
            self.draw_ui(fps);
        }
        let Some(view) = &self.view else { return Ok(Outcome::Skipped) };
        view.present(renderer, &self.ui, size, scopes)
    }
}
