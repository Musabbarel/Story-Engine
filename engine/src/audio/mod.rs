//! Audio engine: 32-voice stereo mixer, 5 buses, 3D pan and distance, streaming, offline render.
//! See docs/ai/audio.md. Only the device layer uses cpal; mixing, decoding and resampling are ours.
//!
//! Threads: the game thread owns `Audio` and sends commands through a lock-free ring. The audio
//! thread (cpal callback or the null driver) owns the mixing and never locks, allocates, does I/O or
//! drops heap data. Loader threads decode streams ahead. `Audio::offline` runs the same mixer on the
//! caller's thread so tests and agents can render sound to a buffer.

// `chunks_exact(2)` over runtime-length stereo buffers reads clearer than `as_chunks` and compiles the same.
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod decode;
pub mod mixer;
pub mod ring;
pub mod stream;

mod device;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use crate::core::error::{self, AngineError};
use decode::{Decoded, OggSource, PcmSource, decode_any, resample};
use device::{CpalDriver, MixerCell, NullDriver};
pub use mixer::{BLOCK, BUSES, Bus, LIMITER_KNEE, Spatial, VOICES, distance_gain, pan_gains, soft_limit};
use mixer::{Command, Garbage, Mixer, PlayCmd, Shared, SoundData, Src, StreamVoice, VoiceParams};
use stream::{RING_FRAMES, StreamLoader, StreamShared};

const COMMAND_QUEUE: usize = 1024;
const GARBAGE_QUEUE: usize = 256;
/// Sample rate of `Audio::null` and the default of `Audio::offline`.
pub const DEFAULT_RATE: u32 = 48_000;

/// A decoded sound in memory at the output sample rate. Cheap to clone and play many times.
#[derive(Clone)]
pub struct Sound(Arc<SoundData>);

impl Sound {
    pub fn frames(&self) -> usize {
        self.0.frames()
    }
    pub fn channels(&self) -> usize {
        self.0.channels
    }
    pub fn sample_rate(&self) -> u32 {
        self.0.rate
    }
    pub fn duration_seconds(&self) -> f32 {
        self.frames() as f32 / self.0.rate as f32
    }
    /// Interleaved samples.
    pub fn samples(&self) -> &[f32] {
        &self.0.samples
    }
}

/// Identifies one playing sound. Never reused, so a stale handle is simply "not playing".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceHandle(u64);

impl VoiceHandle {
    pub fn id(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayOptions {
    /// 0..16, linear gain. Default 1.
    pub volume: f32,
    /// Playback speed, 0.05..8 (memory sounds only; streams ignore it). Default 1.
    pub pitch: f32,
    pub looping: bool,
    /// Higher survives when all 32 voices are busy. Default 100.
    pub priority: u8,
    pub bus: Bus,
    /// -1 (left) .. 1 (right), mono sounds only. Ignored when `spatial` is set. Default 0.
    pub pan: f32,
    pub spatial: Option<Spatial>,
    /// 0 (open) .. 1 (fully muffled) low-pass. Default 0.
    pub occlusion: f32,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch: 1.0,
            looping: false,
            priority: 100,
            bus: Bus::Effects,
            pan: 0.0,
            spatial: None,
            occlusion: 0.0,
        }
    }
}

impl PlayOptions {
    /// Places the sound in the world: full volume inside `min`, silent beyond `max`.
    pub fn at(mut self, position: [f32; 3], min_distance: f32, max_distance: f32) -> Self {
        self.spatial = Some(Spatial { position, min_distance, max_distance });
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// A real sound device through cpal.
    Device,
    /// No device: the mixer runs in real time and the audio is discarded.
    Null,
    /// No device and no clock: the caller renders with `render_into`.
    Offline,
}

#[derive(Clone, Debug)]
pub struct OutputInfo {
    pub kind: OutputKind,
    pub device: String,
    pub sample_rate: u32,
    /// Why this is not a real device (a full error report), if it fell back.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioStats {
    pub active_voices: u64,
    pub started: u64,
    /// Voices cut to make room for a more important sound.
    pub stolen: u64,
    /// New sounds not played because they ranked lowest.
    pub rejected_lowest: u64,
    pub stream_underruns: u64,
    /// Output samples that reached the limiter knee.
    pub limiter_samples: u64,
    /// Resources the audio thread could not hand back (should stay 0).
    pub leaked: u64,
    /// Commands dropped because the queue to the audio thread was full.
    pub commands_dropped: u64,
    pub blocks_mixed: u64,
}

enum Backend {
    Offline(Vec<StreamLoader>),
    Null(#[allow(dead_code)] NullDriver), // held for its Drop
    Device(CpalDriver),
    /// Transient state while switching.
    Gone,
}

pub struct Audio {
    cell: Arc<MixerCell>,
    cmd: ring::Producer<Command>,
    garbage: ring::Consumer<Garbage>,
    shared: Arc<Shared>,
    next_id: u64,
    commands_dropped: u64,
    rate: u32,
    backend: Backend,
    info: OutputInfo,
}

fn invalid(what: &str, measured: impl Into<String>, limit: &str) -> AngineError {
    AngineError::new(error::AUDIO_INVALID_ARGUMENT, what, measured, limit)
}

fn check(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), AngineError> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(invalid(what, format!("{v}"), &format!("finite, {lo}..={hi}")))
    }
}

