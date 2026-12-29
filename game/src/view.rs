//! Draws a `Game` with the engine's renderer: the level and the two models as loaded packages,
//! daylight with the baked sky light of the level.

use std::path::Path;

use angine_engine::anim::Palette;
use angine_engine::core::error::AngineError;
use angine_engine::core::measure::Scopes;
use angine_engine::particles::{Batches, CAPACITY, Instance};
use angine_engine::render::{
    Baked, Bloom, DrawItem, DrawList, Environment, Fog, Layers, Level, Outcome, ParticleLayer, ProbeGrid, RenderConfig,
    Renderer, Shadow, Sky, Sun, TextureArrayDesc, TextureArrayHandle, TextureData,
};
use angine_engine::story::Space;
use angine_engine::ui::{Align, Rect, Size, WHITE};
use angine_game::{Draw, Game};

use crate::Session;
use angine_pack::Package;
use glam::{Mat4, UVec3, Vec2, Vec3};

pub const FOV: f32 = 1.2;
/// The hands keep this field of view whatever the scene uses.
const HAND_FOV: f32 = 1.2;
/// Towards the sun.
const SUN: Vec3 = Vec3::new(0.45, 0.8, 0.4);
const SPRITE: u32 = 32;

/// The baked light of the level's one zone, kept for the probes of what moves.
struct Probes {
    origin: Vec3,
    spacing: Vec3,
    counts: UVec3,
    probes: Vec<[u32; 6]>,
}

impl Probes {
    fn at(&self, position: Vec3) -> Baked {
        let grid = ProbeGrid { origin: self.origin, spacing: self.spacing, counts: self.counts, probes: &self.probes };
        Baked::Probe(grid.sample(position))
    }
}

struct Models {
    world: Level,
    person: Level,
    hands: Level,
    /// Instances of the world by node.
    of_node: Vec<Vec<u32>>,
    /// Items that never move, ready to push.
    fixed: Vec<DrawItem>,
}

pub struct View {
    pub renderer: Renderer,
    env: Environment,
    probes: Option<Probes>,
    sprites: TextureArrayHandle,
    draws: DrawList,
    models: Option<Models>,
    /// Levels that have arrived, in the order asked.
    arrived: Vec<Level>,
    particles: (Vec<Instance>, Vec<Instance>),
    scopes: Scopes,
    /// Height the UI font textures were uploaded for.
    ui_size: (u32, u32),
}

pub fn config() -> RenderConfig {
    RenderConfig { shadow_size: 1024, ..RenderConfig::default() }
}

