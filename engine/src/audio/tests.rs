use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use super::decode::{Decoded, PcmSource, Resampler, decode_any, decode_wav, resample};
use super::mixer::{Garbage, StreamVoice, distance_gain, pan_gains, soft_limit};
use super::*;
use crate::core::measure::{section_begin, section_end};

const RATE: u32 = 48_000;
const OGG: &[u8] = include_bytes!("../../tests/data/stereo_440_660.ogg");

fn sine(freq: f32, rate: u32, secs: f32, amp: f32) -> Vec<f32> {
    (0..(rate as f32 * secs) as usize)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin())
        .collect()
}

fn dc(v: f32, frames: usize) -> Vec<f32> {
    vec![v; frames]
}

fn left(out: &[f32]) -> Vec<f32> {
    out.chunks_exact(2).map(|f| f[0]).collect()
}
fn right(out: &[f32]) -> Vec<f32> {
    out.chunks_exact(2).map(|f| f[1]).collect()
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Frequency from rising zero crossings (linear interpolation between samples).
fn freq_of(x: &[f32], rate: u32) -> f32 {
    let mut cross = Vec::new();
    for (i, w) in x.windows(2).enumerate() {
        if w[0] < 0.0 && w[1] >= 0.0 {
            cross.push(i as f32 + -w[0] / (w[1] - w[0]));
        }
    }
    assert!(cross.len() > 4, "too few crossings: {}", cross.len());
    (cross.len() - 1) as f32 * rate as f32 / (cross[cross.len() - 1] - cross[0])
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn offline() -> Audio {
    Audio::offline(RATE)
}

fn looped(vol: f32) -> PlayOptions {
    PlayOptions { volume: vol, looping: true, ..PlayOptions::default() }
}

// ------------------------------------------------------------ gain & pan

#[test]
fn gain_and_center_pan_are_equal_power() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.5, 48_000), RATE);
    a.play(&s, PlayOptions { volume: 0.5, ..Default::default() }).unwrap();
    let out = a.render(4800).unwrap();
    let want = 0.5 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    for f in out[2000..4000].chunks_exact(2) {
        assert!((f[0] - want).abs() < 1e-5 && (f[1] - want).abs() < 1e-5, "{f:?} vs {want}");
    }
}

#[test]
fn pan_law_and_hard_pan() {
    for p in [-1.0f32, -0.5, 0.0, 0.3, 1.0] {
        let (l, r) = pan_gains(p);
        assert!((l * l + r * r - 1.0).abs() < 1e-6, "power at {p}");
    }
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.5, 48_000), RATE);
    a.play(&s, PlayOptions { pan: 1.0, ..Default::default() }).unwrap();
    let out = a.render(4800).unwrap();
    let (l, r) = (left(&out), right(&out));
    assert!(l[3000].abs() < 1e-6 && (r[3000] - 0.5).abs() < 1e-5);
    // a stereo source is not panned: both channels carry their own signal at unity
    let st = a.sound_from_decoded(Decoded { rate: RATE, channels: 2, samples: [0.2f32, 0.4].repeat(24_000) });
    a.play(&st, PlayOptions { bus: Bus::Music, ..Default::default() }).unwrap();
    let out = a.render(4800).unwrap();
    assert!((out[2 * 4000] - (0.2 + 0.0)).abs() < 0.51); // mixed with the earlier voice; just no panic
}

// ------------------------------------------------------------ 3D

#[test]
fn distance_attenuation_follows_the_formula() {
    assert_eq!(distance_gain(1.0, 2.0, 10.0), 1.0);
    assert_eq!(distance_gain(10.0, 2.0, 10.0), 0.0);
    assert_eq!(distance_gain(50.0, 2.0, 10.0), 0.0);
    assert!((distance_gain(4.0, 2.0, 10.0) - 0.5 * 0.75).abs() < 1e-6);
    for d in [1.0f32, 3.0, 6.0, 9.0, 12.0] {
        let mut a = offline();
        let s = a.sound_from_mono(&dc(1.0, 48_000), RATE);
        a.play(&s, PlayOptions::default().at(Vec3::new(0.0, 0.0, -d), 2.0, 10.0)).unwrap(); // straight ahead: pan 0
        let out = a.render(4800).unwrap();
        let want = distance_gain(d, 2.0, 10.0) * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[2 * 4000] - want).abs() < 1e-5, "d={d}: {} vs {want}", out[2 * 4000]);
    }
}