fn check_pos(what: &str, p: [f32; 3]) -> Result<(), AngineError> {
    if p.iter().all(|v| v.is_finite()) { Ok(()) } else { Err(invalid(what, format!("{p:?}"), "finite numbers")) }
}

fn validate(o: &PlayOptions) -> Result<(), AngineError> {
    check("volume", o.volume, 0.0, 16.0)?;
    check("pitch", o.pitch, 0.05, 8.0)?;
    check("pan", o.pan, -1.0, 1.0)?;
    check("occlusion", o.occlusion, 0.0, 1.0)?;
    if let Some(s) = o.spatial {
        check_pos("position", s.position)?;
        if !(s.min_distance.is_finite()
            && s.max_distance.is_finite()
            && s.min_distance >= 0.0
            && s.max_distance > s.min_distance)
        {
            return Err(invalid(
                "distances",
                format!("min {} max {}", s.min_distance, s.max_distance),
                "0 <= min < max, finite",
            ));
        }
    }
    Ok(())
}

impl Audio {
    fn build(rate: u32, make_backend: impl FnOnce(&Arc<MixerCell>) -> (Backend, OutputInfo)) -> Self {
        let (cmd, cmd_rx) = ring::channel(COMMAND_QUEUE);
        let (garbage_tx, garbage) = ring::channel(GARBAGE_QUEUE);
        let shared = Arc::new(Shared::new());
        let cell = Arc::new(MixerCell::new(Mixer::new(rate, cmd_rx, garbage_tx, shared.clone())));
        let (backend, info) = make_backend(&cell);
        Self { cell, cmd, garbage, shared, next_id: 1, commands_dropped: 0, rate, backend, info }
    }

    /// Opens the default sound device. Never fails: without a device it runs on the null output and
    /// `output().note` says why (error E0904).
    pub fn open() -> Self {
        match device::default_device_rate() {
            Ok((rate, _)) => {
                let mut failure = None;
                let audio = Self::build(rate, |cell| match device::open_cpal(cell.clone()) {
                    Ok(d) => {
                        let info = OutputInfo {
                            kind: OutputKind::Device,
                            device: d.name.clone(),
                            sample_rate: d.rate,
                            note: None,
                        };
                        (Backend::Device(d), info)
                    }
                    Err(e) => {
                        failure = Some(e.to_string());
                        (
                            Backend::Gone,
                            OutputInfo { kind: OutputKind::Null, device: "null".into(), sample_rate: rate, note: None },
                        )
                    }
                });
                match failure {
                    None => audio,
                    Some(note) => Self::null_with_note(audio.rate, note),
                }
            }
            Err(e) => Self::null_with_note(DEFAULT_RATE, e.to_string()),
        }
    }

    fn null_with_note(rate: u32, note: String) -> Self {
        Self::build(rate, |cell| {
            let info =
                OutputInfo { kind: OutputKind::Null, device: "null".into(), sample_rate: rate, note: Some(note) };
            (Backend::Null(NullDriver::start(cell.clone(), rate)), info)
        })
    }

    /// Forced null output (real-time clock, audio discarded). For servers and tests.
    pub fn null() -> Self {
        Self::build(DEFAULT_RATE, |cell| {
            let info =
                OutputInfo { kind: OutputKind::Null, device: "null".into(), sample_rate: DEFAULT_RATE, note: None };
            (Backend::Null(NullDriver::start(cell.clone(), DEFAULT_RATE)), info)
        })
    }

    /// No device, no clock: call `render_into` to produce audio. Deterministic for the same commands.
    pub fn offline(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.clamp(8_000, 192_000);
        Self::build(sample_rate, |_| {
            let info = OutputInfo { kind: OutputKind::Offline, device: "offline".into(), sample_rate, note: None };
            (Backend::Offline(Vec::new()), info)
        })
    }

