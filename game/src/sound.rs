//! The game's sounds, generated: decaying noise and tones. No files.

use angine_engine::audio::{Audio, Sound};

use crate::content::SOUNDS;

const RATE: u32 = 22_050;

/// (seconds, decay per second, tone Hz, noise share 0..1) in the order of `SOUNDS`.
const SHAPES: [(f32, f32, f32, f32); SOUNDS.len()] = [
    (0.25, 18.0, 90.0, 0.8),   // shot
    (0.09, 45.0, 70.0, 0.5),   // step
    (0.12, 30.0, 220.0, 0.5),  // hit
    (0.50, 8.0, 2600.0, 0.6),  // glass
    (0.35, 12.0, 180.0, 0.6),  // wood
    (0.55, 7.0, 60.0, 0.8),    // brick
    (0.30, 14.0, 1500.0, 0.4), // ceramic
    (0.40, 6.0, 140.0, 0.2),   // door
    (0.04, 90.0, 1200.0, 0.1), // click
    (1.20, 4.0, 45.0, 0.65),   // boom
    // Loops: no decay, and whole cycles in their length, so that the end meets the start.
    (0.50, 0.0, 70.0, 0.12),   // car_engine
    (0.50, 0.0, 48.0, 0.3),    // boat_engine
    (0.50, 0.0, 900.0, 0.7),   // tire_skid
    (0.50, 0.0, 300.0, 0.95),  // water_spray
    (0.18, 22.0, 160.0, 0.35), // car_door_open
    (0.20, 24.0, 90.0, 0.45),  // car_door_close
    (0.30, 14.0, 110.0, 0.6),  // boat_board
    (0.20, 20.0, 80.0, 0.6),   // boat_step
];

pub struct SoundBank(Vec<Sound>);

impl SoundBank {
    pub fn new(audio: &Audio) -> Self {
        let mut seed = 0x2545_F491u32;
        let sounds = SHAPES.iter().map(|&(seconds, decay, hz, noise)| {
            let samples: Vec<f32> = (0..(seconds * RATE as f32) as usize)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let t = i as f32 / RATE as f32;
                    let hiss = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
                    let phase = std::f32::consts::TAU * hz * t;
                    // A loop is an engine or a wheel: overtones make it buzz, not hum.
                    let tone = if decay == 0.0 {
                        0.6 * phase.sin() + 0.3 * (2.0 * phase).sin() + 0.2 * (3.0 * phase).sin()
                    } else {
                        phase.sin()
                    };
                    (hiss * noise + tone * (1.0 - noise)) * (-decay * t).exp() * 0.5
                })
                .collect();
            audio.sound_from_mono(&samples, RATE)
        });
        Self(sounds.collect())
    }

    pub fn get(&self, sound: usize) -> Option<&Sound> {
        self.0.get(sound)
    }
}