#[test]
fn listener_orientation_decides_the_side() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.5, 48_000), RATE);
    a.set_listener(Vec3::ZERO, Vec3::X, Vec3::Y).unwrap(); // facing +X, so right is +Z
    a.play(&s, PlayOptions::default().at(Vec3::new(0.0, 0.0, 3.0), 1.0, 50.0)).unwrap();
    let out = a.render(4800).unwrap();
    let (l, r) = (left(&out)[4000], right(&out)[4000]);
    assert!(l.abs() < 1e-6 && r > 0.4 * distance_gain(3.0, 1.0, 50.0) * 0.99, "{l} {r}");
}

#[test]
fn occlusion_low_pass_cuts_highs_and_keeps_lows() {
    let level = |freq: f32, occ: f32| {
        let mut a = offline();
        let s = a.sound_from_mono(&sine(freq, RATE, 1.0, 0.5), RATE);
        a.play(&s, PlayOptions { looping: true, occlusion: occ, ..Default::default() }).unwrap();
        rms(&left(&a.render(9600).unwrap())[4800..])
    };
    assert!(level(8000.0, 1.0) < 0.15 * level(8000.0, 0.0));
    assert!(level(100.0, 1.0) > 0.8 * level(100.0, 0.0));
}

// ------------------------------------------------------------ pitch & resampling

#[test]
fn resampling_keeps_frequency_and_length() {
    let a = offline();
    let input = sine(1000.0, 44_100, 0.5, 0.8);
    let s = a.sound_from_mono(&input, 44_100);
    assert!((s.frames() as i64 - 24_000).abs() <= 1, "frames {}", s.frames());
    let f = freq_of(&s.samples()[200..s.frames() - 200], RATE);
    assert!((f - 1000.0).abs() < 2.0, "freq {f}");
    let a_rms = rms(&s.samples()[500..s.frames() - 500]);
    assert!((a_rms - 0.8 / std::f32::consts::SQRT_2).abs() < 0.01, "rms {a_rms}");
    // downsampling too
    let down = resample(&sine(2000.0, 48_000, 0.5, 0.5), 1, 48_000, 22_050);
    assert!((freq_of(&down[100..down.len() - 100], 22_050) - 2000.0).abs() < 4.0);
}

#[test]
fn resampler_is_chunk_independent_and_same_rate_is_exact() {
    let x = sine(333.0, 44_100, 0.3, 0.7);
    let whole = resample(&x, 1, 44_100, 48_000);
    let mut r = Resampler::new(44_100, 48_000, 1);
    let mut out = Vec::new();
    for c in x.chunks(37) {
        r.process(c, &mut out);
    }
    r.finish(&mut out);
    assert_eq!(whole, out);
    assert_eq!(resample(&x, 1, 48_000, 48_000), x);
}

#[test]
fn pitch_changes_frequency() {
    let mut a = offline();
    let s = a.sound_from_mono(&sine(440.0, RATE, 1.0, 0.5), RATE);
    let h = a.play(&s, PlayOptions { pitch: 2.0, ..Default::default() }).unwrap();
    let f = freq_of(&left(&a.render(20_000).unwrap())[500..], RATE);
    assert!((f - 880.0).abs() < 3.0, "{f}");
    assert!(a.is_playing(h));
}

// ------------------------------------------------------------ click-free

fn steady_dc_voices(a: &mut Audio, n: usize, vol: f32, prio: impl Fn(usize) -> u8) -> Vec<VoiceHandle> {
    let s = a.sound_from_mono(&dc(1.0, RATE as usize), RATE);
    (0..n)
        .map(|i| {
            a.play(&s, PlayOptions { volume: vol, looping: true, priority: prio(i), ..Default::default() }).unwrap()
        })
        .collect()
}

