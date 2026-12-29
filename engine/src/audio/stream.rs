//! Streaming: a loader decodes ahead into a ring; the mixer only reads the ring.
//!
//! The loader resamples to the device rate, loops by rewinding the source without flushing the
//! resampler (no gap, no click at the loop point) and never touches the audio thread. If the ring
//! runs dry the mixer plays silence and counts an underrun; it never waits.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::decode::{PcmSource, Resampler};
use super::ring::Producer;
use crate::core::error::AngineError;

/// Frames the ring can hold (per stereo frame two floats): about 0.7 s at 48 kHz.
pub const RING_FRAMES: usize = 32768;
/// The loader refills when at least this many frames are free.
const REFILL_FRAMES: usize = 2048;

#[derive(Default)]
pub struct StreamShared {
    /// Set after the last frame has been pushed (never for looping streams).
    pub eof: AtomicBool,
    /// Asks the loader thread to exit.
    pub stop: AtomicBool,
    /// The decoder failed; the stream ends early.
    pub failed: AtomicBool,
}

pub struct StreamLoader {
    source: Box<dyn PcmSource>,
    res: Resampler,
    looping: bool,
    ring: Producer<f32>,
    shared: Arc<StreamShared>,
    /// Resampled stereo frames waiting for ring space.
    pend: Vec<f32>,
    pend_pos: usize,
    raw: Vec<f32>,
    out: Vec<f32>,
    done: bool,
    empty_reads: u32,
}

impl StreamLoader {
    pub fn new(
        source: Box<dyn PcmSource>,
        device_rate: u32,
        looping: bool,
        ring: Producer<f32>,
        shared: Arc<StreamShared>,
    ) -> Self {
        let res = Resampler::new(source.rate(), device_rate, source.channels());
        Self {
            source,
            res,
            looping,
            ring,
            shared,
            pend: Vec::new(),
            pend_pos: 0,
            raw: Vec::new(),
            out: Vec::new(),
            done: false,
            empty_reads: 0,
        }
    }

    pub fn shared(&self) -> &Arc<StreamShared> {
        &self.shared
    }

    /// Decodes until the ring is full or the stream ended. Returns quickly when there is nothing to do.
    pub fn pump(&mut self) -> Result<(), AngineError> {
        loop {
            if self.pend_pos < self.pend.len() {
                self.pend_pos += self.ring.push_slice(&self.pend[self.pend_pos..]);
                if self.pend_pos < self.pend.len() {
                    return Ok(()); // ring full
                }
                self.pend.clear();
                self.pend_pos = 0;
            }
            if self.done {
                self.shared.eof.store(true, Ordering::Release);
                return Ok(());
            }
            if self.ring.free() < REFILL_FRAMES * 2 {
                return Ok(());
            }
            self.raw.clear();
            let frames =
                self.source.read(&mut self.raw).inspect_err(|_| self.shared.failed.store(true, Ordering::Release))?;
            self.out.clear();
            if frames == 0 {
                if self.looping {
                    self.empty_reads += 1;
                    if self.empty_reads > 2 {
                        self.shared.failed.store(true, Ordering::Release);
                        self.done = true; // an empty source cannot loop
                        continue;
                    }
                    self.source.rewind().inspect_err(|_| self.shared.failed.store(true, Ordering::Release))?;
                    continue;
                }
                self.res.finish(&mut self.out);
                self.done = true;
            } else {
                self.empty_reads = 0;
                self.res.process(&self.raw, &mut self.out);
            }
            let ch = self.source.channels();
            for f in self.out.chunks_exact(ch) {
                let (l, r) = (f[0], f[ch - 1]);
                self.pend.push(if l.is_finite() { l } else { 0.0 });
                self.pend.push(if r.is_finite() { r } else { 0.0 });
            }
        }
    }
}
