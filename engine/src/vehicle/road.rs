//! An endless straight road from a fixed number of tiles, and the shift of the origin that keeps
//! coordinates small on it.

use std::collections::VecDeque;

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::bad_save;
use super::data::{RoadDef, RoadTileDef, closest};
use super::water::Water;
use crate::core::error::{AngineError, VEHICLE_LIMIT, VEHICLE_UNKNOWN_NAME, VEHICLE_VALUE};
use crate::core::pool::Handle;
use crate::physics::{Bodies, Body, BodyDesc, Character, Motion, Pose, Shape};

pub const MAX_ACTIVE_TILES: usize = 32;
pub const MAX_STORY_QUEUE: usize = 16;

/// Of slab and barriers, on the side nobody sees, metres.
const THICK: f32 = 1.0;
const TAPER: f32 = 4.0;
/// Thickness of the barrier in `road.glb`. Its inner face is this far inside the outer edge of the kerb.
const BARRIER: f32 = 0.12;

/// One tile that is in the world now.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveTile {
    /// Index into `RoadDef::tiles`.
    pub kind: u16,
    /// Counts up along the road, also across origin shifts.
    pub sequence: u64,
    /// Middle of the tile at the height of the road.
    pub center: Vec3,
    /// Z of the far edge.
    pub end_z: f32,
    /// Slab with kerbs, and the barriers.
    bodies: [Option<Handle<Body>>; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoadSave {
    random: u64,
    next_sequence: u64,
    queue: VecDeque<u16>,
    active: VecDeque<ActiveTile>,
}

/// Runs along -Z. Tiles that fall behind are used again in front.
#[derive(Clone, Debug)]
pub struct Road {
    def: RoadDef,
    descs: Vec<[Option<BodyDesc>; 2]>,
    /// Oldest first.
    now: RoadSave,
}

impl Road {
    /// Builds the first tiles around `origin`, which is on the road surface. The order of the tiles comes
    /// from `seed`.
    pub fn new(def: &RoadDef, seed: u64, origin: Vec3, bodies: &mut Bodies) -> Result<Self, AngineError> {
        if let Some(error) = def.check().into_iter().next() {
            return Err(error);
        }
        let now = RoadSave {
            random: seed,
            next_sequence: 0,
            queue: VecDeque::with_capacity(MAX_STORY_QUEUE),
            active: VecDeque::with_capacity(MAX_ACTIVE_TILES),
        };
        let descs = def.tiles.iter().map(shapes).collect::<Result<_, _>>()?;
        let mut road = Self { def: def.clone(), descs, now };
        let mut edge = None;
        for _ in 0..def.active_tiles {
            let kind = road.next_kind();
            let start =
                edge.unwrap_or(origin.z + (def.behind_tiles as f32 + 0.5) * def.tiles[usize::from(kind)].length);
            if !road.add(kind, Vec3::new(origin.x, origin.y, start), bodies) {
                let limit = "2 free bodies per active tile in BodiesConfig::bodies";
                return Err(AngineError::new(VEHICLE_LIMIT, "Road", "no free body", limit));
            }
            edge = road.now.active.back().map(|t| t.end_z);
        }
        Ok(road)
    }

    pub fn def(&self) -> &RoadDef {
        &self.def
    }

    /// The tiles in the world, oldest first.
    pub fn iter_active(&self) -> impl Iterator<Item = &ActiveTile> {
        self.now.active.iter()
    }

    pub fn tile_name(&self, kind: u16) -> Option<&str> {
        self.def.tiles.get(usize::from(kind)).map(|t| t.name.as_str())
    }

    /// Makes `name` the next tile that appears, after those already waiting.
    pub fn queue_story_tile(&mut self, name: &str) -> Result<(), AngineError> {
        let names = || self.def.tiles.iter().map(|t| t.name.as_str());
        let Some(kind) = names().position(|n| n == name) else {
            return Err(AngineError::new(VEHICLE_UNKNOWN_NAME, "road tile", name, closest(name, names())));
        };
        if self.now.queue.len() == MAX_STORY_QUEUE {
            let limit = format!("{MAX_STORY_QUEUE} waiting tiles");
            return Err(AngineError::new(VEHICLE_LIMIT, "road tile", name, limit));
        }
        self.now.queue.push_back(kind as u16);
        Ok(())
    }

    /// Moves tiles from behind to the front so that `behind_tiles` stay behind `focus`. Returns how many.
    pub fn step(&mut self, focus: Vec3, bodies: &mut Bodies) -> usize {
        let mut moved = 0;
        while moved < self.now.active.len() && focus.z < self.now.active[self.def.behind_tiles].end_z {
            let old = self.now.active.pop_front().expect("a road has tiles");
            let last = *self.now.active.back().expect("a road has at least 2 tiles");
            for body in old.bodies.into_iter().flatten() {
                bodies.despawn(body);
            }
            let kind = self.next_kind();
            let start = Vec3::new(last.center.x, last.center.y, last.end_z);
            if !self.add(kind, start, bodies) {
                // Something else took the place of a tile without barriers: that kind always fits.
                self.add(old.kind, start, bodies);
            }
            moved += 1;
        }
        moved
    }

    fn next_kind(&mut self) -> u16 {
        if let Some(kind) = self.now.queue.pop_front() {
            return kind;
        }
        // SplitMix64.
        self.now.random = self.now.random.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.now.random;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let mut pick = z % self.def.tiles.iter().map(|t| u64::from(t.weight)).sum::<u64>();
        for (i, tile) in self.def.tiles.iter().enumerate() {
            match pick.checked_sub(u64::from(tile.weight)) {
                Some(rest) => pick = rest,
                None => return i as u16,
            }
        }
        unreachable!("pick is below the sum")
    }

    /// False, and nothing added, when `bodies` is full.
    fn add(&mut self, kind: u16, start: Vec3, bodies: &mut Bodies) -> bool {
        let length = self.def.tiles[usize::from(kind)].length;
        let center = start - Vec3::Z * (0.5 * length);
        let mut spawned = [None; 2];
        for (slot, desc) in spawned.iter_mut().zip(&mut self.descs[usize::from(kind)]) {
            let Some(desc) = desc else { continue };
            desc.pose = Pose::at(center);
            *slot = bodies.spawn(desc);
            if slot.is_none() {
                for body in spawned.into_iter().flatten() {
                    bodies.despawn(body);
                }
                return false;
            }
        }
        let sequence = self.now.next_sequence;
        self.now.next_sequence += 1;
        self.now.active.push_back(ActiveTile { kind, sequence, center, end_z: start.z - length, bodies: spawned });
        true
    }

    fn shift(&mut self, delta: Vec3) {
        for tile in &mut self.now.active {
            tile.center += delta;
            tile.end_z += delta.z;
        }
    }

    pub fn save(&self) -> RoadSave {
        self.now.clone()
    }

    /// Takes over a save, after `Bodies::restore` of the same moment.
    pub fn adopt(&mut self, saved: &RoadSave, bodies: &Bodies) -> Result<(), AngineError> {
        let known = |kind: u16| usize::from(kind) < self.def.tiles.len();
        let tile = |t: &ActiveTile| {
            let is_there = |b: &Handle<Body>| bodies.get(*b).is_some_and(|b| b.motion() == Motion::Static);
            known(t.kind) && t.center.is_finite() && t.end_z.is_finite() && t.bodies.iter().flatten().all(is_there)
        };
        if saved.active.len() != self.def.active_tiles || !saved.active.iter().all(tile) {
            return Err(bad_save("Road", "active tiles"));
        }
        if saved.queue.len() > MAX_STORY_QUEUE || !saved.queue.iter().all(|&k| known(k)) {
            return Err(bad_save("Road", "queue"));
        }
        // Into the old buffers, which have room for everything.
        (self.now.random, self.now.next_sequence) = (saved.random, saved.next_sequence);
        self.now.queue.clear();
        self.now.queue.extend(&saved.queue);
        self.now.active.clear();
        self.now.active.extend(&saved.active);
        Ok(())
    }
}

/// Bodies of a tile: slab with kerbs, and barriers. Two, because a body has at most four shapes.
///
/// No shape ends in an upright face: each reaches `TAPER` metres into the next tile, slanting away from the
/// road. That leads a car past a barrier or kerb that stands closer than the last.
fn shapes(t: &RoadTileDef) -> Result<[Option<BodyDesc>; 2], AngineError> {
    let edge = 0.5 * t.width + t.curb_width;
    let half = 0.5 * t.length;
    let near = |i: usize| if i & 1 == 0 { -half } else { half };
    let far = |i: usize| near(i) * (1.0 + TAPER / half);
    let side = |i: usize, x: [f32; 2]| x[i >> 1 & 1];
    let flat = |x: [f32; 2], top: f32, deep: f32| {
        Shape::hull(&std::array::from_fn::<_, 8, _>(|i| match i {
            0..4 => Vec3::new(side(i, x), top, near(i)),
            _ => Vec3::new(side(i, x), -deep, far(i)),
        }))
    };
    let wall = |right: f32| {
        let y = [-THICK, t.wall_height];
        Shape::hull(&std::array::from_fn::<_, 8, _>(|i| match i {
            0..4 => Vec3::new(right * (edge - BARRIER), side(i, y), near(i)),
            _ => Vec3::new(right * (edge - BARRIER + THICK), side(i, y), far(i)),
        }))
    };
    let middle = Pose::at(Vec3::ZERO);
    let mut ground = BodyDesc::fixed(flat([-edge, edge], 0.0, THICK)?, middle);
    if t.curb_height > 0.0 {
        for x in [[-edge, t.curb_width - edge], [edge - t.curb_width, edge]] {
            // Barely sunk in: where a kerb comes closer, it starts as a ramp of about 3 degrees.
            ground = ground.with(flat(x, t.curb_height, 0.05)?, middle)?;
        }
    }
    let mut walls = None;
    if t.wall_height > 0.0 {
        walls = Some(BodyDesc::fixed(wall(-1.0)?, middle).with(wall(1.0)?, middle)?);
    }
    Ok([Some(ground), walls])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OriginSave {
    offset: DVec3,
    shifts: u64,
}

/// Moves the whole world back when the vehicle is too far from the origin, because `f32` gets coarse
/// there. Only for places without a `StaticWorld`, such as the road: that one cannot move.
#[derive(Clone, Copy, Debug)]
pub struct OriginShifter {
    threshold: f32,
    now: OriginSave,
}

impl OriginShifter {
    /// `threshold` in metres along X or Z.
    pub fn new(threshold: f32) -> Result<Self, AngineError> {
        if !(threshold.is_finite() && threshold >= 10.0) {
            return Err(AngineError::new(VEHICLE_VALUE, "OriginShifter", threshold.to_string(), "at least 10 m"));
        }
        Ok(Self { threshold, now: OriginSave::default() })
    }

    /// Position since the start of the drive.
    pub fn true_position(&self, local: Vec3) -> DVec3 {
        self.now.offset + local.as_dvec3()
    }

    pub fn shifts(&self) -> u64 {
        self.now.shifts
    }

    /// Call first in a step. Moves all bodies and what is passed along, and returns by how much, usually
    /// zero. The game adds the same to its own world coordinates: particles, lights, sounds.
    pub fn step(
        &mut self,
        focus: Handle<Body>,
        bodies: &mut Bodies,
        road: Option<&mut Road>,
        water: Option<&mut Water>,
        player: Option<&mut Character>,
    ) -> Vec3 {
        let Some(at) = bodies.get(focus).map(|b| b.pose().position()) else { return Vec3::ZERO };
        // Each axis on its own, so that a road along Z keeps its X. Whole metres add up without rounding.
        let back = |v: f32| if v.abs() > self.threshold { -v.round() } else { 0.0 };
        let delta = Vec3::new(back(at.x), 0.0, back(at.z));
        if delta == Vec3::ZERO {
            return delta;
        }
        bodies.shift(delta);
        if let Some(road) = road {
            road.shift(delta);
        }
        if let Some(water) = water {
            water.shift(delta);
        }
        if let Some(player) = player {
            player.position += delta;
        }
        self.now.offset -= delta.as_dvec3();
        self.now.shifts += 1;
        delta
    }

    pub fn save(&self) -> OriginSave {
        self.now
    }

    pub fn restore(&mut self, saved: &OriginSave) -> Result<(), AngineError> {
        if !saved.offset.is_finite() {
            return Err(bad_save("OriginShifter", "offset"));
        }
        self.now = *saved;
        Ok(())
    }
}
