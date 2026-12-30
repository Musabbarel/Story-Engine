//! Draws a `Game` with the engine's renderer: the level and the two models as loaded packages,
//! daylight with the baked sky light of the level. The road and the lake use the same daylight without
//! it, the vehicle and road packages, and a water surface made of triangles from the physics' `Water`.

use std::path::Path;

use angine_engine::anim::Palette;
use angine_engine::core::error::AngineError;
use angine_engine::core::measure::Scopes;
use angine_engine::particles::{Batches, CAPACITY, Instance};
use angine_engine::render::{
    Baked, Bloom, DrawItem, DrawList, Environment, Fog, Layers, Level, Light, MAX_LIGHTS, MaterialDesc, MaterialHandle,
    MeshHandle, Outcome, ParticleLayer, RenderConfig, Renderer, Shadow, Sky, Sun, TextureArrayDesc, TextureArrayHandle,
    TextureData, Vertex,
};
use angine_engine::story::Space;
use angine_engine::ui::{Align, Rect, Size, WHITE};
use angine_engine::vehicle::Water;
use angine_game::{Away, Draw, Game, Place, Ride};

use crate::Session;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

pub const FOV: f32 = 1.2;
/// The hands keep this field of view whatever the scene uses.
const HAND_FOV: f32 = 1.2;
/// Towards the sun.
const SUN: Vec3 = Vec3::new(0.45, 0.8, 0.4);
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
                rest[m] = angine_game::world::node_pose(p, i as u32).0;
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
fn flat(renderer: &mut Renderer, corners: &[Vec2]) -> Result<MeshHandle, AngineError> {
    let v: Vec<Vertex> =
        corners.iter().map(|c| Vertex::new(Vec3::new(c.x, 0.0, c.y), Vec3::Y, Vec2::ZERO, Vec2::ZERO)).collect();
    renderer.create_mesh(&v, &[0, 1, 2, 0, 2, 3][..if corners.len() == 3 { 3 } else { 6 }])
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
    /// Asks for the packages; `ready` says when they are on the GPU.
    pub fn new(mut renderer: Renderer, paths: [&Path; 7]) -> Result<View, AngineError> {
        let env = Environment {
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
        renderer.post.bloom = Some(Bloom { threshold: 1.1, intensity: 0.3 });
        renderer.post.exposure = 0.85;
        let sprites = sprites(&mut renderer)?;
        let v = |x: f32, z: f32| Vec2::new(x, z);
        let halves = [
            flat(&mut renderer, &[v(0.0, 0.0), v(0.0, 1.0), v(1.0, 0.0)])?,
            flat(&mut renderer, &[v(1.0, 1.0), v(1.0, 0.0), v(0.0, 1.0)])?,
        ];
        let ground = flat(&mut renderer, &[v(-1.0, -1.0), v(-1.0, 1.0), v(1.0, 1.0), v(1.0, -1.0)])?;
        let blue = renderer.create_material(&MaterialDesc { base_color: [0.04, 0.2, 0.3], ..Default::default() })?;
        let green = renderer.create_material(&MaterialDesc { base_color: [0.12, 0.2, 0.07], ..Default::default() })?;
        for path in paths {
            renderer.load_level(path)?;
        }
        Ok(View {
            renderer,
            env,
            sprites,
            draws: DrawList::with_capacity(1024 + 2 * CELLS * CELLS),
            models: None,
            outdoors: None,
            open: env,
            heights: vec![0.0; (CELLS + 1) * (CELLS + 1)],
            flat: (ground, halves, blue, green),
            arrived: Vec::with_capacity(7),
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
        self.renderer.set_particle_probes(world.light.as_ref().map(|l| l.probes(Vec3::ZERO)));
        if let Some(light) = &world.light {
            // The sky stays the one above, not the flat one the light was baked under.
            let sky = self.env.sky;
            light.apply(&mut self.env, Vec3::ZERO);
            self.env.sky = sky;
        }
        let mut of_node = vec![Vec::new(); world.package.nodes.len()];
        let mut fixed = Vec::new();
        for (i, instance) in world.package.instances.iter().enumerate() {
            of_node[instance.node as usize].push(i as u32);
            if game.is_dynamic(instance.node) {
                continue;
            }
            // Flag 2: merged static geometry, the meshes the baker gave their own UV2.
            let lit = world.light.is_some() && instance.flags & 2 != 0;
            let baked = if lit {
                Baked::Lightmap { page: 0, scale: Vec2::ONE, offset: Vec2::ZERO }
            } else {
                Self::moving(&world, world.items[i].transform.w_axis.truncate())
            };
            fixed.push(DrawItem { baked, casts_shadow: true, ..world.items[i] });
        }
        self.models = Some(Models { world, person, hands, of_node, fixed });
        Ok(())
    }

    fn moving(world: &Level, at: Vec3) -> Baked {
        world.light.as_ref().map_or(Baked::None, |l| l.sample(at))
    }

    /// The road or the lake with its vehicle.
    fn fill_away(&mut self, away: &Away, alpha: f32) -> Result<(), AngineError> {
        let Some(o) = &self.outdoors else { return Ok(()) };
        let draws = &mut self.draws;
        let matrix = |p: angine_engine::physics::Pose| Mat4::from_rotation_translation(p.rotation(), p.position());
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
                let t = ((away.since_door as f32 + alpha) / angine_game::drive::DOOR_STEPS as f32).min(1.0);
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
    fn surface(heights: &mut [f32], water: &Water, o: &Outdoors, draws: &mut DrawList) -> Result<(), AngineError> {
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
    fn fill(&mut self, game: &Game, alpha: f32) -> Result<(), AngineError> {
        if let Some(away) = game.away() {
            return self.fill_away(away, alpha);
        }
        let Some(m) = &self.models else { return Ok(()) };
        let draws = &mut self.draws;
        for item in &m.fixed {
            draws.push(*item)?;
        }
        let mut failed = None;
        game.objects(alpha, |what, transform| {
            let at = transform.w_axis.truncate();
            let baked = Self::moving(&m.world, at + Vec3::Y * 0.3);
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
            let baked = Self::moving(&m.world, at + Vec3::Y);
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
        let baked = Self::moving(&m.world, game.eye(alpha).0);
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
        self.open.time = self.env.time;
        self.fill(game, alpha)?;
        self.env.lights = [None; MAX_LIGHTS];
        let flashes = game.flashes().filter(|_| game.place() == Place::Yard);
        for (slot, (position, color)) in self.env.lights.iter_mut().zip(flashes) {
            *slot = Some(Light { position: position + Vec3::Y * 0.6, range: 14.0, color, spot: None });
        }
        let camera = game.camera(alpha, FOV, self.renderer.aspect()).with_held_fov(HAND_FOV);
        let env = if game.place() == Place::Yard { &self.env } else { &self.open };
        self.particles.0.clear();
        self.particles.1.clear();
        if game.place() == Place::Yard {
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
        self.renderer.draw_layers(size, &camera, env, &self.draws, &layers, &mut self.scopes)
    }

    pub fn scopes(&self) -> &Scopes {
        &self.scopes
    }
}
