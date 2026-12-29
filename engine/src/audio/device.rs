//! Output devices: cpal, a real-time null device, and the mixer cell they share.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat};

use super::mixer::Mixer;
use crate::core::error::{self, AngineError};

/// The mixer plus a busy flag. The audio callback uses `try_run`, which never waits: if the game
/// thread holds the mixer (only during device switch-over), the callback outputs silence instead.
pub struct MixerCell {
    busy: AtomicBool,
    mixer: UnsafeCell<Mixer>,
}

// SAFETY: access to the mixer is serialized by the `busy` flag (see try_run); Mixer owns only Send data.
unsafe impl Sync for MixerCell {}
// SAFETY: as above.
unsafe impl Send for MixerCell {}

impl MixerCell {
    pub fn new(m: Mixer) -> Self {
        Self { busy: AtomicBool::new(false), mixer: UnsafeCell::new(m) }
    }

    /// Runs `f` if nobody else is using the mixer; returns None (without blocking) otherwise.
    pub fn try_run<R>(&self, f: impl FnOnce(&mut Mixer) -> R) -> Option<R> {
        if self.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return None;
        }
        // SAFETY: the compare_exchange above gave this caller exclusive access until the store below.
        let r = f(unsafe { &mut *self.mixer.get() });
        self.busy.store(false, Ordering::Release);
        Some(r)
    }

    /// Game-thread use: spins until the mixer is free.
    pub fn run<R>(&self, mut f: impl FnMut(&mut Mixer) -> R) -> R {
        loop {
            if let Some(r) = self.try_run(&mut f) {
                return r;
            }
            std::hint::spin_loop();
        }
    }
}

/// Real-time null output: advances the mixer at the real-time rate and discards the audio.
pub struct NullDriver {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NullDriver {
    pub fn start(cell: Arc<MixerCell>, rate: u32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let frames = (rate / 100) as usize; // 10 ms
            let mut scratch = vec![0.0f32; frames * 2];
            let mut next = Instant::now();
            while !flag.load(Ordering::Relaxed) {
                cell.try_run(|m| m.process(&mut scratch));
                next += Duration::from_millis(10);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for NullDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct CpalDriver {
    _stream: cpal::Stream,
    pub lost: Arc<AtomicBool>,
    pub name: String,
    pub rate: u32,
}

/// Largest block the callback mixes at once; longer callbacks are split.
const CALLBACK_FRAMES: usize = 2048;

fn fill<T: Sample + FromSample<f32>>(cell: &MixerCell, scratch: &mut [f32], data: &mut [T], channels: usize) {
    for chunk in data.chunks_mut(CALLBACK_FRAMES * channels) {
        let frames = chunk.len() / channels;
        let stereo = &mut scratch[..frames * 2];
        if cell.try_run(|m| m.process(stereo)).is_none() {
            stereo.fill(0.0);
        }
        for (f, s) in chunk.chunks_exact_mut(channels).zip(stereo.chunks_exact(2)) {
            match channels {
                1 => f[0] = T::from_sample((s[0] + s[1]) * 0.5),
                _ => {
                    f[0] = T::from_sample(s[0]);
                    f[1] = T::from_sample(s[1]);
                    f[2..].iter_mut().for_each(|x| *x = T::from_sample(0.0));
                }
            }
        }
    }
}

/// Default output rate of the default device, without opening a stream.
pub fn default_device_rate() -> Result<(u32, String), AngineError> {
    let dev = cpal::default_host().default_output_device().ok_or_else(|| {
        AngineError::new(error::AUDIO_DEVICE_UNAVAILABLE, "default output device", "none found", "an output device")
    })?;
    let cfg = dev.default_output_config().map_err(|e| {
        AngineError::new(error::AUDIO_DEVICE_UNAVAILABLE, "default output config", e.to_string(), "a usable config")
    })?;
    Ok((cfg.sample_rate(), dev.id().map_or_else(|_| "unnamed device".into(), |i| i.to_string())))
}

pub fn open_cpal(cell: Arc<MixerCell>) -> Result<CpalDriver, AngineError> {
    let unavailable =
        |what: &str, e: String| AngineError::new(error::AUDIO_DEVICE_UNAVAILABLE, what, e, "an output stream");
    let dev = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| unavailable("default output device", "none found".into()))?;
    let name = dev.id().map_or_else(|_| "unnamed device".into(), |i| i.to_string());
    let supported = dev.default_output_config().map_err(|e| unavailable(&name, e.to_string()))?;
    let (format, channels, rate) =
        (supported.sample_format(), usize::from(supported.channels()), supported.sample_rate());
    let config: cpal::StreamConfig = supported.into();
    let lost = Arc::new(AtomicBool::new(false));
    let flag = lost.clone();
    let on_error = move |e: cpal::Error| {
        if !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged)
        {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let mut scratch = vec![0.0f32; CALLBACK_FRAMES * 2];
    let stream = match format {
        SampleFormat::F32 => dev.build_output_stream(
            config,
            move |d: &mut [f32], _: &cpal::OutputCallbackInfo| fill(&cell, &mut scratch, d, channels),
            on_error,
            None,
        ),
        SampleFormat::I16 => dev.build_output_stream(
            config,
            move |d: &mut [i16], _: &cpal::OutputCallbackInfo| fill(&cell, &mut scratch, d, channels),
            on_error,
            None,
        ),
        other => {
            return Err(AngineError::new(
                error::AUDIO_DEVICE_UNAVAILABLE,
                name,
                format!("sample format {other}"),
                "f32 or i16",
            ));
        }
    }
    .map_err(|e| unavailable(&name, e.to_string()))?;
    stream.play().map_err(|e| unavailable(&name, e.to_string()))?;
    Ok(CpalDriver { _stream: stream, lost, name, rate })
}