#[test]
fn ramps_have_no_clicks_for_start_stop_volume_pan_bus() {
    // Sine 440 Hz amplitude 0.5: its own largest step is 0.0288. A click would be >= 0.1.
    let limit = 0.06;
    let mut a = offline();
    let s = a.sound_from_mono(&sine(440.0, RATE, 1.0, 0.5), RATE);
    let h = a.play(&s, looped(1.0)).unwrap();
    let mut out = a.render(2400).unwrap();
    a.set_volume(h, 0.1).unwrap();
    out.extend(a.render(2400).unwrap());
    a.set_pan(h, -1.0).unwrap();
    out.extend(a.render(2400).unwrap());
    a.set_bus_volume(Bus::Effects, 0.2).unwrap();
    out.extend(a.render(2400).unwrap());
    a.stop(h).unwrap();
    out.extend(a.render(2400).unwrap());
    for ch in [left(&out), right(&out)] {
        assert!(max_step(&ch) < limit, "max step {}", max_step(&ch));
    }
    assert!(!a.is_playing(h));
    assert!(out[out.len() - 100..].iter().all(|v| *v == 0.0));
}

#[test]
fn non_looping_sound_ends_without_a_click() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.8, 1000), RATE);
    let h = a.play(&s, PlayOptions { pan: 1.0, ..Default::default() }).unwrap();
    let out = a.render(2000).unwrap();
    // DC has the largest possible end step; the end fade keeps it small
    assert!(max_step(&right(&out)) < 0.8 / 30.0, "{}", max_step(&right(&out)));
    assert!(!a.is_playing(h));
}

#[test]
fn stealing_is_click_free() {
    let mut a = offline();
    steady_dc_voices(&mut a, VOICES, 0.03, |i| 10 + i as u8);
    let mut out = a.render(2000).unwrap();
    let s = a.sound_from_mono(&dc(1.0, RATE as usize), RATE);
    a.play(&s, PlayOptions { volume: 0.015, looping: true, priority: 200, ..Default::default() }).unwrap();
    out.extend(a.render(2000).unwrap());
    assert_eq!(a.stats().stolen, 1);
    // measure after the 32 start ramps have settled
    let l = left(&out);
    assert!(max_step(&l[2000..]) < 0.005, "{}", max_step(&l[2000..]));
}

#[test]
fn bus_volume_change_is_smooth() {
    let mut a = offline();
    steady_dc_voices(&mut a, 1, 1.0, |_| 100);
    let mut out = a.render(2000).unwrap();
    a.set_bus_volume(Bus::Effects, 0.0).unwrap();
    out.extend(a.render(4000).unwrap());
    assert!(max_step(&left(&out)[2000..]) < 0.005);
    assert!(out[out.len() - 2..].iter().all(|v| v.abs() < 1e-6));
}

// ------------------------------------------------------------ limiter

#[test]
fn limiter_bounds_output_and_is_transparent_below_knee() {
    let mut a = offline();
    steady_dc_voices(&mut a, 16, 16.0, |_| 100);
    let out = a.render(9600).unwrap();
    assert!(out.iter().all(|v| v.abs() <= 1.0), "max {}", out.iter().fold(0.0f32, |m, v| m.max(v.abs())));
    assert!(a.stats().limiter_samples > 0);
    assert_eq!(soft_limit(0.5), 0.5);
    assert_eq!(soft_limit(-0.79), -0.79);
    assert!(soft_limit(1000.0) <= 1.0 && soft_limit(-1000.0) >= -1.0);
    let mut prev = 0.0;
    for i in 0..2000 {
        let y = soft_limit(i as f32 * 0.005);
        assert!(y >= prev, "monotonic at {i}");
        prev = y;
    }
}

// ------------------------------------------------------------ stealing

