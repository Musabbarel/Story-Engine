//! A level package made into the things a first-person level is built of.

use std::path::Path;

use glam::{Mat4, Quat, Vec3};

use crate::anim::{Character, Clip, Skeleton};
use crate::core::error::{self, EngineError};
use crate::core::pool::Handle;
use crate::fracture::{Definition, Fractures, Material, Record};
use crate::package::{BreakRec, NONE, Package, VolumeRec};
use crate::physics::{
    Bodies, Body, BodyDesc, Collider, Joint, JointDesc, Layers, Pose, Radians, Shape, StaticWorld, Triangle,
};

/// Set in the `fracture` mesh id of a whole object, to tell it from a piece's.
pub const INTACT: u32 = 1 << 31;

/// A coded `game_load_failed` error.
pub fn fail(subject: impl Into<String>, measured: impl Into<String>, limit: impl Into<String>) -> EngineError {
    EngineError::new(error::GAME_LOAD, subject.into(), measured.into(), limit.into())
}

/// A level node the simulation moves.
pub struct Prop {
    pub node: u32,
    pub body: Option<Handle<Body>>,
    pub desc: BodyDesc,
}

/// The volume of the spawn `name`; its `min` is the point.
pub fn spawn<'a>(level: &'a Package, name: &str) -> Result<&'a VolumeRec, EngineError> {
    level
        .volumes
        .iter()
        .find(|v| v.kind == 1 && level.name(v.name) == name)
        .ok_or_else(|| fail("level", format!("no spawn `{name}`"), "a spawn of that name in the level"))
}

/// Feet and yaw of the spawn `name`, for [`Walker::new`](super::Walker::new) and `Walker::yaw`. The node's -Z
/// is forward.
pub fn spawn_pose(level: &Package, name: &str) -> Result<(Vec3, f32), EngineError> {
    let spawn = spawn(level, name)?;
    let back = node_pose(level, spawn.node).0.transform_vector3(Vec3::Z);
    Ok((spawn.min.into(), back.x.atan2(back.z)))
}

/// Puts the node's name into an error that only knows the shape.
fn of_node(level: &Package, node: u32) -> impl Fn(EngineError) -> EngineError {
    let name = level.name(level.nodes[node as usize].name);
    move |e| EngineError { subject: format!("`{name}`: {}", e.subject), ..e }
}

/// Rigid pose and scale of a node in the world.
pub fn node_pose(level: &Package, node: u32) -> (Mat4, Pose, Vec3) {
    let mut world = Mat4::IDENTITY;
    let mut at = node;
    while at != NONE {
        let n = &level.nodes[at as usize];
        world = Mat4::from_scale_rotation_translation(n.s.into(), Quat::from_array(n.r), n.t.into()) * world;
        at = n.parent;
    }
    let (scale, rotation, position) = world.to_scale_rotation_translation();
    (world, Pose::new(position, rotation), scale)
}

/// Box around the meshes of a node, in node space times its scale.
pub fn node_bounds(level: &Package, node: u32) -> Result<(Vec3, Vec3), EngineError> {
    let scale = node_pose(level, node).2;
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for i in level.instances.iter().filter(|i| i.node == node && i.flags & 2 == 0) {
        let m = &level.meshes[i.mesh as usize];
        min = min.min(Vec3::from(m.min) * scale);
        max = max.max(Vec3::from(m.max) * scale);
    }
    if min.x > max.x {
        let name = level.name(level.nodes[node as usize].name);
        return Err(fail("level", format!("`{name}` has no mesh of its own"), "a mesh, not light_static"));
    }
    Ok((min, max))
}

pub fn corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    })
}

/// A hull around the node's meshes.
pub fn node_hull(level: &Package, node: u32) -> Result<Shape, EngineError> {
    let (min, max) = node_bounds(level, node)?;
    Shape::hull(&corners(min, max)).map_err(of_node(level, node))
}

/// A dynamic body for the node at the spawn `name`.
pub fn prop(level: &Package, bodies: &mut Bodies, name: &str, density: f32) -> Result<Prop, EngineError> {
    let node = spawn(level, name)?.node;
    let desc =
        BodyDesc::dynamic(node_hull(level, node)?, density, node_pose(level, node).1).map_err(of_node(level, node))?;
    let body = Some(bodies.spawn(&desc).ok_or_else(|| fail(name, "no free body", "a larger pool"))?);
    Ok(Prop { node, body, desc })
}

