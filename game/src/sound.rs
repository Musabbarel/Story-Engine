//! The game's sounds, generated: decaying noise and tones. No files.

use story_engine::audio::{Audio, Sound};
use story_engine::fps;

use crate::content::SOUNDS;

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
    (0.45, 9.0, 110.0, 0.9),   // concrete
];

/// The sounds of this game, in the order of `SOUNDS`.
pub struct SoundBank(pub(crate) fps::SoundBank);

impl SoundBank {
    pub fn new(audio: &Audio) -> Self {
        Self(fps::SoundBank::synth(audio, &SHAPES))
    }

    pub fn get(&self, sound: usize) -> Option<&Sound> {
        self.0.get(sound)
    }
}