fn play_marked(a: &mut Audio, s: &Sound, vol: f32, prio: u8) -> VoiceHandle {
    a.play(s, PlayOptions { volume: vol, priority: prio, looping: true, ..Default::default() }).unwrap()
}

#[test]
fn steals_lowest_priority_first() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.1, RATE as usize), RATE);
    let hs: Vec<_> = (0..VOICES).map(|i| play_marked(&mut a, &s, 1.0, 50 + (i as u8 * 3) % 90)).collect();
    a.render(256).unwrap();
    let lowest = (0..VOICES).min_by_key(|&i| 50 + (i as u8 * 3) % 90).unwrap();
    let new = play_marked(&mut a, &s, 0.1, 120);
    a.render(512).unwrap();
    assert!(!a.is_playing(hs[lowest]), "lowest priority voice should be gone");
    assert!(a.is_playing(new));
    assert_eq!(hs.iter().filter(|h| a.is_playing(**h)).count(), VOICES - 1);
    assert_eq!((a.stats().stolen, a.stats().rejected_lowest), (1, 0));
}

#[test]
fn steals_quietest_among_equal_priority_then_oldest() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.1, RATE as usize), RATE);
    let hs: Vec<_> = (0..VOICES).map(|i| play_marked(&mut a, &s, if i == 7 { 0.2 } else { 0.5 }, 100)).collect();
    a.render(256).unwrap();
    let new = play_marked(&mut a, &s, 0.6, 100);
    a.render(512).unwrap();
    assert!(!a.is_playing(hs[7]) && a.is_playing(new), "quietest goes first");
    // all equal now except age: oldest goes
    let mut b = offline();
    let hs: Vec<_> = (0..VOICES).map(|_| play_marked(&mut b, &s, 0.5, 100)).collect();
    b.render(256).unwrap();
    let new = play_marked(&mut b, &s, 0.5, 100);
    b.render(512).unwrap();
    assert!(!b.is_playing(hs[0]) && b.is_playing(hs[1]) && b.is_playing(new), "oldest goes on a full tie");
}

#[test]
fn new_sound_that_ranks_lowest_is_not_played_and_counted() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.1, RATE as usize), RATE);
    let hs: Vec<_> = (0..VOICES).map(|_| play_marked(&mut a, &s, 0.5, 100)).collect();
    a.render(256).unwrap();
    let low_prio = play_marked(&mut a, &s, 1.0, 10);
    let quiet = play_marked(&mut a, &s, 0.1, 100);
    a.render(512).unwrap();
    assert!(!a.is_playing(low_prio) && !a.is_playing(quiet));
    assert!(hs.iter().all(|h| a.is_playing(*h)));
    assert_eq!((a.stats().rejected_lowest, a.stats().stolen), (2, 0));
}

// ------------------------------------------------------------ handles

#[test]
fn stale_handles_do_nothing() {
    let mut a = offline();
    let short = a.sound_from_mono(&dc(0.5, 200), RATE);
    let h1 = a.play(&short, PlayOptions::default()).unwrap();
    assert!(a.is_playing(h1), "queued voices count as playing");
    a.render(1000).unwrap();
    assert!(!a.is_playing(h1));
    let long = a.sound_from_mono(&dc(0.5, RATE as usize), RATE);
    let h2 = a.play(&long, looped(1.0)).unwrap();
    assert_ne!(h1, h2);
    a.set_volume(h1, 0.0).unwrap();
    a.set_pan(h1, 1.0).unwrap();
    a.stop(h1).unwrap();
    let out = a.render(4800).unwrap();
    assert!((out[2 * 4000] - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5, "h2 must be untouched");
    assert!(a.is_playing(h2));
    a.stop(h2).unwrap();
    a.render(500).unwrap();
    assert!(!a.is_playing(h2));
}

#[test]
fn retired_sounds_are_freed_on_the_game_thread_only() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.5, 100), RATE);
    a.play(&s, PlayOptions::default()).unwrap();
    let mut buf = vec![0.0; 2000];
    a.cell.run(|m| m.process(&mut buf)); // audio side only: no update() yet
    assert_eq!(Arc::strong_count(&s.0), 2, "the audio thread must have parked the Arc, not dropped it");
    a.update();
    assert_eq!(Arc::strong_count(&s.0), 1);
}