/// The level's colliders. Those of the node named `barrier` get the layers `barrier_layers`. The error has every
/// bad collider.
pub fn statics(level: &Package, barrier_layers: Layers) -> Result<StaticWorld, Vec<EngineError>> {
    let (mut solids, mut triangles, mut errors) = (Vec::new(), Vec::new(), Vec::new());
    for c in &level.colliders {
        let (world, pose, scale) = node_pose(level, c.node);
        let points = &level.points[c.first_point as usize..(c.first_point + c.point_count) as usize];
        let size = Vec3::from(c.size);
        let shape = match c.kind {
            0 => Shape::cuboid(size * scale.abs()),
            1 => Shape::sphere(size.x * scale.abs().max_element()),
            2 => Shape::capsule(size.x * scale.x.abs().max(scale.z.abs()), 2.0 * size.y * scale.y.abs()),
            3 => Shape::hull(&points.iter().map(|&p| Vec3::from(p) * scale).collect::<Vec<_>>()),
            _ => {
                let indices = &level.collider_indices[c.first_index as usize..(c.first_index + c.index_count) as usize];
                for t in indices.as_chunks::<3>().0 {
                    let [a, b, d] = [t[0], t[1], t[2]].map(|i| world.transform_point3(Vec3::from(points[i as usize])));
                    triangles.push(Triangle::new(a, b, d));
                }
                continue;
            }
        };
        let shape = match shape {
            Ok(shape) => shape,
            Err(e) => {
                errors.push(of_node(level, c.node)(e));
                continue;
            }
        };
        let centre = if c.kind == 3 { Vec3::ZERO } else { Vec3::from(c.center) };
        let centre = pose.position() + pose.rotation() * (centre * scale);
        let mut solid = Collider::new(solids.len() as u32, shape, Pose::new(centre, pose.rotation()));
        if level.name(level.nodes[c.node as usize].name) == "barrier" {
            solid.layers = barrier_layers;
        }
        solids.push(solid);
    }
    if errors.is_empty() { Ok(StaticWorld::build(&triangles, &solids)) } else { Err(errors) }
}

/// A door hung on its low-x edge, opening up to `degrees`, with a 2 cm gap to floor and frame.
pub fn door(
    level: &Package,
    bodies: &mut Bodies,
    name: &str,
    degrees: f32,
) -> Result<(Prop, Handle<Joint>), EngineError> {
    let node = spawn(level, name)?.node;
    let (min, max) = node_bounds(level, node)?;
    let pose = node_pose(level, node).1;
    let gap = Vec3::new(0.02, 0.02, 0.0);
    let shape = Shape::hull(&corners(min + gap, max - gap)).map_err(of_node(level, node))?;
    let desc = BodyDesc::dynamic(shape, 300.0, pose).map_err(of_node(level, node))?;
    let body = bodies.spawn(&desc).ok_or_else(|| fail(name, "no free body", "a larger pool"))?;
    // Pivot on the face it swings towards: about the middle, the back edge would hit the frame.
    let anchor = pose.position() + pose.rotation() * Vec3::new(min.x, (min.y + max.y) * 0.5, min.z);
    let joint = JointDesc::hinge(anchor, pose.rotation() * Vec3::Y)
        .limits(Radians::from_degrees(0.0), Radians::from_degrees(degrees));
    let hinge = bodies.join(body, None, joint)?;
    bodies.set_motor(hinge, -1.5, 600.0);
    Ok((Prop { node, body: Some(body), desc }, hinge))
}

/// Newton metres that hold the shut door. A carried crate brings about 12 000.
const LATCH: f32 = 1e6;

/// The motor of a [`door`], every step before the bodies.
pub fn drive_door(bodies: &mut Bodies, hinge: Handle<Joint>, open: bool) {
    // Shut means latched: only the use key opens it, not a crate rammed into it.
    let angle = bodies.hinge_angle(hinge).unwrap_or(0.0);
    let (speed, torque) = match open {
        true => (1.5, 600.0),
        // Pulled back to zero: standing still alone would creep under a steady push.
        false if angle < 0.02 => (-30.0 * angle, LATCH),
        false => (-1.5, 600.0),
    };
    bodies.set_motor(hinge, speed, torque);
}

