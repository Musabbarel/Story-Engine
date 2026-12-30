//! One water surface: a sum of sine waves with its own clock. Boats and shaders read the same one.

use std::f64::consts::TAU;
use std::fmt::Write;

use glam::{DVec2, Vec3};
use serde::{Deserialize, Serialize};

use super::data::WaterDef;
use super::{SAVE_MAX, bad_save};
use crate::core::error::AngineError;
use crate::core::step::STEP_HZ;

pub const MAX_WAVES: usize = 4;

/// `amplitude * sin(kx * x + kz * z - omega * t + phase)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wave {
    amplitude: f64,
    kx: f64,
    kz: f64,
    omega: f64,
    phase: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSample {
    pub height: f32,
    /// Unit vector.
    pub normal: Vec3,
    /// How fast the surface rises here, metres per second.
    pub rise: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WaterSave {
    steps: u64,
    offset: DVec2,
}

/// The water of a level. The game owns it, calls `tick` once per step and lends it to every boat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    base_height: f32,
    waves: [Wave; MAX_WAVES],
    count: usize,
    clock: WaterSave,
}

impl Water {
    /// Waves beyond `MAX_WAVES` are left out; `WaterDef::parse` refuses them.
    pub fn new(def: &WaterDef) -> Self {
        let mut waves = [Wave::default(); MAX_WAVES];
        for (wave, d) in waves.iter_mut().zip(&def.waves) {
            let k = TAU / f64::from(d.wavelength);
            let along = d.direction.normalize_or_zero().as_dvec2() * k;
            let (amplitude, phase) = (f64::from(d.amplitude), f64::from(d.phase));
            *wave = Wave { amplitude, kx: along.x, kz: along.y, omega: k * f64::from(d.speed), phase };
        }
        let count = def.waves.len().min(MAX_WAVES);
        Self { base_height: def.base_height, waves, count, clock: WaterSave::default() }
    }

    /// Advances the waves by one 60 Hz step.
    pub fn tick(&mut self) {
        self.clock.steps += 1;
    }

    /// Seconds, for `Environment::time`, so that the shader shows the waves the boats feel.
    pub fn time(&self) -> f64 {
        self.clock.steps as f64 / f64::from(STEP_HZ)
    }

    /// The surface above `(x, z)` now.
    pub fn sample(&self, x: f32, z: f32) -> WaterSample {
        let at = DVec2::new(f64::from(x), f64::from(z)) + self.clock.offset;
        let time = self.time();
        let (mut height, mut dx, mut dz, mut rise) = (0.0, 0.0, 0.0, 0.0);
        for w in &self.waves[..self.count] {
            let (sin, cos) = (w.kx * at.x + w.kz * at.y - w.omega * time + w.phase).sin_cos();
            height += w.amplitude * sin;
            dx += w.amplitude * w.kx * cos;
            dz += w.amplitude * w.kz * cos;
            rise -= w.amplitude * w.omega * cos;
        }
        WaterSample {
            height: self.base_height + height as f32,
            normal: Vec3::new(-dx as f32, 1.0, -dz as f32).normalize(),
            rise: rise as f32,
        }
    }

    /// The same surface as GLSL: `vec4 water(vec2 xz, float time)` gives normal and height. Paste it into
    /// a custom material shader. It does not know about origin shifts.
    pub fn glsl(&self) -> String {
        let mut code = String::from("vec4 water(vec2 p, float t) {\n    vec3 s = vec3(0.0);\n    float a;\n");
        for w in &self.waves[..self.count] {
            let (kx, kz, amplitude) = (w.kx, w.kz, w.amplitude);
            let _ = writeln!(code, "    a = {kx:.6} * p.x + {kz:.6} * p.y - {:.6} * t + {:.6};", w.omega, w.phase);
            let _ = writeln!(code, "    s += {amplitude:.6} * vec3({kx:.6} * cos(a), {kz:.6} * cos(a), sin(a));");
        }
        let _ = writeln!(code, "    return vec4(normalize(vec3(-s.x, 1.0, -s.y)), {:.6} + s.z);\n}}", self.base_height);
        code
    }

    /// Keeps the waves where they are in the world when all coordinates move by `delta`.
    pub fn shift(&mut self, delta: Vec3) {
        self.clock.offset -= DVec2::new(f64::from(delta.x), f64::from(delta.z));
    }

    pub fn save(&self) -> WaterSave {
        self.clock
    }

    pub fn restore(&mut self, saved: &WaterSave) -> Result<(), AngineError> {
        if !(saved.offset.abs().max_element() <= SAVE_MAX as f64 && saved.offset.is_finite()) || saved.steps > SAVE_MAX
        {
            return Err(bad_save("Water", "steps, offset"));
        }
        self.clock = *saved;
        Ok(())
    }
}
