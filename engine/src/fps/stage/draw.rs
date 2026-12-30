//! What a stage looks and sounds like between its last two steps.

use glam::{Mat4, Quat, Vec3};

use super::{Stage, step};
use crate::anim::Palette;
use crate::audio::{Audio, Bus, PlayOptions};
use crate::combat::ActionDef;
use crate::core::error::EngineError;
use crate::fps::draw::{Draw, fractured};
use crate::fps::level::{Prop, node_pose};
use crate::fps::sound::{SoundBank, listen};
use crate::fps::view::{FOV, View};
use crate::fps::{Toss, camera, hands, hud, people};
use crate::particles::{Batches, Instance};
use crate::physics::Pose;
use crate::render::Light;
use crate::ui::Ui;

/// Rows of the key list: the lines `keys.<name>` and `keys.<name>.key`, those the language file has.
const KEYS: [&str; 12] =
    ["move", "run", "jump", "crouch", "use", "fire", "reload", "drop", "slot", "wheel", "load", "reset"];

fn matrix(p: Pose) -> Mat4 {
    Mat4::from_rotation_translation(p.rotation(), p.position())
}

impl Stage {
    fn all_props(&self) -> impl Iterator<Item = &Prop> {
        self.props.iter().map(|p| &p.prop).chain(&self.items)
    }

    /// True for a level node that moves or breaks: it is not drawn with the fixed ones.
    pub fn is_dynamic(&self, node: u32) -> bool {
        self.all_props().map(|p| p.node).chain(self.breakables.iter().copied()).any(|n| n == node)
    }

    /// The eye between the last two steps, with landing dip and shake.
    pub fn eye_at(&self, alpha: f32) -> Vec3 {
        camera::eye(&self.walker, alpha, self.camera_effects.then_some((&self.booms, self.steps)))
    }

    /// Every moving or breakable thing of the level, interpolated.
    pub fn objects(&self, alpha: f32, mut emit: impl FnMut(Draw, Mat4)) {
        let level = &self.content.level;
        let scale = |node: u32| Mat4::from_scale(node_pose(level, node).1);
        for p in self.all_props() {
            if let Some(body) = p.body.and_then(|h| self.bodies.get(h)) {
                emit(Draw::Node(p.node), matrix(body.pose_between(alpha)) * scale(p.node));
            }
        }
        // Thrown ones in flight.
        for (_, charge) in self.explosives.iter() {
            let slot = self.content.slots.iter().position(|s| s.thrown.is_some_and(|t| t.kind == charge.kind));
            if let (Some(slot), Some(body)) = (slot, charge.body.and_then(|h| self.bodies.get(h))) {
                let node = self.items[slot].node;
                emit(Draw::Node(node), matrix(body.pose_between(alpha)) * scale(node));
            }
        }
        self.fractures.draw(&self.bodies, alpha, |mesh, pose| {
            let (what, whole) = fractured(&self.breakables, mesh);
            let scale = match what {
                Draw::Node(node) if whole => scale(node),
                _ => Mat4::IDENTITY,
            };
            emit(what, matrix(pose) * scale);
        });
    }

    /// (NPC index, model matrix, bone palette, dead) of every person.
    pub fn characters(&self, alpha: f32, emit: impl FnMut(usize, Mat4, &Palette, bool)) {
        people::poses(&self.actors, &self.npcs, &self.content.people, alpha, emit);
    }

    /// The hands' model matrix (their palette goes into `palette`), and the level node of the held item with its
    /// model matrix.
    pub fn hands(&self, alpha: f32, palette: &mut Palette) -> Option<(Mat4, Option<(u32, Mat4)>)> {
        let (rig, player) = (self.content.hands.as_ref()?, self.hands.as_ref()?);
        let model = self.hands_matrix(self.eye_at(alpha));
        player.render(alpha, palette);
        // Between the release and the next one, the hand is empty.
        let let_go = matches!(self.toss, Toss::Recover(_));
        let held = self
            .current
            .filter(|&i| !(self.content.slots[i].thrown.is_some() && let_go))
            .map(|i| (self.items[i].node, hands::socket(&rig.skeleton, palette, model)));
        Some((model, held))
    }

