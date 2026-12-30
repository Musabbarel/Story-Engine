//! Draws a `Game` with the engine's renderer: the level and the two models as loaded packages,
//! daylight with the baked sky light of the level. The road and the lake use the same daylight without
//! it, the vehicle and road packages, and a water surface made of triangles from the physics' `Water`.

use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use story_engine::anim::Palette;
use story_engine::core::error::EngineError;
use story_engine::core::measure::Scopes;
use story_engine::fps::LevelView;
use story_engine::fps::draw::daylight;
use story_engine::fps::level::node_pose;
use story_engine::particles::{Batches, CAPACITY, Instance};
use story_engine::render::{
    Bloom, Camera, DrawItem, DrawList, Environment, Layers, Level, Light, MAX_LIGHTS, MaterialDesc, MaterialHandle,
    MeshHandle, Outcome, ParticleLayer, RenderConfig, Renderer, TextureArrayDesc, TextureArrayHandle, TextureData,
    Vertex,
};
use story_engine::vehicle::Water;
use story_engine_game::{Away, Game, Place, Ride};

pub const FOV: f32 = 1.2;
/// The hands keep this field of view whatever the scene uses.
const HAND_FOV: f32 = 1.2;
const SPRITE: u32 = 32;
/// Water cells along one side of the basin, and its half width inside the walls. A cell of 1.5 m keeps
/// three points on the shortest wave.
const CELLS: usize = 36;
const BASIN: f32 = 28.0;
/// How far a car door swings, radians.
const DOOR_SWING: f32 = 1.1;

/// Nodes of `car.glb` and `boat.glb` the simulation turns. `propeller` hangs on `outboard`.
const MOVING: [&str; 11] = [
    "wheel_fl",
    "wheel_fr",
    "wheel_rl",
    "wheel_rr",
    "door_l",
    "door_r",
    "steering_wheel",
    "speed_needle",
    "rpm_needle",
    "outboard",
    "propeller",
];
const OUTBOARD: usize = 9;
const PROPELLER: usize = 10;

struct VehicleModel {
    level: Level,
    /// Index into `MOVING` of every item, by its node or a parent of it.
    part: Vec<Option<usize>>,
    /// Place of each moving node in the model.
    rest: [Mat4; MOVING.len()],
}

impl VehicleModel {
    fn new(level: Level) -> Self {
        let p = &level.package;
        let moving = |mut node: u32| {
            while let Some(n) = p.nodes.get(node as usize) {
                if let Some(i) = MOVING.iter().position(|&m| m == p.name(n.name)) {
                    return Some(i);
                }
                node = n.parent;
            }
            None
        };
        let part = p.instances.iter().map(|i| moving(i.node)).collect();
        let mut rest = [Mat4::IDENTITY; MOVING.len()];
        for (i, n) in p.nodes.iter().enumerate() {
            if let Some(m) = MOVING.iter().position(|&m| m == p.name(n.name)) {
                rest[m] = node_pose(p, i as u32).0;
            }
        }
        VehicleModel { part, rest, level }
    }
}

struct Outdoors {
    car: VehicleModel,
    boat: VehicleModel,
    road: Level,
    pool: Level,
    /// The two halves of a water cell.
    water: [MeshHandle; 2],
    ground: MeshHandle,
    blue: MaterialHandle,
    green: MaterialHandle,
}

/// A flat quad or triangle facing up.
fn flat(renderer: &mut Renderer, corners: &[Vec2]) -> Result<MeshHandle, EngineError> {
    let v: Vec<Vertex> =
        corners.iter().map(|c| Vertex::new(Vec3::new(c.x, 0.0, c.y), Vec3::Y, Vec2::ZERO, Vec2::ZERO)).collect();
    renderer.create_mesh(&v, &[0, 1, 2, 0, 2, 3][..if corners.len() == 3 { 3 } else { 6 }])
}

struct Models {
    world: LevelView,
    person: Level,
    hands: Level,
}

