//! The mixer: 32 voices, 5 buses, soft limiter. Runs on the audio thread.
//!
//! Rules for everything reachable from `Mixer::process`: no locks, no allocation, no file I/O,
//! no blocking, and no `drop` of anything that owns heap memory (sounds and stream rings are handed
//! back to the game thread through the garbage ring).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread::JoinHandle;

use glam::Vec3;

use super::ring::{Consumer, Producer};
use super::stream::StreamShared;

pub const VOICES: usize = 32;
pub const BUSES: usize = 5;
/// Frames mixed per internal block. Commands are applied at block boundaries.
pub const BLOCK: usize = 64;
/// Gain and pan changes take this many frames (about 1.3 ms at 48 kHz): fast but click-free.
pub const VOICE_RAMP: f32 = 64.0;
/// Non-looping memory sounds fade out over their last frames so they never end on a step.
const END_FADE: f64 = 32.0;
const BUS_RAMP_SECONDS: f32 = 0.02;
const GARBAGE_LIMBO: usize = 64;
/// Output above this level is soft-limited; output never exceeds full scale (1.0).
pub const LIMITER_KNEE: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bus {
    Master = 0,
    Music = 1,
    Voice = 2,
    Effects = 3,
    Ambience = 4,
}

/// Decoded, device-rate audio in memory. Mono or stereo, interleaved.
pub struct SoundData {
    pub samples: Box<[f32]>,
    pub channels: usize,
    pub rate: u32,
}

impl SoundData {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }
}

pub struct StreamVoice {
    pub ring: Consumer<f32>,
    pub shared: Arc<StreamShared>,
    pub thread: Option<JoinHandle<()>>,
}

pub enum Src {
    None,
    Mem(Arc<SoundData>),
    Stream(StreamVoice),
}

