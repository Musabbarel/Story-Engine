//! Draws a first-person game: loads the models in the background, keeps the draw list, light, particles and
//! camera of a frame, and draws them under the UI. A frame is `begin`, then whatever fills it, then `present`.

use std::path::{Path, PathBuf};

use glam::{Vec2, Vec3};

use super::draw::{LevelView, daylight};
use super::level::fail;
use crate::core::error::{EngineError, Errors};
use crate::core::measure::Scopes;
use crate::core::names::closest;
use crate::particles::{Batches, CAPACITY, Instance};
use crate::render::{
    Bloom, Camera, DrawList, Environment, Layers, Level, Light, MAX_LIGHTS, Mirror, Outcome, ParticleLayer, Renderer,
    TextureArrayDesc, TextureArrayHandle, TextureData,
};
use crate::ui::{DEFAULT_FONT, Font, Ui};

/// Vertical field of view of the player and of the hands, radians.
pub const FOV: f32 = 1.2;
const SPRITE: u32 = 32;
/// Files `Renderer::load_level` takes at a time.
const QUEUE: usize = 8;
/// Things in one frame before the list grows, which allocates.
const DRAWS: usize = 4096;

/// Packages for [`View::new`], each written by `story_engine_pack::cached`.
#[derive(Clone, Debug, Default)]
pub struct ModelPaths {
    pub level: PathBuf,
    /// In the order of the characters.
    pub people: Vec<PathBuf>,
    pub hands: Option<PathBuf>,
    /// The game's own, such as vehicles.
    pub more: Vec<PathBuf>,
}

/// The models of a [`View`], on the GPU.
pub struct Models {
    pub level: LevelView,
    pub people: Vec<Level>,
    pub hands: Option<Level>,
    pub more: Vec<Level>,
}

pub struct View {
    /// [`daylight`] until changed; the level's baked light goes in when it has loaded.
    pub env: Environment,
    /// Used for this frame in place of `env`: another place, without the light of this level.
    pub other_env: Option<Environment>,
    /// `None`: nothing is drawn.
    pub camera: Option<Camera>,
    pub draws: DrawList,
    /// `None` until everything has loaded.
    pub models: Option<Models>,
    alpha: Vec<Instance>,
    /// Particles that glow, such as a muzzle flash.
    pub glowing: Vec<Instance>,
    sprites: TextureArrayHandle,
    paths: Vec<PathBuf>,
    people: usize,
    hands: bool,
    asked: usize,
    arrived: Vec<Level>,
    ui_size: (u32, u32),
}

/// Soft puff, round point, rain streak, fragment: the `layer` 0 to 3 of an effect file.
fn sprites(renderer: &mut Renderer) -> Result<TextureArrayHandle, EngineError> {
    let mut pixels = Vec::with_capacity((4 * SPRITE * SPRITE * 4) as usize);
    for layer in 0..4 {
        for y in 0..SPRITE {
            for x in 0..SPRITE {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / SPRITE as f32 * 2.0 - 1.0;
                let round = (1.0 - p.length_squared()).max(0.0);
                let alpha = match layer {
                    0 => round * round,
                    1 => round.sqrt(),
                    2 => (1.0 - p.x.abs() * 12.0).max(0.0) * (1.0 - p.y.abs()),
                    _ => f32::from(p.x.abs() < 0.8 && p.y.abs() < 0.55 && p.x + p.y < 0.85),
                };
                pixels.extend([255, 255, 255, (alpha * 255.0) as u8]);
            }
        }
    }
    renderer.create_texture_array(&TextureArrayDesc {
        width: SPRITE,
        height: SPRITE,
        srgb: true,
        data: TextureData::Rgba8 { layers: 4, pixels: &pixels, generate_mips: true },
    })
}

impl View {
    /// Asks for the packages; [`collect`](Self::collect) says when they are on the GPU.
    pub fn new(renderer: &mut Renderer, paths: ModelPaths) -> Result<View, EngineError> {
        renderer.post.bloom = Some(Bloom { threshold: 1.1, intensity: 0.3 });
        renderer.post.exposure = 0.85;
        let (people, hands) = (paths.people.len(), paths.hands.is_some());
        let all: Vec<PathBuf> =
            [paths.level].into_iter().chain(paths.people).chain(paths.hands).chain(paths.more).collect();
        let mut view = View {
            env: daylight(),
            other_env: None,
            camera: None,
            draws: DrawList::with_capacity(DRAWS),
            models: None,
            alpha: Vec::with_capacity(CAPACITY),
            glowing: Vec::with_capacity(CAPACITY),
            sprites: sprites(renderer)?,
            arrived: Vec::with_capacity(all.len()),
            paths: all,
            people,
            hands,
            asked: 0,
            ui_size: (0, 0),
        };
        view.ask(renderer)?;
        Ok(view)
    }