pub struct View {
    env: Environment,
    /// Of the last `prepare`.
    camera: Option<Camera>,
    sprites: TextureArrayHandle,
    draws: DrawList,
    models: Option<Models>,
    outdoors: Option<Outdoors>,
    /// Daylight without the yard's baked sky light.
    open: Environment,
    /// Height of the water at the corners of its cells.
    heights: Vec<f32>,
    flat: (MeshHandle, [MeshHandle; 2], MaterialHandle, MaterialHandle),
    /// Levels that have arrived, in the order asked.
    arrived: Vec<Level>,
    particles: (Vec<Instance>, Vec<Instance>),
    /// Height the UI font textures were uploaded for.
    ui_size: (u32, u32),
}

pub fn config() -> RenderConfig {
    RenderConfig { shadow_size: 1024, ..RenderConfig::default() }
}

/// Soft puff, round point, rain streak, fragment: the layers `effects/*.ron` name.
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
    /// Asks for the packages; `ready` says when they are on the GPU.
    pub fn new(renderer: &mut Renderer, paths: [&Path; 7]) -> Result<View, EngineError> {
        let env = daylight();
        renderer.post.bloom = Some(Bloom { threshold: 1.1, intensity: 0.3 });
        renderer.post.exposure = 0.85;
        let sprites = sprites(renderer)?;
        let v = |x: f32, z: f32| Vec2::new(x, z);
        let halves = [
            flat(renderer, &[v(0.0, 0.0), v(0.0, 1.0), v(1.0, 0.0)])?,
            flat(renderer, &[v(1.0, 1.0), v(1.0, 0.0), v(0.0, 1.0)])?,
        ];
        let ground = flat(renderer, &[v(-1.0, -1.0), v(-1.0, 1.0), v(1.0, 1.0), v(1.0, -1.0)])?;
        let blue = renderer.create_material(&MaterialDesc { base_color: [0.04, 0.2, 0.3], ..Default::default() })?;
        let green = renderer.create_material(&MaterialDesc { base_color: [0.12, 0.2, 0.07], ..Default::default() })?;
        for path in paths {
            renderer.load_level(path)?;
        }
        Ok(View {
            env,
            camera: None,
            sprites,
            draws: DrawList::with_capacity(1024 + 2 * CELLS * CELLS),
            models: None,
            outdoors: None,
            open: env,
            heights: vec![0.0; (CELLS + 1) * (CELLS + 1)],
            flat: (ground, halves, blue, green),
            arrived: Vec::with_capacity(7),
            particles: (Vec::with_capacity(CAPACITY), Vec::with_capacity(CAPACITY)),
            ui_size: (0, 0),
        })
    }

    pub fn ready(&self) -> bool {
        self.models.is_some()
    }

    /// Collects finished levels. Allocates once, when the last one arrives.
    fn collect(&mut self, renderer: &mut Renderer, game: &Game) -> Result<(), EngineError> {
        if self.models.is_some() {
            return Ok(());
        }
        while let Some(level) = renderer.take_level() {
            self.arrived.push(level?);
        }
        if self.arrived.len() < 7 {
            return Ok(());
        }
        let mut levels = self.arrived.drain(..);
        let (Some(world), Some(person), Some(hands)) = (levels.next(), levels.next(), levels.next()) else {
            return Ok(());
        };
        let (Some(car), Some(boat), Some(road), Some(pool)) =
            (levels.next(), levels.next(), levels.next(), levels.next())
        else {
            return Ok(());
        };
        let (ground, water, blue, green) = self.flat;
        let (car, boat) = (VehicleModel::new(car), VehicleModel::new(boat));
        self.outdoors = Some(Outdoors { car, boat, road, pool, water, ground, blue, green });
        drop(levels);
        // Particles keep their own copy of the probes; the level has one zone.
        renderer.set_particle_probes(world.light.as_ref().map(|l| l.probes(Vec3::ZERO)));
        let world = LevelView::new(world, |node| game.is_dynamic(node));
        world.light(&mut self.env);
        self.models = Some(Models { world, person, hands });
        Ok(())
    }

    /// The road or the lake with its vehicle.
    fn fill_away(&mut self, away: &Away, alpha: f32) -> Result<(), EngineError> {
        let Some(o) = &self.outdoors else { return Ok(()) };
        let draws = &mut self.draws;
        let matrix = |p: story_engine::physics::Pose| Mat4::from_rotation_translation(p.rotation(), p.position());
        let pose = away.vehicle_pose(alpha);
        let body = matrix(pose);
        let model = match away.ride {
            Ride::Car(_) => &o.car,
            Ride::Boat(_) => &o.boat,
        };
        // Each moving node turned about its own place in the model.
        let turned = |i: usize, turn: Quat| body * model.rest[i] * Mat4::from_quat(turn) * model.rest[i].inverse();
        let mut parts = [body; MOVING.len()];
        match &away.ride {
            Ride::Car(v) => {
                for (i, part) in parts.iter_mut().take(4).enumerate() {
                    *part = matrix(v.model.wheel_pose(pose, i, alpha)) * model.rest[i].inverse();
                }
                // The driver's door swings out and back on getting in or out.
                let t = ((away.since_door as f32 + alpha) / story_engine_game::drive::DOOR_STEPS as f32).min(1.0);
                parts[4] = turned(4, Quat::from_rotation_y(-(std::f32::consts::PI * t).sin() * DOOR_SWING));
                parts[6] = turned(6, v.steering_wheel_rotation(alpha));
                parts[7] = turned(7, v.speed_needle_rotation(alpha, 40.0));
                parts[8] = turned(8, v.rpm_needle_rotation(alpha));
            }
            Ride::Boat(v) => {
                parts[6] = turned(6, v.steering_wheel_rotation(alpha));
                parts[7] = turned(7, v.speed_needle_rotation(alpha, 20.0));
                parts[8] = turned(8, v.rpm_needle_rotation(alpha));
                parts[OUTBOARD] = turned(OUTBOARD, v.model.outboard_rotation(alpha));
                let prop = turned(PROPELLER, v.model.propeller_rotation(alpha));
                parts[PROPELLER] = parts[OUTBOARD] * body.inverse() * prop;
            }
        }
        for (item, part) in model.level.items.iter().zip(&model.part) {
            let transform = part.map_or(body, |p| parts[p]) * item.transform;
            draws.push(DrawItem { transform, casts_shadow: true, ..*item })?;
        }
        if let Some(road) = &away.road {
            let p = &o.road.package;
            for tile in road.iter_active() {
                let name = road.tile_name(tile.kind).unwrap_or("");
                let at = Mat4::from_translation(tile.center);
                for (item, instance) in o.road.items.iter().zip(&p.instances) {
                    let node = p.name(p.nodes[instance.node as usize].name);
                    if node.strip_suffix("_lights").unwrap_or(node) == name {
                        draws.push(DrawItem { transform: at * item.transform, casts_shadow: true, ..*item })?;
                    }
                }
            }
            // Land under the road, so that it does not hang in the sky. One colour, so it may follow.
            let under = Vec3::new(pose.position().x, -0.3, pose.position().z);
            let land = Mat4::from_translation(under) * Mat4::from_scale(Vec3::splat(300.0));
            draws.push(DrawItem::new(o.ground, o.green, land))?;
        }
        if let Some(water) = &away.water {
            for item in &o.pool.items {
                draws.push(*item)?;
            }
            Self::surface(&mut self.heights, water, o, draws)?;
        }
        Ok(())
    }

    /// Two sheared triangles a cell, with corners on the waves: one seamless surface, lit per face.
    fn surface(heights: &mut [f32], water: &Water, o: &Outdoors, draws: &mut DrawList) -> Result<(), EngineError> {
        let side = 2.0 * BASIN / CELLS as f32;
        let at = |i: usize| i as f32 * side - BASIN;
        for (n, h) in heights.iter_mut().enumerate() {
            *h = water.sample(at(n % (CELLS + 1)), at(n / (CELLS + 1))).height;
        }
        for j in 0..CELLS {
            for i in 0..CELLS {
                let n = j * (CELLS + 1) + i;
                let [a, b, c, d] = [heights[n], heights[n + 1], heights[n + CELLS + 1], heights[n + CELLS + 2]];
                for (mesh, y, along_x, along_z) in
                    [(o.water[0], a, b - a, c - a), (o.water[1], b + c - d, d - c, d - b)]
                {
                    let transform = Mat4::from_cols(
                        Vec4::new(side, along_x, 0.0, 0.0),
                        Vec4::Y,
                        Vec4::new(0.0, along_z, side, 0.0),
                        Vec4::new(at(i), y, at(j), 1.0),
                    );
                    draws.push(DrawItem::new(mesh, o.blue, transform))?;
                }
            }
        }
        Ok(())
    }

    /// Fills the draw list from the game at `alpha` between its last two steps.
    fn fill(&mut self, game: &Game, alpha: f32) -> Result<(), EngineError> {
        if let Some(away) = game.away() {
            return self.fill_away(away, alpha);
        }
        let Some(m) = &self.models else { return Ok(()) };
        let draws = &mut self.draws;
        m.world.fixed(draws)?;
        let mut failed = None;
        game.objects(alpha, |what, transform| {
            failed = failed.take().or(m.world.moving(draws, what, transform).err());
        });
        game.characters(alpha, |_, transform, palette, _| {
            failed = failed.take().or(m.world.person(draws, &m.person, transform, palette).err());
        });
        let mut palette = Palette::default();
        let (hands, held) = game.hands(alpha, &mut palette);
        m.world.hands(draws, &m.hands, (hands, &palette), held, game.eye(alpha).0)?;
        failed.map_or(Ok(()), Err)
    }

    /// Fills the draw list, lights and particles of one frame of `size` pixels.
    pub fn prepare(
        &mut self,
        renderer: &mut Renderer,
        game: &mut Game,
        size: (u32, u32),
        alpha: f32,
    ) -> Result<(), EngineError> {
        self.collect(renderer, game)?;
        if size != self.ui_size {
            game.resize_ui(size.0, size.1)?;
            let ui = game.ui_mut();
            renderer.set_ui_textures(&ui.font, &[])?;
            self.ui_size = size;
        }
        self.draws.clear();
        self.env.time += 1.0 / 60.0;
        self.open.time = self.env.time;
        self.fill(game, alpha)?;
        self.env.lights = [None; MAX_LIGHTS];
        let flashes = game.flashes().filter(|_| game.place() == Place::Yard);
        for (slot, (position, color)) in self.env.lights.iter_mut().zip(flashes) {
            *slot = Some(Light { position: position + Vec3::Y * 0.6, range: 14.0, color, spot: None });
        }
        self.camera = Some(game.camera(alpha, FOV, renderer.aspect()).with_held_fov(HAND_FOV));
        self.particles.0.clear();
        self.particles.1.clear();
        if game.place() == Place::Yard {
            let batches = game.particles(alpha);
            for (mine, theirs) in [(&mut self.particles.0, batches.alpha), (&mut self.particles.1, batches.additive)] {
                mine.clear();
                mine.extend_from_slice(theirs);
            }
            let mut palette = Palette::default();
            if let (_, Some((_, held))) = game.hands(alpha, &mut palette) {
                game.muzzle_flash(alpha, held, &mut self.particles.1);
            }
        }
        Ok(())
    }

    /// Draws what `prepare` built under the game's UI.
    pub fn present(
        &mut self,
        renderer: &mut Renderer,
        game: &mut Game,
        size: (u32, u32),
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        let env = if game.place() == Place::Yard { &self.env } else { &self.open };
        let Some(camera) = &self.camera else { return Ok(Outcome::Skipped) };
        let batches = Batches { alpha: &self.particles.0, additive: &self.particles.1 };
        let layers = Layers {
            ui: Some(game.ui_mut()),
            particles: Some(ParticleLayer { batches: &batches, sprites: self.sprites }),
        };
        renderer.draw_layers(size, camera, env, &self.draws, &layers, scopes)
    }
}