/// Things the audio thread must not drop. The game thread drops them in `Audio::update`.
#[expect(dead_code, reason = "the payloads are only held so that the game thread drops them")]
pub enum Garbage {
    Sound(Arc<SoundData>),
    Stream(StreamVoice),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spatial {
    pub position: Vec3,
    pub min_distance: f32,
    pub max_distance: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct VoiceParams {
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
    pub priority: u8,
    pub bus: Bus,
    pub pan: f32,
    pub spatial: Option<Spatial>,
    pub occlusion: f32,
}

pub struct PlayCmd {
    pub id: u64,
    pub src: Src,
    pub params: VoiceParams,
}

pub enum Command {
    Play(PlayCmd),
    Stop { id: u64 },
    StopAll,
    SetVolume { id: u64, volume: f32 },
    SetPitch { id: u64, pitch: f32 },
    SetPan { id: u64, pan: f32 },
    SetPosition { id: u64, position: Vec3 },
    SetOcclusion { id: u64, amount: f32 },
    SetBusVolume { bus: Bus, volume: f32 },
    SetListener { position: Vec3, forward: Vec3, up: Vec3 },
}

/// State shared with the game thread. Only atomics: readable without locking.
pub struct Shared {
    pub active_ids: [AtomicU64; VOICES],
    pub pending_ids: [AtomicU64; VOICES],
    /// Highest play id the audio thread has looked at.
    pub processed_id: AtomicU64,
    pub active_voices: AtomicU64,
    pub started: AtomicU64,
    pub stolen: AtomicU64,
    pub rejected_lowest: AtomicU64,
    pub stream_underruns: AtomicU64,
    pub limiter_samples: AtomicU64,
    pub leaked: AtomicU64,
    pub blocks_mixed: AtomicU64,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            active_ids: std::array::from_fn(|_| AtomicU64::new(0)),
            pending_ids: std::array::from_fn(|_| AtomicU64::new(0)),
            processed_id: AtomicU64::new(0),
            active_voices: AtomicU64::new(0),
            started: AtomicU64::new(0),
            stolen: AtomicU64::new(0),
            rejected_lowest: AtomicU64::new(0),
            stream_underruns: AtomicU64::new(0),
            limiter_samples: AtomicU64::new(0),
            leaked: AtomicU64::new(0),
            blocks_mixed: AtomicU64::new(0),
        }
    }
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

struct Voice {
    active: bool,
    id: u64,
    age: u64,
    src: Src,
    p: VoiceParams,
    /// Playback position, 32.32 fixed point (frames).
    pos: u64,
    /// Current and target left/right gain (volume, attenuation and pan folded in).
    gl: f32,
    gr: f32,
    tl: f32,
    tr: f32,
    /// One-pole low-pass coefficient (1.0 = bypass), current and target.
    lp_a: f32,
    lp_target: f32,
    lp: [f32; 2],
    stopping: bool,
    dirty: bool,
    /// Rough audibility used to rank voices for stealing.
    loud: f32,
    pending: Option<PlayCmd>,
}

impl Voice {
    fn empty() -> Self {
        Self {
            active: false,
            id: 0,
            age: 0,
            src: Src::None,
            p: VoiceParams {
                volume: 1.0,
                pitch: 1.0,
                looping: false,
                priority: 0,
                bus: Bus::Effects,
                pan: 0.0,
                spatial: None,
                occlusion: 0.0,
            },
            pos: 0,
            gl: 0.0,
            gr: 0.0,
            tl: 0.0,
            tr: 0.0,
            lp_a: 1.0,
            lp_target: 1.0,
            lp: [0.0; 2],
            stopping: false,
            dirty: true,
            loud: 0.0,
            pending: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Listener {
    pos: [f32; 3],
    right: [f32; 3],
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Gain for a distance: 1 up to `min`, then `min / d` faded to exactly 0 at `max`.
pub fn distance_gain(d: f32, min: f32, max: f32) -> f32 {
    if d <= min {
        1.0
    } else if d >= max {
        0.0
    } else {
        (min / d) * (1.0 - (d - min) / (max - min))
    }
}

/// Equal-power pan: `pan` -1 (left) .. 1 (right) gives (left, right) gains with l^2 + r^2 = 1.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let theta = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (theta.cos(), theta.sin())
}

fn approach(cur: f32, target: f32, max_step: f32) -> f32 {
    let d = target - cur;
    if d.abs() <= max_step { target } else { cur + max_step.copysign(d) }
}

/// Soft limiter: identity below the knee, tanh curve above it. |y| <= 1 for any finite input.
pub fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= LIMITER_KNEE {
        x
    } else {
        (LIMITER_KNEE + (1.0 - LIMITER_KNEE) * ((a - LIMITER_KNEE) / (1.0 - LIMITER_KNEE)).tanh()).copysign(x)
    }
}

struct LowPass<'a> {
    on: bool,
    a: f32,
    state: &'a mut [f32; 2],
}

/// Playback position and speed are fixed point: 32 bits of frame index, 32 bits of fraction.
const ONE: u64 = 1 << 32;
const FRAC_SCALE: f32 = 1.0 / 4_294_967_296.0;

/// Adds one memory sound to `out` (stereo, one block). Returns true when a non-looping sound ended.
/// Fast paths cover mono sounds (the common case); everything else, and the frames next to loop or
/// end boundaries, take the general per-sample path.
fn mix_memory(
    sound: &SoundData,
    looping: bool,
    pos: &mut u64,
    inc: u64,
    lp: LowPass<'_>,
    out: &mut [f32],
    gains: [f32; 4],
) -> bool {
    let [mut gl, mut gr, dgl, dgr] = gains;
    let (ch, frames, data) = (sound.channels, sound.frames(), &sound.samples);
    let n = out.len() / 2;
    let mut k = 0;
    // Samples below `safe_end` need neither wrap-around nor the end fade.
    let safe_end = if looping { frames.saturating_sub(1) } else { frames.saturating_sub(END_FADE as usize + 1) };
    while k < n {
        let i0 = (*pos >> 32) as usize;
        if ch == 1 && i0 < safe_end {
            if inc == ONE && *pos & (ONE - 1) == 0 && !lp.on {
                // Unit speed on a whole frame: straight copy.
                let run = (n - k).min(safe_end - i0);
                let (o, src) = (&mut out[k * 2..(k + run) * 2], &data[i0..i0 + run]);
                if dgl == 0.0 && dgr == 0.0 {
                    // Steady gain (almost always): no ramp, so the loop vectorizes.
                    for (o, s) in o.chunks_exact_mut(2).zip(src) {
                        o[0] += s * gl;
                        o[1] += s * gr;
                    }
                } else {
                    for (o, s) in o.chunks_exact_mut(2).zip(src) {
                        o[0] += s * gl;
                        o[1] += s * gr;
                        gl += dgl;
                        gr += dgr;
                    }
                }
                *pos += run as u64 * ONE;
                k += run;
            } else {
                // Interpolated run. `run` keeps every sample (and its right neighbour) inside the data.
                let room = (((safe_end as u64) << 32) - *pos) / inc.max(1);
                let run = (n - k).min((room as usize).max(1));
                let mut p = *pos;
                for o in out[k * 2..(k + run) * 2].chunks_exact_mut(2) {
                    let i = (p >> 32) as usize;
                    let frac = (p as u32) as f32 * FRAC_SCALE;
                    let (a, b) = (data[i], data[i + 1]);
                    let mut s = a + (b - a) * frac;
                    if lp.on {
                        lp.state[0] += lp.a * (s - lp.state[0]);
                        s = lp.state[0];
                    }
                    o[0] += s * gl;
                    o[1] += s * gr;
                    gl += dgl;
                    gr += dgr;
                    p += inc;
                }
                if lp.on {
                    lp.state[1] = lp.state[0]; // mono: both channels are the same signal
                }
                *pos = p;
                k += run;
            }
            continue;
        }
        // General path: one frame, any channel count, low-pass, loop wrap and end fade.
        let mut p = *pos;
        let mut i0 = i0;
        if i0 >= frames {
            if looping && frames > 0 {
                p -= (i0 / frames * frames) as u64 * ONE;
                i0 = (p >> 32) as usize;
            } else {
                return true;
            }
        }
        let frac = (p as u32) as f32 * FRAC_SCALE;
        let mut i1 = i0 + 1;
        if i1 >= frames {
            i1 = if looping { 0 } else { i0 };
        }
        let (mut l, mut r);
        if ch == 1 {
            l = data[i0];
            if frac > 0.0 {
                l += (data[i1] - l) * frac;
            }
            r = l;
        } else {
            (l, r) = (data[i0 * 2], data[i0 * 2 + 1]);
            if frac > 0.0 {
                l += (data[i1 * 2] - l) * frac;
                r += (data[i1 * 2 + 1] - r) * frac;
            }
        }
        if lp.on {
            lp.state[0] += lp.a * (l - lp.state[0]);
            lp.state[1] += lp.a * (r - lp.state[1]);
            (l, r) = (lp.state[0], lp.state[1]);
        }
        let mut fade = 1.0;
        if !looping {
            let left = ((frames as u64) << 32).saturating_sub(p) as f64 * f64::from(FRAC_SCALE);
            if left < END_FADE {
                fade = (left / END_FADE) as f32;
            }
        }
        out[k * 2] += l * gl * fade;
        out[k * 2 + 1] += r * gr * fade;
        gl += dgl;
        gr += dgr;
        *pos = p + inc;
        k += 1;
    }
    false
}

pub struct Mixer {
    rate: f32,
    cmds: Consumer<Command>,
    garbage: Producer<Garbage>,
    limbo: [Option<Garbage>; GARBAGE_LIMBO],
    shared: Arc<Shared>,
    voices: Box<[Voice; VOICES]>,
    bus_cur: [f32; BUSES],
    bus_tgt: [f32; BUSES],
    master_cur: f32,
    master_tgt: f32,
    listener: Listener,
    next_age: u64,
    bus_buf: [[f32; BLOCK * 2]; BUSES],
    carry: [f32; BLOCK * 2],
    carry_pos: usize,
    carry_len: usize,
}

impl Mixer {
    pub fn new(rate: u32, cmds: Consumer<Command>, garbage: Producer<Garbage>, shared: Arc<Shared>) -> Self {
        Self {
            rate: rate as f32,
            cmds,
            garbage,
            limbo: std::array::from_fn(|_| None),
            shared,
            voices: Box::new(std::array::from_fn(|_| Voice::empty())),
            bus_cur: [1.0; BUSES],
            bus_tgt: [1.0; BUSES],
            master_cur: 1.0,
            master_tgt: 1.0,
            listener: Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0] },
            next_age: 0,
            bus_buf: [[0.0; BLOCK * 2]; BUSES],
            carry: [0.0; BLOCK * 2],
            carry_pos: 0,
            carry_len: 0,
        }
    }