    fn ask(&mut self, renderer: &mut Renderer) -> Result<(), EngineError> {
        while self.asked < self.paths.len() && self.asked - self.arrived.len() < QUEUE {
            renderer.load_level(&self.paths[self.asked])?;
            self.asked += 1;
        }
        Ok(())
    }

    /// Takes the models that have arrived. True once, when the last one has: `models` is there from then on.
    /// `is_dynamic` names the level nodes the game places itself every frame.
    pub fn collect(&mut self, renderer: &mut Renderer, is_dynamic: impl Fn(u32) -> bool) -> Result<bool, EngineError> {
        if self.models.is_some() {
            return Ok(false);
        }
        while let Some(level) = renderer.take_level() {
            self.arrived.push(level?);
        }
        self.ask(renderer)?;
        if self.arrived.len() < self.paths.len() {
            return Ok(false);
        }
        let mut levels = std::mem::take(&mut self.arrived).into_iter();
        let Some(level) = levels.next() else { return Ok(false) };
        let people = levels.by_ref().take(self.people).collect();
        let hands = if self.hands { levels.next() } else { None };
        // Particles keep their own copy of the probes, those of the first zone.
        renderer.set_particle_probes(level.light.as_ref().map(|l| l.probes(Vec3::ZERO)));
        let level = LevelView::new(level, is_dynamic);
        level.light(&mut self.env);
        self.models = Some(Models { level, people, hands, more: levels.collect() });
        Ok(true)
    }

    /// Makes the level's material of this name a mirror (`MaterialDesc::mirror`). Needs the models and
    /// `RenderConfig::mirror_scale` above 0.
    pub fn mirror(&self, renderer: &mut Renderer, material: &str, mirror: Option<Mirror>) -> Result<(), EngineError> {
        let Some(models) = &self.models else { return Err(fail("mirror", "no level yet", "after loading")) };
        let level = &models.level.level;
        let names = || level.package.materials.iter().map(|m| level.package.name(m.name));
        let i = names().position(|n| n == material).ok_or_else(|| {
            fail("mirror", format!("no material `{material}` in the level"), closest(material, names()))
        })?;
        renderer.set_mirror(level.materials[i], mirror).map(drop)
    }

    /// Makes the UI anew for a screen of another size. Allocates then.
    pub fn fit_ui(
        &mut self,
        renderer: &mut Renderer,
        ui: &mut Ui<'static>,
        size: (u32, u32),
    ) -> Result<(), EngineError> {
        if size != self.ui_size && size.0 > 0 && size.1 > 0 {
            let style = (ui.subtitle_size, ui.subtitle_background);
            *ui = Ui::new(Font::load(DEFAULT_FONT, size.1, false)?, size.0, 4096);
            (ui.subtitle_size, ui.subtitle_background) = style;
            renderer.set_ui_textures(&ui.font, &[])?;
            self.ui_size = size;
        }
        Ok(())
    }

    /// Empties the frame. `seconds` of play so far move what is animated in shaders.
    pub fn begin(&mut self, seconds: f32) {
        self.draws.clear();
        self.alpha.clear();
        self.glowing.clear();
        self.other_env = None;
        self.camera = None;
        self.env.time = seconds;
        self.env.lights = [None; MAX_LIGHTS];
    }

    /// Adds particles, as from `Particles::pack`.
    pub fn particles(&mut self, batches: Batches) {
        self.alpha.extend_from_slice(batches.alpha);
        self.glowing.extend_from_slice(batches.additive);
    }

    /// Adds a light while there is a free place; more than `MAX_LIGHTS` are left out.
    pub fn light(&mut self, light: Light) {
        if let Some(free) = self.env.lights.iter_mut().find(|l| l.is_none()) {
            *free = Some(light);
        }
    }

    /// Draws the frame under `ui`.
    pub fn present(
        &self,
        renderer: &mut Renderer,
        ui: &Ui<'static>,
        size: (u32, u32),
        scopes: &mut Scopes,
    ) -> Result<Outcome, Errors> {
        // While loading there is no camera, but levels only arrive while frames are drawn.
        let nowhere = || Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, FOV, renderer.aspect(), 0.05, 200.0);
        let camera = self.camera.unwrap_or_else(nowhere);
        let batches = Batches { alpha: &self.alpha, additive: &self.glowing };
        let particles = Some(ParticleLayer { batches: &batches, sprites: self.sprites });
        let layers = Layers { ui: Some(ui), particles };
        let env = self.other_env.as_ref().unwrap_or(&self.env);
        Ok(renderer.draw(size, &camera, env, &self.draws, &layers, scopes)?)
    }
}

/// `dir/name.pak`.
pub fn pak(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.pak"))
}