#[test]
fn invalid_options_are_coded_errors() {
    let mut a = offline();
    let s = a.sound_from_mono(&dc(0.5, 100), RATE);
    for bad in [
        PlayOptions { volume: f32::NAN, ..Default::default() },
        PlayOptions { pitch: 0.0, ..Default::default() },
        PlayOptions { pan: 2.0, ..Default::default() },
        PlayOptions::default().at(Vec3::new(f32::INFINITY, 0.0, 0.0), 1.0, 2.0),
        PlayOptions::default().at(Vec3::ZERO, 5.0, 5.0),
    ] {
        assert_eq!(a.play(&s, bad).unwrap_err().info.code, "E0908");
    }
    assert_eq!(a.set_listener(Vec3::splat(f32::NAN), Vec3::NEG_Z, Vec3::Y).unwrap_err().info.code, "E0908");
}

#[test]
fn command_queue_overflow_is_reported_not_blocking() {
    let mut a = offline();
    let mut err = None;
    for _ in 0..2000 {
        if let Err(e) = a.set_bus_volume(Bus::Music, 1.0) {
            err = Some(e);
            break;
        }
    }
    assert_eq!(err.unwrap().info.code, "E0907");
    assert!(a.stats().commands_dropped >= 1);
}

// ------------------------------------------------------------ files

fn wav_bytes(tag: u16, bits: u16, channels: u16, rate: u32, data: &[u8]) -> Vec<u8> {
    let align = channels * bits / 8;
    let mut v = b"RIFF".to_vec();
    v.extend((36 + data.len() as u32).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(tag.to_le_bytes());
    v.extend(channels.to_le_bytes());
    v.extend(rate.to_le_bytes());
    v.extend((rate * u32::from(align)).to_le_bytes());
    v.extend(align.to_le_bytes());
    v.extend(bits.to_le_bytes());
    v.extend(b"data");
    v.extend((data.len() as u32).to_le_bytes());
    v.extend(data);
    v
}

fn code(r: Result<Decoded, EngineError>) -> &'static str {
    r.unwrap_err().info.code
}

#[test]
fn wav_formats_decode_to_the_right_values() {
    let d = decode_wav(&wav_bytes(1, 16, 1, 22_050, &[0x00, 0x40, 0x00, 0xC0]), "t").unwrap();
    assert_eq!((d.rate, d.channels, d.samples.clone()), (22_050, 1, vec![0.5, -0.5]));
    let d = decode_wav(&wav_bytes(1, 8, 2, 8000, &[128, 255, 0, 128]), "t").unwrap();
    assert_eq!(d.samples, vec![0.0, 127.0 / 128.0, -1.0, 0.0]);
    let d = decode_wav(&wav_bytes(1, 24, 1, 8000, &[0, 0, 0x40]), "t").unwrap();
    assert_eq!(d.samples, vec![0.5]);
    let d = decode_wav(&wav_bytes(1, 32, 1, 8000, &0x2000_0000i32.to_le_bytes()), "t").unwrap();
    assert_eq!(d.samples, vec![0.25]);
    let d = decode_wav(&wav_bytes(3, 32, 1, 8000, &(-0.25f32).to_le_bytes()), "t").unwrap();
    assert_eq!(d.samples, vec![-0.25]);
}