    /// Fills `out` (interleaved stereo) with mixed audio. The audio callback calls this.
    pub fn process(&mut self, out: &mut [f32]) {
        let mut done = 0;
        let len = out.len() & !1;
        while done < len {
            if self.carry_pos == self.carry_len {
                self.render_block();
                self.carry_pos = 0;
                self.carry_len = BLOCK * 2;
            }
            let n = (len - done).min(self.carry_len - self.carry_pos);
            out[done..done + n].copy_from_slice(&self.carry[self.carry_pos..self.carry_pos + n]);
            self.carry_pos += n;
            done += n;
        }
    }

    fn render_block(&mut self) {
        self.flush_limbo();
        self.drain_commands();
        // Zero-fill the bus buffers, then add every voice.
        for b in self.bus_buf.iter_mut() {
            b.fill(0.0);
        }
        for vi in 0..VOICES {
            if self.voices[vi].active {
                self.mix_voice(vi);
            }
        }
        // Buses -> master with smoothed gains, then the limiter.
        let bus_step = BLOCK as f32 / (BUS_RAMP_SECONDS * self.rate);
        let m0 = self.master_cur;
        let m1 = approach(m0, self.master_tgt, bus_step);
        self.master_cur = m1;
        self.carry.fill(0.0);
        for b in 0..BUSES {
            let (g0, g1) = (self.bus_cur[b], approach(self.bus_cur[b], self.bus_tgt[b], bus_step));
            self.bus_cur[b] = g1;
            let dg = (g1 - g0) / BLOCK as f32;
            let mut g = g0;
            for (o, s) in self.carry.chunks_exact_mut(2).zip(self.bus_buf[b].chunks_exact(2)) {
                o[0] += s[0] * g;
                o[1] += s[1] * g;
                g += dg;
            }
        }
        let dm = (m1 - m0) / BLOCK as f32;
        let mut m = m0;
        let mut limited = 0u64;
        for pair in self.carry.chunks_exact_mut(2) {
            for s in pair.iter_mut() {
                let x = if (*s * m).is_finite() { *s * m } else { 0.0 };
                limited += u64::from(x.abs() > LIMITER_KNEE);
                *s = soft_limit(x);
            }
            m += dm;
        }
        if limited > 0 {
            self.shared.limiter_samples.fetch_add(limited, Relaxed);
        }
        self.shared.blocks_mixed.fetch_add(1, Relaxed);
    }

