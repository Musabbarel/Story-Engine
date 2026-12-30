//! Generated sounds (decaying noise and tones, no files), the sounds of a step, looped voices.

use glam::{Quat, Vec3};

use crate::audio::{Audio, PlayOptions, Sound, VoiceHandle};

const RATE: u32 = 22_050;

/// (seconds, decay per second, tone Hz, noise share 0..1). Decay 0 is a loop: keep whole cycles in its
/// length, so that the end meets the start.
pub type Shape = (f32, f32, f32, f32);

pub struct SoundBank(Vec<Sound>);

impl SoundBank {
    /// One sound per shape, in order.
    pub fn synth(audio: &Audio, shapes: &[Shape]) -> Self {
        let mut seed = 0x2545_F491u32;
        let sounds = shapes.iter().map(|&(seconds, decay, hz, noise)| {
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

    /// A 3D one-shot. A full queue or a bad value drops it; the mixer counts that.
    pub fn play_at(&self, audio: &mut Audio, sound: usize, at: Vec3, volume: f32) {
        if let Some(s) = self.get(sound) {
            let options = PlayOptions { volume, ..Default::default() };
            let _ = audio.play(s, options.at(at.to_array(), 1.5, 40.0));
        }
    }
}

/// (sound, position) of this and earlier steps not yet played. Holds 64; more are dropped.
///
/// It cannot grow past them:
/// ```compile_fail,E0599
/// story_engine::fps::Cues::default().extend([(0, glam::Vec3::ZERO)]);
/// ```
pub struct Cues(Vec<(usize, Vec3)>);

impl Default for Cues {
    fn default() -> Self {
        Cues(Vec::with_capacity(64))
    }
}

impl std::fmt::Debug for Cues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::ops::Deref for Cues {
    type Target = [(usize, Vec3)];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Cues {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Cues {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Takes all of them out.
    pub fn drain(&mut self) -> std::vec::Drain<'_, (usize, Vec3)> {
        self.0.drain(..)
    }

    pub fn push(&mut self, sound: usize, at: Vec3) {
        if self.0.len() < 64 {
            self.0.push((sound, at));
        }
    }
}

/// The ear at `eye`, turned by `view`.
pub fn listen(audio: &mut Audio, eye: Vec3, view: Quat) {
    let _ = audio.set_listener(eye.to_array(), (view * Vec3::NEG_Z).to_array(), (view * Vec3::Y).to_array());
}

/// Keeps a looped 3D voice at (sound, volume, pitch, position); stops it without one or when silent.
pub fn keep_loop(
    audio: &mut Audio,
    handle: &mut Option<VoiceHandle>,
    want: Option<(Option<&Sound>, f32, f32, [f32; 3])>,
) {
    let Some((Some(sound), volume, pitch, at)) = want.filter(|w| w.1 > 0.01) else {
        if let Some(h) = handle.take() {
            let _ = audio.stop(h);
        }
        return;
    };
    match handle.filter(|&h| audio.is_playing(h)) {
        Some(h) => {
            let _ = audio.set_volume(h, volume);
            let _ = audio.set_pitch(h, pitch);
            let _ = audio.set_position(h, at);
        }
        None => {
            let options = PlayOptions { volume, pitch, looping: true, priority: 200, ..Default::default() };
            *handle = audio.play(sound, options.at(at, 4.0, 60.0)).ok();
        }
    }
}