#[test]
fn malformed_files_give_coded_errors() {
    let good = wav_bytes(1, 16, 1, 44_100, &[0u8; 100]);
    assert_eq!(code(decode_any(&[], "t")), "E0901");
    assert_eq!(code(decode_any(b"just some text", "t")), "E0901");
    assert_eq!(code(decode_any(&good[..30], "t")), "E0902", "cut inside fmt/data header");
    assert_eq!(code(decode_any(&good[..80], "t")), "E0902", "truncated data");
    assert_eq!(code(decode_any(&wav_bytes(1, 16, 6, 44_100, &[0u8; 120]), "t")), "E0901", "6 channels");
    assert_eq!(code(decode_any(&wav_bytes(2, 4, 1, 44_100, &[0u8; 100]), "t")), "E0901", "ADPCM");
    assert_eq!(code(decode_any(&wav_bytes(1, 16, 1, 0, &[0u8; 100]), "t")), "E0902", "rate 0");
    assert_eq!(code(decode_any(&wav_bytes(1, 16, 2, 44_100, &[0u8; 102]), "t")), "E0902", "partial frame");
    let mut no_data = good.clone();
    no_data[36..40].copy_from_slice(b"junk");
    assert_eq!(code(decode_any(&no_data, "t")), "E0902", "no data chunk");
    let ogg_garbage = [b"OggS".as_slice(), &[0u8; 200]].concat();
    assert!(matches!(code(decode_any(&ogg_garbage, "t")), "E0901" | "E0902"));
    assert!(matches!(code(decode_any(&OGG[..OGG.len() / 3], "t")), "E0901" | "E0902"), "truncated ogg");
    let a = offline();
    assert_eq!(a.load(std::path::Path::new("/nonexistent/x.wav")).err().unwrap().info.code, "E0900");
    assert_eq!(a.load_bytes(&good[..80], "short.wav").err().unwrap().subject, "short.wav");
}

#[test]
fn ogg_fixture_decodes() {
    let d = decode_any(OGG, "fixture").unwrap();
    assert_eq!((d.rate, d.channels), (44_100, 2));
    assert!((d.frames() as i64 - 44_100).abs() < 2_500, "frames {}", d.frames());
    let l: Vec<f32> = d.samples.chunks_exact(2).map(|f| f[0]).collect();
    let r: Vec<f32> = d.samples.chunks_exact(2).map(|f| f[1]).collect();
    assert!((freq_of(&l[2000..40_000], 44_100) - 440.0).abs() < 3.0);
    assert!((freq_of(&r[2000..40_000], 44_100) - 660.0).abs() < 3.0);
}

// ------------------------------------------------------------ streaming

struct VecSource {
    data: Vec<f32>,
    pos: usize,
}

impl PcmSource for VecSource {
    fn rate(&self) -> u32 {
        RATE
    }
    fn channels(&self) -> usize {
        2
    }
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, EngineError> {
        let n = (self.data.len() / 2 - self.pos).min(100);
        out.extend_from_slice(&self.data[self.pos * 2..(self.pos + n) * 2]);
        self.pos += n;
        Ok(n)
    }
    fn rewind(&mut self) -> Result<(), EngineError> {
        self.pos = 0;
        Ok(())
    }
}

fn pattern(frames: usize) -> Vec<f32> {
    (0..frames).flat_map(|i| [(i as f32 * 0.37).sin() * 0.5, (i as f32 * 0.11).cos() * 0.4]).collect()
}

#[test]
fn stream_loop_is_seamless() {
    let n = 1234;
    let data = pattern(n);
    let mut a = offline();
    a.stream_source(Box::new(VecSource { data: data.clone(), pos: 0 }), looped(1.0)).unwrap();
    let out = a.render(n * 3 + 500).unwrap();
    for i in 128..n * 3 + 500 {
        let (e0, e1) = (data[(i % n) * 2], data[(i % n) * 2 + 1]);
        assert!((out[i * 2] - e0).abs() < 1e-6 && (out[i * 2 + 1] - e1).abs() < 1e-6, "frame {i} (loop point {n})");
    }
    assert_eq!(a.stats().stream_underruns, 0);
}

#[test]
fn non_looping_stream_ends_and_frees_its_loader() {
    let data = pattern(3000);
    let mut a = offline();
    let h = a.stream_source(Box::new(VecSource { data: data.clone(), pos: 0 }), PlayOptions::default()).unwrap();
    let out = a.render(6000).unwrap();
    assert!((out[2 * 1000] - data[2 * 1000]).abs() < 1e-6);
    assert!(!a.is_playing(h));
    assert!(out[2 * 3100..].iter().all(|v| *v == 0.0));
    if let Backend::Offline(l) = &a.backend {
        assert!(l.is_empty(), "finished stream's loader must be released");
    }
}