    /// Game-thread only (device closed): stops every stream loader and frees all sources.
    pub fn shutdown(&mut self) {
        fn release(src: Src) {
            if let Src::Stream(mut s) = src {
                s.shared.stop.store(true, std::sync::atomic::Ordering::Release);
                if let Some(t) = s.thread.take() {
                    let _ = t.join();
                }
            }
        }
        while let Some(cmd) = self.cmds.pop() {
            if let Command::Play(p) = cmd {
                release(p.src);
            }
        }
        for v in self.voices.iter_mut() {
            release(std::mem::replace(&mut v.src, Src::None));
            if let Some(p) = v.pending.take() {
                release(p.src);
            }
            v.active = false;
        }
        for slot in self.limbo.iter_mut() {
            if let Some(Garbage::Stream(s)) = slot.take() {
                release(Src::Stream(s));
            }
        }
        self.publish_ids();
    }

    // ------------------------------------------------------------ garbage

    fn retire(&mut self, g: Garbage) {
        if let Err(g) = self.garbage.push(g) {
            match self.limbo.iter_mut().find(|s| s.is_none()) {
                Some(slot) => *slot = Some(g),
                None => {
                    // Never drop here: leaking is the only non-blocking, allocation-free option left.
                    self.shared.leaked.fetch_add(1, Relaxed);
                    std::mem::forget(g);
                }
            }
        }
    }