/// Soft puff, round point, rain streak, fragment: the layers `effects/*.ron` name.
fn sprites(renderer: &mut Renderer) -> Result<TextureArrayHandle, AngineError> {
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
    /// Asks for the three packages; `ready` says when they are on the GPU. `level` is the package at
    /// `paths[0]`, for its baked light.
    pub fn new(mut renderer: Renderer, level: &Package, paths: [&Path; 3]) -> Result<View, AngineError> {
        let mut env = Environment {
            background: Vec3::new(0.35, 0.5, 0.75),
            ambient_sky: Vec3::new(0.42, 0.48, 0.6),
            ambient_ground: Vec3::new(0.22, 0.2, 0.17),
            sun: Some(Sun { direction: SUN, color: Vec3::new(1.0, 0.92, 0.78) * 0.85 }),
            shadow: Some(Shadow::Sun { radius: 14.0, strength: 0.75 }),
            sky: Some(Sky {
                zenith: Vec3::new(0.16, 0.34, 0.72),
                horizon: Vec3::new(0.62, 0.72, 0.84),
                texture: None,
                stars: 0.0,
                moon: None,
            }),
            fog: Some(Fog { density: 0.008, falloff: 0.1, height: 0.0 }),
            ..Environment::default()
        };
        let mut probes = None;
        if let Some(light) = angine_pack::bake::lighting(level, 0, 0) {
            env.lightmap = Some(renderer.create_lightmap(&light.map)?);
            env.lightmap_intensity = [1.0, 0.0];
            let g = light.grid;
            probes = Some(Probes { origin: g.origin, spacing: g.spacing, counts: g.counts, probes: g.probes.to_vec() });
        }
        renderer.post.bloom = Some(Bloom { threshold: 1.1, intensity: 0.3 });
        renderer.post.exposure = 0.85;
        let sprites = sprites(&mut renderer)?;
        for path in paths {
            renderer.load_level(path)?;
        }
        Ok(View {
            renderer,
            env,
            probes,
            sprites,
            draws: DrawList::with_capacity(1024),
            models: None,
            arrived: Vec::with_capacity(3),
            particles: (Vec::with_capacity(CAPACITY), Vec::with_capacity(CAPACITY)),
            scopes: Scopes::default(),
            ui_size: (0, 0),
        })
    }

    pub fn ready(&self) -> bool {
        self.models.is_some()
    }

    /// Collects finished levels. Allocates once, when the last one arrives.
    fn collect(&mut self, game: &Game) -> Result<(), AngineError> {
        if self.models.is_some() {
            return Ok(());
        }
        while let Some(level) = self.renderer.take_level() {
            self.arrived.push(level?);
        }
        if self.arrived.len() < 3 {
            return Ok(());
        }
        let mut levels = self.arrived.drain(..);
        let (Some(world), Some(person), Some(hands)) = (levels.next(), levels.next(), levels.next()) else {
            return Ok(());
        };
        drop(levels);
        let mut of_node = vec![Vec::new(); world.package.nodes.len()];
        let mut fixed = Vec::new();
        for (i, instance) in world.package.instances.iter().enumerate() {
            of_node[instance.node as usize].push(i as u32);
            if game.is_dynamic(instance.node) {
                continue;
            }
            // Flag 2: merged static geometry, the meshes the baker gave their own UV2.
            let lit = self.env.lightmap.is_some() && instance.flags & 2 != 0;
            let baked = match &self.probes {
                _ if lit => Baked::Lightmap { page: 0, scale: Vec2::ONE, offset: Vec2::ZERO },
                Some(p) => p.at(world.items[i].transform.w_axis.truncate()),
                None => Baked::None,
            };
            fixed.push(DrawItem { baked, casts_shadow: true, ..world.items[i] });
        }
        self.models = Some(Models { world, person, hands, of_node, fixed });
        Ok(())
    }

    fn moving(probes: &Option<Probes>, at: Vec3) -> Baked {
        probes.as_ref().map_or(Baked::None, |p| p.at(at))
    }

    /// Fills the draw list from the game at `alpha` between its last two steps.
    fn fill(&mut self, game: &Game, alpha: f32) -> Result<(), AngineError> {
        let Some(m) = &self.models else { return Ok(()) };
        let (draws, probes) = (&mut self.draws, &self.probes);
        for item in &m.fixed {
            draws.push(*item)?;
        }
        let mut failed = None;
        game.objects(alpha, |what, transform| {
            let at = transform.w_axis.truncate();
            let baked = Self::moving(probes, at + Vec3::Y * 0.3);
            let mut push = |item: DrawItem| {
                let item = DrawItem { transform, baked, casts_shadow: true, ..item };
                failed = failed.take().or(draws.push(item).err());
            };
            match what {
                Draw::Node(node) => {
                    for &i in &m.of_node[node as usize] {
                        push(m.world.items[i as usize]);
                    }
                }
                Draw::Piece(piece) => {
                    let p = &m.world.package.pieces[piece as usize];
                    for mesh in p.first_mesh..p.first_mesh + p.mesh_count {
                        let record = &m.world.package.meshes[mesh as usize];
                        let material = (record.material as usize).min(m.world.materials.len() - 1);
                        push(DrawItem::new(m.world.meshes[mesh as usize], m.world.materials[material], transform));
                    }
                }
            }
        });
        game.characters(alpha, |_, transform, palette, _| {
            let at = transform.w_axis.truncate();
            let baked = Self::moving(probes, at + Vec3::Y);
            match draws.push_pose(palette) {
                Ok(pose) => {
                    for item in &m.person.items {
                        let item = DrawItem { transform, baked, casts_shadow: true, pose: Some(pose), ..*item };
                        failed = failed.take().or(draws.push(item).err());
                    }
                }
                Err(e) => failed = Some(e),
            }
        });
        let mut palette = Palette::default();
        let (hands, held) = game.hands(alpha, &mut palette);
        let baked = Self::moving(probes, game.eye(alpha).0);
        let pose = Some(draws.push_pose(&palette)?);
        for item in &m.hands.items {
            draws.push(DrawItem { transform: hands, baked, pose, held: true, ..*item })?;
        }
        if let Some((node, at)) = held {
            let scale = Mat4::from_scale(angine_game::world::node_pose(game.level(), node).2);
            for &i in &m.of_node[node as usize] {
                draws.push(DrawItem { transform: at * scale, baked, held: true, ..m.world.items[i as usize] })?;
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// One frame of `size` pixels: the world, then the HUD or the pause menu under `cursor`.
    pub fn draw(
        &mut self,
        session: &mut Session,
        size: (u32, u32),
        alpha: f32,
        fps: u32,
        cursor: [f32; 2],
    ) -> Result<Outcome, AngineError> {
        let game = &mut session.game;
        self.collect(game)?;
        if size != self.ui_size {
            game.resize_ui(size.0, size.1)?;
            let ui = game.ui_mut();
            self.renderer.set_ui_textures(&ui.font, &[])?;
            self.ui_size = size;
        }
        self.draws.clear();
        self.env.time += 1.0 / 60.0;
        self.fill(game, alpha)?;
        let camera = game.camera(alpha, FOV, self.renderer.aspect()).with_held_fov(HAND_FOV);
        {
            let batches = game.particles(alpha);
            for (mine, theirs) in [(&mut self.particles.0, batches.alpha), (&mut self.particles.1, batches.additive)] {
                mine.clear();
                mine.extend_from_slice(theirs);
            }
        }
        if session.paused {
            session.menu(cursor);
        }
        let game = &mut session.game;
        if !session.paused {
            game.draw_ui(fps);
        }
        if self.models.is_none() {
            let text = game.world().story.id(Space::Line, "menu.loading").map(|id| game.world().story.text(id));
            let text = text.unwrap_or("?").to_owned();
            let ui = game.ui_mut();
            ui.clear();
            let screen = ui.screen();
            ui.text(Rect(0.0, 500.0, screen.2, 80.0), &text, Size::Large, Align::Center, WHITE);
        }
        let batches = Batches { alpha: &self.particles.0, additive: &self.particles.1 };
        let layers = Layers {
            ui: Some(game.ui_mut()),
            particles: Some(ParticleLayer { batches: &batches, sprites: self.sprites }),
        };
        self.renderer.draw_layers(size, &camera, &self.env, &self.draws, &layers, &mut self.scopes)
    }

    pub fn scopes(&self) -> &Scopes {
        &self.scopes
    }
}
