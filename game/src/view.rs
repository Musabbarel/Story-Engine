//! Draws the road and the lake: the vehicle and road packages, and a water surface made of triangles from the physics'
//! `Water`.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use story_engine::core::error::EngineError;
use story_engine::fps::View;
use story_engine::fps::draw::daylight;
use story_engine::fps::level::fail;
use story_engine::fps::view::FOV;
use story_engine::render::{
    Camera, DrawItem, DrawList, Environment, Level, MaterialDesc, MaterialHandle, MeshHandle, Renderer, Vertex,
};
use story_engine::vehicle::Water;

use crate::drive::{Away, DOOR_STEPS, Ride};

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
                rest[m] = p.node_world(i as u32);
            }
        }
        VehicleModel { part, rest, level }
    }
}

struct Outside {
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

pub(crate) struct Outdoors {
    models: Outside,
    /// Height of the water at the corners of its cells.
    heights: Vec<f32>,
}

/// A flat quad or triangle facing up.
fn flat(renderer: &mut Renderer, corners: &[Vec2]) -> Result<MeshHandle, EngineError> {
    let v: Vec<Vertex> =
        corners.iter().map(|c| Vertex::new(Vec3::new(c.x, 0.0, c.y), Vec3::Y, Vec2::ZERO, Vec2::ZERO)).collect();
    renderer.create_mesh(&v, &[0, 1, 2, 0, 2, 3][..if corners.len() == 3 { 3 } else { 6 }])
}

impl Outdoors {
    /// Takes the models `car`, `boat`, `road` and `pool` of `stage.ron`.
    pub fn new(view: &mut View, renderer: &mut Renderer) -> Result<Outdoors, EngineError> {
        let models = view.models.iter_mut().flat_map(|m| m.more.drain(..)).collect::<Vec<_>>();
        let count = format!("{} models", models.len());
        let [car, boat, road, pool] =
            models.try_into().map_err(|_| fail("stage.ron models", count, "car, boat, road, pool"))?;
        let v = |x: f32, z: f32| Vec2::new(x, z);
        let water = [
            flat(renderer, &[v(0.0, 0.0), v(0.0, 1.0), v(1.0, 0.0)])?,
            flat(renderer, &[v(1.0, 1.0), v(1.0, 0.0), v(0.0, 1.0)])?,
        ];
        let ground = flat(renderer, &[v(-1.0, -1.0), v(-1.0, 1.0), v(1.0, 1.0), v(1.0, -1.0)])?;
        let blue = renderer.create_material(&MaterialDesc { base_color: [0.04, 0.2, 0.3], ..Default::default() })?;
        let green = renderer.create_material(&MaterialDesc { base_color: [0.12, 0.2, 0.07], ..Default::default() })?;
        let (car, boat) = (VehicleModel::new(car), VehicleModel::new(boat));
        Ok(Outdoors {
            models: Outside { car, boat, road, pool, water, ground, blue, green },
            heights: vec![0.0; (CELLS + 1) * (CELLS + 1)],
        })
    }

    /// The road or the lake with its vehicle.
    pub(crate) fn draw(&mut self, away: &Away, view: &mut View, aspect: f32, alpha: f32) -> Result<(), EngineError> {
        let seen = away.camera_view(alpha);
        let (forward, up) = (seen.rotation * Vec3::NEG_Z, seen.rotation * Vec3::Y);
        let camera = Camera::perspective(seen.position, seen.position + forward, up, seen.fov_y, aspect, 0.05, 250.0);
        view.camera = Some(camera.with_held_fov(FOV));
        // Without the yard's baked sky light.
        view.other_env = Some(Environment { time: view.env.time, ..daylight() });
        let (o, draws) = (&self.models, &mut view.draws);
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
                let t = ((away.since_door as f32 + alpha) / DOOR_STEPS as f32).min(1.0);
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
    fn surface(heights: &mut [f32], water: &Water, o: &Outside, draws: &mut DrawList) -> Result<(), EngineError> {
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
}