    fn flush_limbo(&mut self) {
        for i in 0..GARBAGE_LIMBO {
            if let Some(Err(g)) = self.limbo[i].take().map(|g| self.garbage.push(g)) {
                self.limbo[i] = Some(g);
                break;
            }
        }
    }

    fn retire_src(&mut self, src: Src) {
        match src {
            Src::None => {}
            Src::Mem(a) => self.retire(Garbage::Sound(a)),
            Src::Stream(s) => self.retire(Garbage::Stream(s)),
        }
    }

    // ----------------------------------------------------------- commands

    fn drain_commands(&mut self) {
        while let Some(cmd) = self.cmds.pop() {
            match cmd {
                Command::Play(p) => {
                    self.shared.processed_id.fetch_max(p.id, Relaxed);
                    self.start(p);
                }
                Command::Stop { id } => self.stop(id),
                Command::StopAll => {
                    for i in 0..VOICES {
                        if let Some(p) = self.voices[i].pending.take() {
                            self.retire_src(p.src);
                        }
                        self.voices[i].stopping = true;
                    }
                    self.publish_ids();
                }
                Command::SetVolume { id, volume } => self.edit(id, |p| p.volume = volume),
                Command::SetPitch { id, pitch } => self.edit(id, |p| p.pitch = pitch),
                Command::SetPan { id, pan } => self.edit(id, |p| p.pan = pan),
                Command::SetOcclusion { id, amount } => self.edit(id, |p| p.occlusion = amount),
                Command::SetPosition { id, position } => self.edit(id, |p| {
                    if let Some(s) = p.spatial.as_mut() {
                        s.position = position;
                    }
                }),
                Command::SetBusVolume { bus, volume } => {
                    if bus == Bus::Master {
                        self.master_tgt = volume;
                    } else {
                        self.bus_tgt[bus as usize] = volume;
                    }
                    for v in self.voices.iter_mut() {
                        v.dirty = true;
                    }
                }
                Command::SetListener { position, forward, up } => {
                    let r = [
                        forward[1] * up[2] - forward[2] * up[1],
                        forward[2] * up[0] - forward[0] * up[2],
                        forward[0] * up[1] - forward[1] * up[0],
                    ];
                    let len = dot(r, r).sqrt();
                    let right = if len > 1e-6 { [r[0] / len, r[1] / len, r[2] / len] } else { [1.0, 0.0, 0.0] };
                    self.listener = Listener { pos: position.to_array(), right };
                    for v in self.voices.iter_mut() {
                        v.dirty = true;
                    }
                }
            }
        }
    }

    fn edit(&mut self, id: u64, f: impl Fn(&mut VoiceParams)) {
        for v in self.voices.iter_mut() {
            if v.active && v.id == id {
                f(&mut v.p);
                v.dirty = true;
            } else if let Some(p) = v.pending.as_mut().filter(|p| p.id == id) {
                f(&mut p.params);
            }
        }
    }

    fn stop(&mut self, id: u64) {
        for i in 0..VOICES {
            if self.voices[i].active && self.voices[i].id == id {
                self.voices[i].stopping = true;
            } else if let Some(p) = self.voices[i].pending.take_if(|p| p.id == id) {
                self.retire_src(p.src);
            }
        }
        self.publish_ids();
    }