/// Every breakable of the level, and its node in registration order. A whole one draws with the mesh id
/// [`INTACT`]` | index`. The error has every bad one.
pub fn breakables(
    level: &Package,
    bodies: &mut Bodies,
    capacity: usize,
) -> Result<(Fractures, Vec<u32>), Vec<EngineError>> {
    let mut fractures = Fractures::new(capacity);
    let mut errors = Vec::new();
    for (index, b) in level.breakables.iter().enumerate() {
        if let Err(e) = breakable(level, bodies, &mut fractures, index as u32, b) {
            errors.extend(e);
        }
    }
    if errors.is_empty() { Ok((fractures, level.breakables.iter().map(|b| b.node).collect())) } else { Err(errors) }
}

fn breakable(
    level: &Package,
    bodies: &mut Bodies,
    fractures: &mut Fractures,
    index: u32,
    b: &BreakRec,
) -> Result<(), Vec<EngineError>> {
    let named = of_node(level, b.node);
    let one = |e| vec![named(e)];
    let material =
        Material::from_code(b.material).ok_or_else(|| one(fail("break material", b.material.to_string(), "0..=5")))?;
    let pieces = &level.pieces[b.first_piece as usize..][..b.pieces as usize];
    let hulls: Vec<Vec<Vec3>> = pieces
        .iter()
        .map(|p| &level.hulls[p.first_hull as usize..][..p.hull_count as usize])
        .map(|h| h.iter().map(|&v| v.into()).collect())
        .collect();
    let records: Vec<Record> = pieces
        .iter()
        .enumerate()
        .map(|(i, p)| Record {
            mesh: b.first_piece + i as u32,
            hull: &hulls[i],
            center: p.center.into(),
            radius: p.radius,
            mass: p.mass,
            neighbours: p.neighbours,
        })
        .collect();
    let (min, max) = node_bounds(level, b.node).map_err(|e| vec![e])?;
    let shape = Shape::hull(&corners(min, max)).map_err(one)?;
    let pose = node_pose(level, b.node).1;
    let size = max - min;
    let mass: f32 = pieces.iter().map(|p| p.mass).sum();
    let desc = if b.anchor != 0 {
        BodyDesc::fixed(shape, pose)
    } else {
        BodyDesc::dynamic(shape, mass / (size.x * size.y * size.z), pose).map_err(one)?
    };
    let body = bodies.spawn(&desc).ok_or_else(|| one(fail("breakable", "no free body", "a larger pool")))?;
    let definition = Definition {
        mesh: INTACT | index,
        material,
        threshold: (b.threshold >= 0.0).then_some(b.threshold),
        anchors: b.anchor,
        break_event: (b.event != NONE).then(|| level.name(b.event)),
        pieces: &records,
    };
    fractures.add(bodies, body, definition).map_err(|e| e.into_iter().map(&named).collect::<Vec<_>>())?;
    Ok(())
}

/// One model with a skeleton and its actions.
pub struct Rig {
    pub package: Package,
    pub skeleton: Skeleton,
    pub character: Character,
    /// Transform of the nodes above the skeleton's root; draw with `model * armature`.
    pub armature: Mat4,
}

/// Skeleton, clips and actions of the first skin of a package. `events` are the marker names the actions
/// file may use.
pub fn rig(package: Package, actions: &Path, events: &[&str]) -> Result<Rig, Vec<EngineError>> {
    let one = |e| vec![e];
    let skin = package.skin(0).map_err(one)?;
    let clips = package
        .clip_names()
        .enumerate()
        .map(|(i, name)| Ok((name, package.clip(i, &skin)?)))
        .collect::<Result<Vec<(&str, Clip)>, _>>()
        .map_err(one)?;
    let named: Vec<(&str, &Clip)> = clips.iter().map(|(name, clip)| (*name, clip)).collect();
    let character = Character::load(actions, &named, events)?;
    drop(clips);
    Ok(Rig { package, skeleton: skin.skeleton, character, armature: skin.root })
}