    /// Particles between the last two steps.
    pub fn batches(&mut self, alpha: f32) -> Batches<'_> {
        let camera = step::camera(self.eye(), self.view());
        self.particles.pack(&camera, alpha)
    }

    /// Fills a frame of `view` with the whole stage, its lights and its camera.
    pub fn draw(&mut self, view: &mut View, aspect: f32, alpha: f32) -> Result<(), EngineError> {
        let Some(m) = &view.models else { return Ok(()) };
        let draws = &mut view.draws;
        m.level.fixed(draws)?;
        let mut failed = None;
        self.objects(alpha, |what, transform| {
            failed = failed.take().or(m.level.moving(draws, what, transform).err());
        });
        self.characters(alpha, |i, transform, palette, _| {
            let model = &m.people[self.npcs.character(i)];
            failed = failed.take().or(m.level.person(draws, model, transform, palette).err());
        });
        let (eye, mut palette) = (self.eye_at(alpha), Palette::default());
        // The story's camera is not the player's.
        let hands = if self.camera.is_some() { None } else { self.hands(alpha, &mut palette) };
        if let (Some((matrix, held)), Some(model)) = (hands, &m.hands) {
            m.level.hands(draws, model, (matrix, &palette), held, eye)?;
        }
        failed.map_or(Ok(()), Err)?;
        view.camera = Some(match self.camera {
            Some(at) => {
                let (_, turn, position) = at.to_scale_rotation_translation();
                camera::camera(position, turn, FOV, aspect, 200.0)
            }
            None => camera::camera(eye, self.view(), FOV, aspect, 200.0).with_held_fov(FOV),
        });
        for (position, color) in self.booms.flashes(self.steps) {
            view.light(Light { position: position + Vec3::Y * 0.6, range: 14.0, color, spot: None });
        }
        view.particles(self.batches(alpha));
        if let Some((_, Some((_, held)))) = hands {
            self.muzzle_flash(alpha, held, &mut view.glowing);
        }
        Ok(())
    }

    /// Adds the muzzle flash, at the barrel of the gun held by the hand socket `held` (from `hands`).
    pub fn muzzle_flash(&mut self, alpha: f32, held: Mat4, out: &mut Vec<Instance>) {
        let camera = step::camera(Vec3::ZERO, Quat::IDENTITY);
        for &i in self.flash.pack(&camera, alpha).additive {
            let position = held.transform_point3(i.position.into()).into();
            out.push(Instance { position, ..i });
        }
    }

    /// The HUD: crosshair, prompt, dialogue, key list, what is left of the item in hand, health once hurt, notices.
    pub fn hud(&self, ui: &mut Ui, fps: u32) {
        let screen = ui.screen();
        if self.fade.0 > 0.0 {
            ui.rect(screen, 0.0, [0, 0, 0, (self.fade.0 * 255.0) as u8]);
        }
        if self.camera.is_none() {
            ui.crosshair();
        }
        // Not over a running dialogue, which the prompt would overlap.
        if let Some((prompt, disabled)) = self.prompt.filter(|_| self.story.idle()) {
            ui.prompt(self.story.text(disabled.unwrap_or(prompt)), self.story.hold_progress());
        }
        if let Some(line) = self.inspected {
            ui.subtitle(None, [self.story.text(line)]);
        }
        let choices = hud::dialogue(ui, &self.story, self.choice_focus);
        if self.content.def.timings {
            hud::timings(ui, fps, self.scheduler());
        }
        // The dialogue's choices stand where the key list does.
        if choices == 0 {
            hud::keys(ui, &self.story, &KEYS);
        }
        if let Some(i) = self.current {
            let weapon = &self.weapons[i];
            match (self.content.slots[i].thrown, self.content.item(i).action) {
                (Some(t), _) => hud::counter(ui, format_args!("{}", self.stock[t.stock])),
                // A blade has nothing to count.
                (_, ActionDef::Melee(_)) => {}
                _ => hud::counter(ui, format_args!("{} / {}", weapon.ammo(), weapon.reserve())),
            }
        }
        if self.health.current() < self.health.max() {
            hud::health(ui, self.health.current() / self.health.max());
        }
        if self.notice.1 > 0 {
            hud::notice(ui, hud::line(&self.story, self.notice.0));
        }
    }

    /// Plays what happened since the last call.
    pub fn play(&mut self, audio: &mut Audio, bank: &SoundBank) {
        listen(audio, self.eye(), self.view());
        let player = &self.walker.player;
        for (sound, at) in self.sounds.drain() {
            // The player's own steps are soft while crouched.
            let soft = Some(sound) == self.content.own.step && at == player.position && player.is_crouching();
            bank.play_at(audio, sound, at, if soft { 0.2 } else { 0.6 });
        }
        let voice = self.voice.take();
        if (std::mem::take(&mut self.hush) || voice.is_some())
            && let Some(old) = self.speaking.take()
        {
            let _ = audio.stop(old);
        }
        if let Some(voice) = voice.and_then(|v| bank.get(v)) {
            // A full queue drops it; the mixer counts that.
            let options = PlayOptions { bus: Bus::Voice, priority: 200, ..Default::default() };
            self.speaking = audio.play(voice, options).ok();
        }
    }
}