    fn est_loud(&self, p: &VoiceParams) -> f32 {
        let atten = p.spatial.map_or(1.0, |s| {
            let d = dot(sub(s.position.to_array(), self.listener.pos), sub(s.position.to_array(), self.listener.pos))
                .sqrt();
            distance_gain(d, s.min_distance, s.max_distance)
        });
        p.volume * atten * self.bus_tgt[p.bus as usize]
    }

    fn start(&mut self, cmd: PlayCmd) {
        let loud = self.est_loud(&cmd.params);
        if let Some(v) = self.voices.iter().position(|v| !v.active) {
            self.init_voice(v, cmd);
            self.publish_ids();
            return;
        }
        // Full: victim = lowest priority, then quietest, then oldest. Voices already being replaced are skipped;
        // a voice that is fading out anyway is the cheapest victim.
        let rank = |v: &Voice| {
            (if v.stopping { -1 } else { i32::from(v.p.priority) }, if v.stopping { 0.0 } else { v.loud }, v.age)
        };
        let mut victim: Option<usize> = None;
        for (i, v) in self.voices.iter().enumerate() {
            if v.pending.is_some() {
                continue;
            }
            let better = match victim {
                None => true,
                Some(j) => {
                    let (a, b) = (rank(v), rank(&self.voices[j]));
                    a.0 < b.0 || (a.0 == b.0 && (a.1 < b.1 || (a.1 == b.1 && a.2 < b.2)))
                }
            };
            if better {
                victim = Some(i);
            }
        }
        let new_wins = victim.is_some_and(|i| {
            let r = rank(&self.voices[i]);
            let n = (i32::from(cmd.params.priority), loud);
            // Equal rank: the new sound is the newest, so the oldest (the victim) goes.
            n.0 > r.0 || (n.0 == r.0 && n.1 >= r.1)
        });
        match (victim, new_wins) {
            (Some(i), true) => {
                self.shared.stolen.fetch_add(1, Relaxed);
                self.voices[i].stopping = true; // fades out, then the pending sound takes the slot
                self.voices[i].pending = Some(cmd);
                self.publish_ids();
            }
            _ => {
                self.shared.rejected_lowest.fetch_add(1, Relaxed);
                self.retire_src(cmd.src);
            }
        }
    }

    fn init_voice(&mut self, i: usize, cmd: PlayCmd) {
        self.next_age += 1;
        let v = &mut self.voices[i];
        *v = Voice::empty();
        v.active = true;
        v.id = cmd.id;
        v.age = self.next_age;
        v.src = cmd.src;
        v.p = cmd.params;
        v.lp_a = 1.0;
        self.shared.started.fetch_add(1, Relaxed);
    }

    fn publish_ids(&self) {
        let mut active = 0;
        for (i, v) in self.voices.iter().enumerate() {
            self.shared.active_ids[i].store(if v.active { v.id } else { 0 }, Relaxed);
            self.shared.pending_ids[i].store(v.pending.as_ref().map_or(0, |p| p.id), Relaxed);
            active += u64::from(v.active);
        }
        self.shared.active_voices.store(active, Relaxed);
    }

    // -------------------------------------------------------------- mixing

    fn targets(&self, v: &Voice) -> (f32, f32, f32) {
        let stereo = matches!(&v.src, Src::Mem(s) if s.channels == 2) || matches!(&v.src, Src::Stream(_));
        let bus = self.bus_tgt[v.p.bus as usize];
        let (mut base, mut pan) = (v.p.volume.max(0.0), v.p.pan);
        if let Some(s) = v.p.spatial {
            let rel = sub(s.position.to_array(), self.listener.pos);
            let d = dot(rel, rel).sqrt();
            base *= distance_gain(d, s.min_distance, s.max_distance);
            if d > 1e-4 {
                pan = dot(rel, self.listener.right) / d;
            }
        }
        let (l, r) = if stereo { (1.0, 1.0) } else { pan_gains(pan) };
        (base * l, base * r, base * bus)
    }