    pub fn output(&self) -> &OutputInfo {
        &self.info
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    // ----------------------------------------------------------- loading

    pub fn load(&self, path: &Path) -> Result<Sound, AngineError> {
        let bytes = std::fs::read(path).map_err(|e| {
            AngineError::new(error::AUDIO_FILE_UNREADABLE, path.display().to_string(), e.to_string(), "readable file")
        })?;
        self.load_bytes(&bytes, &path.display().to_string())
    }

    /// Decodes WAV or Ogg Vorbis (detected by content) and resamples to the output rate.
    pub fn load_bytes(&self, bytes: &[u8], origin: &str) -> Result<Sound, AngineError> {
        Ok(self.sound_from_decoded(decode_any(bytes, origin)?))
    }

    pub fn sound_from_decoded(&self, d: Decoded) -> Sound {
        let samples = resample(&d.samples, d.channels, d.rate, self.rate);
        Sound(Arc::new(SoundData { samples: samples.into_boxed_slice(), channels: d.channels, rate: self.rate }))
    }

    /// Builds a mono sound from samples at `rate` (resampled to the output rate). Handy for generated sounds.
    pub fn sound_from_mono(&self, samples: &[f32], rate: u32) -> Sound {
        self.sound_from_decoded(Decoded { rate, channels: 1, samples: samples.to_vec() })
    }

    // ----------------------------------------------------------- playing

    fn send(&mut self, c: Command) -> Result<(), AngineError> {
        self.cmd.push(c).map_err(|_| {
            self.commands_dropped += 1;
            AngineError::new(
                error::AUDIO_QUEUE_FULL,
                "audio command",
                format!("{COMMAND_QUEUE} commands queued"),
                "free space in the queue",
            )
        })
    }

    fn params(o: &PlayOptions) -> VoiceParams {
        VoiceParams {
            volume: o.volume,
            pitch: o.pitch,
            looping: o.looping,
            priority: o.priority,
            bus: o.bus,
            pan: o.pan,
            spatial: o.spatial,
            occlusion: o.occlusion,
        }
    }

    fn start(&mut self, src: Src, o: &PlayOptions) -> Result<VoiceHandle, AngineError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(Command::Play(PlayCmd { id, src, params: Self::params(o) }))?;
        Ok(VoiceHandle(id))
    }

    /// Starts a sound. The handle is valid at once; the voice becomes audible within one 64-frame block.
    /// If all 32 voices are busy and this sound ranks lowest, it is not played (`stats().rejected_lowest`).
    pub fn play(&mut self, sound: &Sound, opts: PlayOptions) -> Result<VoiceHandle, AngineError> {
        validate(&opts)?;
        self.start(Src::Mem(sound.0.clone()), &opts)
    }

    /// Streams an Ogg Vorbis file (music, speech). `opts.looping` loops it seamlessly.
    pub fn stream_file(&mut self, path: &Path, opts: PlayOptions) -> Result<VoiceHandle, AngineError> {
        self.stream_source(Box::new(OggSource::open(path)?), opts)
    }