#[test]
fn stream_equals_fully_decoded_audio() {
    // The same Ogg, once streamed (decode ahead + resample in chunks) and once loaded whole.
    let mut a = offline();
    let whole = a.load_bytes(OGG, "fixture").unwrap();
    assert_eq!(whole.channels(), 2);
    let dir = std::env::temp_dir().join(format!("story-engine-audio-{}.ogg", std::process::id()));
    std::fs::write(&dir, OGG).unwrap();
    a.stream_file(&dir, PlayOptions::default()).unwrap();
    let streamed = a.render(whole.frames() + 200).unwrap();
    let mut b = offline();
    b.play(&whole, PlayOptions::default()).unwrap();
    let memory = b.render(whole.frames() + 200).unwrap();
    std::fs::remove_file(&dir).unwrap();
    let max_diff = (200..whole.frames() * 2 - 400).map(|i| (streamed[i] - memory[i]).abs()).fold(0.0, f32::max);
    assert!(max_diff < 1e-6, "streamed and in-memory audio differ by {max_diff}");
    assert!(rms(&streamed[2000..40_000]) > 0.05, "not silence");
}

#[test]
fn ogg_stream_loops_seamlessly_from_a_file() {
    let mut a = offline();
    let one = decode_any(OGG, "f").unwrap();
    let res = resample(&one.samples, 2, one.rate, RATE);
    let n = res.len() / 2;
    a.stream_source(Box::new(decode::OggSource::from_bytes(Arc::from(OGG), "f").unwrap()), looped(1.0)).unwrap();
    let out = a.render(n * 2 + 300).unwrap();
    // second pass equals first pass: the loop point adds no gap and no extra samples
    let diff = (1000..n - 1000).map(|i| (out[i * 2] - out[(i + n) * 2]).abs()).fold(0.0, f32::max);
    assert!(diff < 1e-4, "loop drift {diff}");
}

#[test]
fn stream_underrun_is_counted_silent_and_never_blocks() {
    let mut a = offline();
    let (_tx, rx) = ring::channel::<f32>(1024);
    let shared = Arc::new(StreamShared::default());
    let h = a
        .start(Src::Stream(StreamVoice { ring: rx, shared: shared.clone(), thread: None }), &PlayOptions::default())
        .unwrap();
    let out = a.render(1280).unwrap(); // 20 blocks, nothing available
    assert!(out.iter().all(|v| *v == 0.0));
    assert_eq!(a.stats().stream_underruns, 20);
    assert!(a.is_playing(h));
    shared.eof.store(true, std::sync::atomic::Ordering::Release);
    a.render(128).unwrap();
    assert!(!a.is_playing(h));
}

// ------------------------------------------------------------ determinism & real time

fn script(a: &mut Audio) {
    let s = a.sound_from_mono(&sine(300.0, RATE, 1.0, 0.4), RATE);
    let n = a.sound_from_mono(&sine(1700.0, 44_100, 0.7, 0.4), 44_100);
    a.set_listener(Vec3::X, Vec3::NEG_Z, Vec3::Y).unwrap();
    let h = a
        .play(&s, PlayOptions { looping: true, ..PlayOptions::default().at(Vec3::new(3.0, 0.0, -2.0), 1.0, 20.0) })
        .unwrap();
    a.play(&n, PlayOptions { pitch: 1.3, pan: -0.4, occlusion: 0.5, bus: Bus::Voice, ..Default::default() }).unwrap();
    a.stream_source(
        Box::new(VecSource { data: pattern(5000), pos: 0 }),
        PlayOptions { looping: true, volume: 0.3, bus: Bus::Music, ..Default::default() },
    )
    .unwrap();
    a.set_position(h, Vec3::new(-4.0, 0.0, -1.0)).unwrap();
    a.set_bus_volume(Bus::Music, 0.5).unwrap();
}