    fn mix_voice(&mut self, vi: usize) {
        if self.voices[vi].dirty {
            let (tl, tr, loud) = self.targets(&self.voices[vi]);
            let a = 1.0
                - (-std::f32::consts::TAU * 20_000.0 * 0.025f32.powf(self.voices[vi].p.occlusion.clamp(0.0, 1.0))
                    / self.rate)
                    .exp();
            let v = &mut self.voices[vi];
            (v.tl, v.tr, v.loud, v.dirty) = (tl, tr, loud, false);
            v.lp_target = if v.p.occlusion <= 0.0 { 1.0 } else { a.min(1.0) };
        }
        let rate = self.rate;
        let mut underruns = 0;
        let v = &mut self.voices[vi];
        if v.stopping {
            (v.tl, v.tr) = (0.0, 0.0);
        }
        let step = BLOCK as f32 / VOICE_RAMP;
        let (gl0, gr0) = (v.gl, v.gr);
        let (gl1, gr1) = (approach(gl0, v.tl, step), approach(gr0, v.tr, step));
        let (dgl, dgr) = ((gl1 - gl0) / BLOCK as f32, (gr1 - gr0) / BLOCK as f32);
        v.gl = gl1;
        v.gr = gr1;
        v.lp_a = approach(v.lp_a, v.lp_target, 0.1);
        let out = &mut self.bus_buf[v.p.bus as usize];
        let mut finished = false;
        let (mut gl, mut gr) = (gl0, gr0);
        let lp_on = v.lp_a < 0.9999;
        let a = v.lp_a;

        match &mut v.src {
            Src::None => finished = true,
            Src::Mem(sound) => {
                let inc = (f64::from(v.p.pitch.clamp(0.05, 8.0)) * f64::from(sound.rate) / f64::from(rate) * ONE as f64)
                    as u64;
                let lp = LowPass { on: lp_on, a, state: &mut v.lp };
                finished = mix_memory(sound, v.p.looping, &mut v.pos, inc, lp, out, [gl0, gr0, dgl, dgr]);
            }
            Src::Stream(sv) => {
                // Read the end-of-stream flag first: if it was already set, everything is in the ring.
                let eof = sv.shared.eof.load(std::sync::atomic::Ordering::Acquire);
                let mut tmp = [0.0f32; BLOCK * 2];
                let got = sv.ring.pop_slice(&mut tmp) / 2;
                if got < BLOCK {
                    if eof {
                        finished = true;
                    } else {
                        underruns += 1; // the loader fell behind: the rest of the block is silence
                    }
                }
                for (o, s) in out.chunks_exact_mut(2).zip(tmp.chunks_exact(2)).take(got) {
                    let (mut l, mut r) = (s[0], s[1]);
                    if lp_on {
                        v.lp[0] += a * (l - v.lp[0]);
                        v.lp[1] += a * (r - v.lp[1]);
                        (l, r) = (v.lp[0], v.lp[1]);
                    }
                    o[0] += l * gl;
                    o[1] += r * gr;
                    gl += dgl;
                    gr += dgr;
                }
            }
        }
        if underruns > 0 {
            self.shared.stream_underruns.fetch_add(underruns, Relaxed);
        }
        let v = &mut self.voices[vi];
        if v.stopping && v.gl == 0.0 && v.gr == 0.0 {
            finished = true;
        }
        if finished {
            self.finish_voice(vi);
        }
    }

    fn finish_voice(&mut self, vi: usize) {
        let src = std::mem::replace(&mut self.voices[vi].src, Src::None);
        self.retire_src(src);
        let pending = self.voices[vi].pending.take();
        self.voices[vi].active = false;
        if let Some(p) = pending {
            self.init_voice(vi, p);
        }
        self.publish_ids();
    }
}