    /// Streams any `PcmSource`. The ring is pre-filled before this returns, so playback starts without an underrun.
    pub fn stream_source(&mut self, source: Box<dyn PcmSource>, opts: PlayOptions) -> Result<VoiceHandle, AngineError> {
        validate(&opts)?;
        let (tx, rx) = ring::channel::<f32>(RING_FRAMES * 2);
        let shared = Arc::new(StreamShared::default());
        let mut loader = StreamLoader::new(source, self.rate, opts.looping, tx, shared.clone());
        loader.pump().map_err(|e| {
            AngineError::new(error::AUDIO_STREAM_FAILED, e.subject.clone(), e.measured.clone(), "decodable stream")
        })?;
        let mut thread = None;
        match &mut self.backend {
            Backend::Offline(loaders) => loaders.push(loader),
            _ => {
                let sh = shared.clone();
                thread = Some(std::thread::spawn(move || {
                    while !sh.stop.load(Relaxed) && !sh.eof.load(Relaxed) {
                        if loader.pump().is_err() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(4));
                    }
                }));
            }
        }
        let mut opts = opts;
        opts.pitch = 1.0;
        self.start(Src::Stream(StreamVoice { ring: rx, shared, thread }), &opts)
    }

    pub fn stop(&mut self, h: VoiceHandle) -> Result<(), AngineError> {
        self.send(Command::Stop { id: h.0 })
    }

    pub fn stop_all(&mut self) -> Result<(), AngineError> {
        self.send(Command::StopAll)
    }

    pub fn set_volume(&mut self, h: VoiceHandle, volume: f32) -> Result<(), AngineError> {
        check("volume", volume, 0.0, 16.0)?;
        self.send(Command::SetVolume { id: h.0, volume })
    }

    pub fn set_pitch(&mut self, h: VoiceHandle, pitch: f32) -> Result<(), AngineError> {
        check("pitch", pitch, 0.05, 8.0)?;
        self.send(Command::SetPitch { id: h.0, pitch })
    }

    pub fn set_pan(&mut self, h: VoiceHandle, pan: f32) -> Result<(), AngineError> {
        check("pan", pan, -1.0, 1.0)?;
        self.send(Command::SetPan { id: h.0, pan })
    }

    /// Moves a 3D voice (ignored for voices started without `spatial`).
    pub fn set_position(&mut self, h: VoiceHandle, position: [f32; 3]) -> Result<(), AngineError> {
        check_pos("position", position)?;
        self.send(Command::SetPosition { id: h.0, position })
    }

    /// 0 = open air, 1 = fully muffled (low-pass to about 500 Hz). Set by the game from its own occlusion test.
    pub fn set_occlusion(&mut self, h: VoiceHandle, amount: f32) -> Result<(), AngineError> {
        check("occlusion", amount, 0.0, 1.0)?;
        self.send(Command::SetOcclusion { id: h.0, amount })
    }

    /// Smooth (about 20 ms) bus volume. `Bus::Master` scales everything.
    pub fn set_bus_volume(&mut self, bus: Bus, volume: f32) -> Result<(), AngineError> {
        check("bus volume", volume, 0.0, 4.0)?;
        self.send(Command::SetBusVolume { bus, volume })
    }

    /// Listener position and orientation (right = forward x up). Default: origin, forward -Z, up +Y.
    pub fn set_listener(&mut self, position: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> Result<(), AngineError> {
        check_pos("listener position", position)?;
        check_pos("listener forward", forward)?;
        check_pos("listener up", up)?;
        self.send(Command::SetListener { position, forward, up })
    }

    /// True while the voice is queued, starting, playing or fading out. False once it ended, was
    /// rejected, or the handle is stale.
    pub fn is_playing(&self, h: VoiceHandle) -> bool {
        h.0 > self.shared.processed_id.load(Relaxed)
            || self.shared.active_ids.iter().chain(self.shared.pending_ids.iter()).any(|a| a.load(Relaxed) == h.0)
    }

    pub fn stats(&self) -> AudioStats {
        let s = &self.shared;
        AudioStats {
            active_voices: s.active_voices.load(Relaxed),
            started: s.started.load(Relaxed),
            stolen: s.stolen.load(Relaxed),
            rejected_lowest: s.rejected_lowest.load(Relaxed),
            stream_underruns: s.stream_underruns.load(Relaxed),
            limiter_samples: s.limiter_samples.load(Relaxed),
            leaked: s.leaked.load(Relaxed),
            commands_dropped: self.commands_dropped,
            blocks_mixed: s.blocks_mixed.load(Relaxed),
        }
    }

    // ------------------------------------------------------- maintenance

    /// Call once per frame: frees sounds and streams the audio thread retired, and handles device loss.
    pub fn update(&mut self) {
        while let Some(g) = self.garbage.pop() {
            match g {
                Garbage::Sound(_) => {}
                Garbage::Stream(mut s) => {
                    s.shared.stop.store(true, Relaxed);
                    if let Some(t) = s.thread.take() {
                        let _ = t.join();
                    }
                }
            }
        }
        if let Backend::Offline(loaders) = &mut self.backend {
            loaders.retain(|l| !l.shared().stop.load(Relaxed));
        }
        if let Backend::Device(d) = &self.backend
            && d.lost.load(Relaxed)
        {
            let note = AngineError::new(error::AUDIO_DEVICE_LOST, d.name.clone(), "stream error", "running stream")
                .to_string();
            self.backend = Backend::Gone; // drops the cpal stream
            self.backend = Backend::Null(NullDriver::start(self.cell.clone(), self.rate));
            self.info =
                OutputInfo { kind: OutputKind::Null, device: "null".into(), sample_rate: self.rate, note: Some(note) };
        }
    }

    /// Offline only: mixes `out.len() / 2` stereo frames into `out`. Pre-fills streams first so the
    /// result never depends on thread timing. Does not allocate once streams are playing.
    pub fn render_into(&mut self, out: &mut [f32]) -> Result<(), AngineError> {
        let Backend::Offline(loaders) = &mut self.backend else {
            return Err(AngineError::new(
                error::AUDIO_INVALID_ARGUMENT,
                "render_into",
                format!("{:?} output", self.info.kind),
                "Audio::offline",
            ));
        };
        for chunk in out.chunks_mut(BLOCK * 8) {
            for l in loaders.iter_mut() {
                let _ = l.pump();
            }
            self.cell.run(|m| m.process(chunk));
        }
        self.update();
        Ok(())
    }

    /// Offline only: renders `frames` stereo frames to a new buffer.
    pub fn render(&mut self, frames: usize) -> Result<Vec<f32>, AngineError> {
        let mut out = vec![0.0; frames * 2];
        self.render_into(&mut out)?;
        Ok(out)
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.backend = Backend::Gone; // stops the device callback or null thread first
        self.cell.run(|m| m.shutdown());
        self.update();
    }
}
