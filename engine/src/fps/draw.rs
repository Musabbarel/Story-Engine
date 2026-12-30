//! A level and the models of a first-person game into a `DrawList`. Allocates only in [`LevelView::new`].

use glam::{Mat4, Vec2, Vec3};

use super::level::{INTACT, node_pose};
use crate::anim::Palette;
use crate::core::error::EngineError;
use crate::render::{Baked, DrawItem, DrawList, Environment, Fog, Level, Shadow, Sky, Sun};

/// Something of the level to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// Every instance of this node of the level package, placed by the given matrix.
    Node(u32),
    /// `level().pieces[i]`: draw its meshes with the given matrix.
    Piece(u32),
}

/// What a mesh id of `Fractures::draw` stands for: the node of a whole breakable, or a piece. The bool is
/// true for a whole node, whose matrix needs the node's scale.
pub fn fractured(breakables: &[u32], mesh: u32) -> (Draw, bool) {
    if mesh & INTACT != 0 {
        (Draw::Node(breakables[(mesh ^ INTACT) as usize]), true)
    } else {
        (Draw::Piece(mesh), false)
    }
}

/// Daylight: sun with a 14 m shadow, sky, thin fog.
pub fn daylight() -> Environment {
    Environment {
        background: Vec3::new(0.35, 0.5, 0.75),
        ambient_sky: Vec3::new(0.42, 0.48, 0.6),
        ambient_ground: Vec3::new(0.22, 0.2, 0.17),
        sun: Some(Sun { direction: Vec3::new(0.45, 0.8, 0.4), color: Vec3::new(1.0, 0.92, 0.78) * 0.85 }),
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
    }
}

/// A loaded level and which of it stands still.
pub struct LevelView {
    pub level: Level,
    /// Instances by node.
    of_node: Vec<Vec<u32>>,
    /// Items that never move, ready to push.
    fixed: Vec<DrawItem>,
}

/// How a moving thing at `at` is lit by the level's probes.
fn lit(level: &Level, at: Vec3) -> Baked {
    level.light.as_ref().map_or(Baked::None, |l| l.sample(at))
}

impl LevelView {
    /// `is_dynamic`: nodes the game places itself every frame.
    pub fn new(level: Level, is_dynamic: impl Fn(u32) -> bool) -> LevelView {
        let mut of_node = vec![Vec::new(); level.package.nodes.len()];
        let mut fixed = Vec::new();
        for (i, instance) in level.package.instances.iter().enumerate() {
            of_node[instance.node as usize].push(i as u32);
            if is_dynamic(instance.node) {
                continue;
            }
            // Flag 2: merged static geometry, the meshes the baker gave their own UV2.
            let baked = if level.light.is_some() && instance.flags & 2 != 0 {
                Baked::Lightmap { page: 0, scale: Vec2::ONE, offset: Vec2::ZERO }
            } else {
                lit(&level, level.items[i].transform.w_axis.truncate())
            };
            fixed.push(DrawItem { baked, casts_shadow: true, ..level.items[i] });
        }
        LevelView { level, of_node, fixed }
    }

    /// Takes the level's baked light into `env`; the sky stays the one of `env`, not the flat one the light
    /// was baked under.
    pub fn light(&self, env: &mut Environment) {
        if let Some(light) = &self.level.light {
            let sky = env.sky;
            light.apply(env, Vec3::ZERO);
            env.sky = sky;
        }
    }

    /// How a thing at `at` is lit.
    pub fn baked_at(&self, at: Vec3) -> Baked {
        lit(&self.level, at)
    }

    pub fn fixed(&self, draws: &mut DrawList) -> Result<(), EngineError> {
        for item in &self.fixed {
            draws.push(*item)?;
        }
        Ok(())
    }

    /// A moving node or piece at `transform`.
    pub fn moving(&self, draws: &mut DrawList, what: Draw, transform: Mat4) -> Result<(), EngineError> {
        let w = &self.level;
        let baked = lit(w, transform.w_axis.truncate() + Vec3::Y * 0.3);
        let mut push = |item: DrawItem| draws.push(DrawItem { transform, baked, casts_shadow: true, ..item });
        match what {
            Draw::Node(node) => {
                for &i in &self.of_node[node as usize] {
                    push(w.items[i as usize])?;
                }
            }
            Draw::Piece(piece) => {
                let p = &w.package.pieces[piece as usize];
                for mesh in p.first_mesh..p.first_mesh + p.mesh_count {
                    let record = &w.package.meshes[mesh as usize];
                    let material = (record.material as usize).min(w.materials.len() - 1);
                    push(DrawItem::new(w.meshes[mesh as usize], w.materials[material], transform))?;
                }
            }
        }
        Ok(())
    }

    /// A skinned person at `transform`.
    pub fn person(
        &self,
        draws: &mut DrawList,
        person: &Level,
        transform: Mat4,
        palette: &Palette,
    ) -> Result<(), EngineError> {
        let baked = lit(&self.level, transform.w_axis.truncate() + Vec3::Y);
        let pose = draws.push_pose(palette)?;
        for item in &person.items {
            draws.push(DrawItem { transform, baked, casts_shadow: true, pose: Some(pose), ..*item })?;
        }
        Ok(())
    }

    /// The first-person hands, and the level node of the held item with its model matrix. `eye` lights them.
    pub fn hands(
        &self,
        draws: &mut DrawList,
        hands: &Level,
        (transform, palette): (Mat4, &Palette),
        held: Option<(u32, Mat4)>,
        eye: Vec3,
    ) -> Result<(), EngineError> {
        let baked = lit(&self.level, eye);
        let pose = Some(draws.push_pose(palette)?);
        for item in &hands.items {
            draws.push(DrawItem { transform, baked, pose, held: true, ..*item })?;
        }
        if let Some((node, at)) = held {
            let scale = Mat4::from_scale(node_pose(&self.level.package, node).2);
            for &i in &self.of_node[node as usize] {
                draws.push(DrawItem { transform: at * scale, baked, held: true, ..self.level.items[i as usize] })?;
            }
        }
        Ok(())
    }
}
