//! The sounds of a game by name (files, or generated: decaying noise and tones), the sounds of a step, looped
//! voices.

use std::collections::BTreeMap;
use std::path::Path;

use glam::{Quat, Vec3};

use super::level::fail;
use crate::audio::{Audio, Decoded, PlayOptions, Sound, VoiceHandle, decode_any};
use crate::core::error::Errors;
use crate::core::names::closest;

const RATE: u32 = 22_050;

/// (seconds, decay per second, tone Hz, noise share 0..1). Decay 0 is a loop: keep whole cycles in its
/// length, so that the end meets the start.
pub type Shape = (f32, f32, f32, f32);

/// The samples of a shape. The name seeds the noise, so another sound more changes none of the others.
fn synth(name: &str, (seconds, decay, hz, noise): Shape) -> Decoded {
    let mut seed = name.bytes().fold(0x2545_F491u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)) | 1;
    let samples = (0..(seconds * RATE as f32) as usize).map(|i| {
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
    });
    Decoded { rate: RATE, channels: 1, samples: samples.collect() }
}

/// Every sound of a game by name, read without an audio device. Ids follow the sorted names.
#[derive(Default)]
pub struct SoundSet {
    names: Vec<String>,
    sounds: Vec<Decoded>,
}

impl SoundSet {
    /// The `.wav` and `.ogg` files of `data/sounds/`, named without the ending, and the generated ones of
    /// `data/sounds.ron`: a map from name to [`Shape`]. Either may be missing.
    pub fn load(data: &Path) -> Result<SoundSet, Errors> {
        let mut errors = Vec::new();
        let mut all: BTreeMap<String, Decoded> = BTreeMap::new();
        let table = data.join("sounds.ron");
        if table.exists() {
            let shapes: BTreeMap<String, Shape> = super::level::read_ron(&table)?;
            for (name, shape) in shapes {
                let (seconds, decay, hz, noise) = shape;
                if !(seconds > 0.0 && seconds <= 30.0 && decay >= 0.0 && hz >= 0.0 && (0.0..=1.0).contains(&noise)) {
                    let limit = "(seconds 0..=30, decay from 0, Hz from 0, noise 0..=1)";
                    errors.push(fail(format!("sounds.ron `{name}`"), format!("{shape:?}"), limit));
                    continue;
                }
                all.insert(name.clone(), synth(&name, shape));
            }
        }
        for path in super::level::files(&data.join("sounds"), &["wav", "ogg"])? {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let read =
                std::fs::read(&path).map_err(|e| fail(path.display().to_string(), e.to_string(), "a readable file"));
            match read.and_then(|bytes| decode_any(&bytes, &path.display().to_string())) {
                Ok(_) if all.contains_key(&name) => {
                    errors.push(fail(path.display().to_string(), "a second sound of this name", "one per name"));
                }
                Ok(d) => drop(all.insert(name, d)),
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            return Err(errors.into());
        }
        let (names, sounds) = all.into_iter().unzip();
        Ok(SoundSet { names, sounds })
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The error names the closest sound there is.
    pub fn id(&self, name: &str) -> Result<u16, crate::core::error::EngineError> {
        self.find(name).ok_or_else(|| {
            fail("sound", format!("no sound `{name}`"), closest(name, self.names.iter().map(String::as_str)))
        })
    }

    pub(super) fn find(&self, name: &str) -> Option<u16> {
        self.names.binary_search_by(|n| n.as_str().cmp(name)).ok().map(|i| i as u16)
    }

    pub fn seconds(&self, sound: u16) -> f32 {
        self.sounds.get(usize::from(sound)).map_or(0.0, |d| d.frames() as f32 / d.rate as f32)
    }

    /// The same ids, ready to play on `audio`.
    pub fn open(&self, audio: &Audio) -> SoundBank {
        SoundBank(self.sounds.iter().map(|d| audio.sound_from_decoded(d.clone())).collect())
    }
}

/// The sounds of a [`SoundSet`] on a device, by its ids.
pub struct SoundBank(Vec<Sound>);

impl SoundBank {
    pub fn get(&self, sound: u16) -> Option<&Sound> {
        self.0.get(usize::from(sound))
    }

    /// A 3D one-shot. A full queue or a bad value drops it; the mixer counts that.
    pub fn play_at(&self, audio: &mut Audio, sound: u16, at: Vec3, volume: f32) {
        if let Some(s) = self.get(sound) {
            let options = PlayOptions { volume, ..Default::default() };
            let _ = audio.play(s, options.at(at, 1.5, 40.0));
        }
    }
}

/// (sound, position) of this and earlier steps not yet played. Holds 64; more are dropped.
///
/// It cannot grow past them:
/// ```compile_fail,E0599
/// story_engine::fps::Cues::default().extend([(0, glam::Vec3::ZERO)]);
/// ```
pub struct Cues(Vec<(u16, Vec3)>);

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
    type Target = [(u16, Vec3)];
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
    pub fn drain(&mut self) -> std::vec::Drain<'_, (u16, Vec3)> {
        self.0.drain(..)
    }

    pub fn push(&mut self, sound: u16, at: Vec3) {
        if self.0.len() < 64 {
            self.0.push((sound, at));
        }
    }
}

/// The ear at `eye`, turned by `view`.
pub fn listen(audio: &mut Audio, eye: Vec3, view: Quat) {
    let _ = audio.set_listener(eye, view * Vec3::NEG_Z, view * Vec3::Y);
}

/// Keeps a looped 3D voice at (sound, volume, pitch, position); stops it without one or when silent.
pub fn keep_loop(audio: &mut Audio, handle: &mut Option<VoiceHandle>, want: Option<(Option<&Sound>, f32, f32, Vec3)>) {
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