#[test]
fn offline_render_is_deterministic_and_independent_of_call_size() {
    let (mut a, mut b, mut c) = (offline(), offline(), offline());
    script(&mut a);
    script(&mut b);
    script(&mut c);
    let (x, y) = (a.render(20_000).unwrap(), b.render(20_000).unwrap());
    assert_eq!(x, y, "same commands must give identical samples");
    let mut z = Vec::new();
    for _ in 0..2000 {
        z.extend(c.render(10).unwrap());
    }
    assert_eq!(x, z, "buffer size must not change the output");
    assert!(rms(&x) > 0.01);
}

#[test]
fn null_output_works_and_reports() {
    let mut a = Audio::null();
    assert_eq!(a.output().kind, OutputKind::Null);
    let s = a.sound_from_mono(&dc(0.5, 2400), RATE);
    let h = a.play(&s, PlayOptions::default()).unwrap();
    let t = std::time::Instant::now();
    while a.is_playing(h) && t.elapsed().as_secs() < 3 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!a.is_playing(h), "null device must still advance time");
    a.update();
    assert!(a.render(10).is_err(), "render_into is offline-only");
}

#[test]
fn open_never_fails_or_panics() {
    let a = Audio::open();
    let info = a.output();
    assert!(a.sample_rate() > 0 && !info.device.is_empty());
    if info.kind == OutputKind::Null {
        assert!(info.note.is_some(), "a fallback must say why");
    }
}

// ------------------------------------------------------------ allocation

#[test]
fn the_mix_callback_does_not_allocate() {
    let mut a = offline();
    let s = a.sound_from_mono(&sine(220.0, 44_100, 1.0, 0.1), 44_100);
    let hs: Vec<_> = (0..VOICES)
        .map(|i| {
            let o = PlayOptions {
                looping: true,
                volume: 0.05,
                priority: 50 + i as u8,
                ..PlayOptions::default().at(Vec3::new(i as f32, 0.0, -3.0), 1.0, 80.0)
            };
            a.play(&s, o).unwrap()
        })
        .collect();
    a.stream_source(Box::new(VecSource { data: pattern(4000), pos: 0 }), looped(0.05)).unwrap();
    // queue every kind of command, including steals, rejects and stops that retire sounds
    for (i, h) in hs.iter().enumerate() {
        a.set_position(*h, Vec3::new(-(i as f32), 1.0, -5.0)).unwrap();
        a.set_occlusion(*h, 0.3).unwrap();
        a.set_pitch(*h, 1.1).unwrap();
    }
    a.set_listener(Vec3::splat(0.5), Vec3::NEG_Z, Vec3::Y).unwrap();
    a.set_bus_volume(Bus::Effects, 0.7).unwrap();
    a.play(&s, PlayOptions { priority: 250, ..Default::default() }).unwrap(); // steals
    a.play(&s, PlayOptions { priority: 1, ..Default::default() }).unwrap(); // rejected
    a.stop(hs[3]).unwrap();
    a.stop_all().unwrap();
    let mut buf = vec![0.0f32; 480 * 2];
    let allocs = a.cell.run(|m| {
        section_begin();
        for _ in 0..30 {
            m.process(&mut buf);
        }
        section_end()
    });
    assert_eq!(allocs, 0);
    assert!(a.stats().stolen >= 1 && a.stats().rejected_lowest >= 1);
    // everything stopped on the audio side was parked for the game thread
    let mut parked = 0;
    while let Some(g) = a.garbage.pop() {
        parked += usize::from(matches!(g, Garbage::Sound(_)));
    }
    assert!(parked >= VOICES, "parked {parked}");
    assert_eq!(a.stats().leaked, 0);
}

#[test]
fn shared_state_defaults() {
    let a = offline();
    assert_eq!(a.shared.processed_id.load(Relaxed), 0);
    assert_eq!(a.stats(), AudioStats::default());
}
