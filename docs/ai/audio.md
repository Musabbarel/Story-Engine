# Audio

`engine/src/audio/`. A 32-voice stereo mixer with 5 buses, 3D pan and distance, streaming, and an offline
renderer. Own mixing, decoding glue and resampling; `cpal` only opens the device, `symphonia` (Ogg Vorbis
only) decodes Vorbis. WAV is parsed by our own code. No HRTF, no reverb.

## Threads and rules

- Game thread owns `Audio`. It sends commands through a lock-free single-producer single-consumer ring
  (1024 commands). If the ring is full a call returns `E0907` and `stats().commands_dropped` counts it.
- The audio thread (cpal callback, or the null driver) only runs `Mixer::process`. It never locks, allocates,
  reads files or blocks. This is tested with the counting allocator (steals, rejects, stops included).
- Sounds and stream rings the audio thread is done with are handed back through a garbage ring and
  dropped by `Audio::update()` on the game thread. Call `update()` once per frame.
- Stream loader threads decode ahead. An empty ring plays silence and counts an underrun; it never waits.
- Commands take effect at the next 64-frame block (about 1.3 ms). All gain, pan, volume, stop and steal
  changes ramp over 64 frames, so there are no clicks. Non-looping sounds fade over their last 32 frames.

## API

```rust
Audio::open() -> Audio                 // default device; never fails: falls back to null and says why
Audio::null() -> Audio                 // real-time clock, audio discarded
Audio::offline(sample_rate: u32) -> Audio   // no device, no clock; you call render_into
audio.output() -> &OutputInfo          // { kind: Device|Null|Offline, device, sample_rate, note: Option<String> }
audio.sample_rate() -> u32

audio.load(&Path) / audio.load_bytes(&[u8], origin) -> Result<Sound, EngineError>   // WAV or Ogg by content
audio.sound_from_mono(&[f32], rate) -> Sound                                        // generated sounds
Sound: frames(), channels(), sample_rate(), duration_seconds(), samples()           // Clone, cheap

audio.play(&Sound, PlayOptions) -> Result<VoiceHandle, EngineError>
audio.stream_file(&Path, PlayOptions) -> Result<VoiceHandle, EngineError>           // Ogg Vorbis
audio.stream_source(Box<dyn PcmSource>, PlayOptions) -> Result<VoiceHandle, EngineError>
audio.stop(h) / stop_all() / set_volume(h, v) / set_pitch(h, p) / set_pan(h, p)
audio.set_position(h, Vec3) / set_occlusion(h, 0..1)
audio.set_bus_volume(Bus, v) / set_listener(position, forward, up)
audio.is_playing(h) -> bool            // queued, playing or fading; false when ended, rejected or stale
audio.stats() -> AudioStats
audio.update()                         // once per frame
audio.render_into(&mut [f32]) / audio.render(frames) -> Vec<f32>   // offline only, interleaved stereo

PlayOptions { volume: 1.0, pitch: 1.0, looping: false, priority: 100, bus: Bus::Effects,
              pan: 0.0, spatial: None, occlusion: 0.0 }      // Default; .at(position, min_dist, max_dist)
enum Bus { Master, Music, Voice, Effects, Ambience }
```

`VoiceHandle` is a never-reused id. A stale handle is simply "not playing"; commands for it are ignored and
cannot touch a newer voice. `is_playing` is true while the play command is still queued.

Ranges (else `E0908`): volume 0..16, pitch 0.05..8, pan -1..1, occlusion 0..1, finite positions,
`0 <= min_distance < max_distance`. Bus volume 0..4.

## Voices and stealing

32 voices in a fixed array. When all are busy, a new sound competes with the existing ones:
lowest `priority` goes first, then the quietest (volume x distance gain x bus volume), then the oldest.
If the new sound would be the one to go, it is not played and `stats().rejected_lowest` counts it.
A stolen voice fades out (64 frames) and the new sound then takes its slot; `stats().stolen` counts it.
Voices that are already fading out are the cheapest victims.

## 3D

- Gain by distance `d`: 1 for `d <= min`; `min/d * (1 - (d-min)/(max-min))` between; exactly 0 from `max`.
- Pan is equal-power: `left = cos(t)`, `right = sin(t)`, `t = (pan+1) * pi/4`, so `left^2 + right^2 = 1`.
  A centered mono sound is 0.7071 per channel. Pan comes from the listener: right = forward x up.
  Default listener: origin, forward -Z, up +Y (so +X is right).
- Stereo sounds and streams are not panned (unity per channel); distance gain still applies. Use mono for 3D.
- `occlusion` 0..1 is a per-voice one-pole low-pass from 20 kHz down to about 500 Hz. The game decides the
  value (its own ray test); the engine only filters. 0 is an exact bypass.

## Mixing and limiting

Voices -> 5 buses (smooth, about 20 ms volume changes) -> master gain -> soft limiter. Below 0.8 the limiter
is the identity; above, a tanh curve keeps `|sample| <= 1.0`. `stats().limiter_samples` counts samples that
reached the knee; a non-zero value means the mix is too hot.

## Loading, resampling, streaming

- `load`/`load_bytes` decode whole files into memory and resample to the output rate with a 32-tap
  windowed-sinc resampler (DC gain 1). WAV: PCM 8/16/24/32-bit and float32, mono or stereo. Ogg Vorbis: mono or
  stereo. Larger than 16 Mi samples (64 MB): `E0903`, stream it instead.
- Use `stream_file` for music and speech. The loader resamples to the output rate and pre-fills the ring
  (about 0.7 s) before the call returns. Looping rewinds the decoder without flushing the resampler, so the
  loop point has no gap. Streams ignore `pitch`. Streamed audio equals fully decoded audio (tested to 1e-6).
- A custom source implements `PcmSource` (`rate`, `channels`, `read`, `rewind`).

## Offline render (testing without ears)

`Audio::offline(48_000)` runs the same mixer on your thread. Output is deterministic for the same commands
and the same render calls (buffer size does not matter). Streams are pre-filled before every render call,
so thread timing never changes the result. Typical checks: peak per channel for pan, RMS for gain,
zero crossings for frequency, largest sample-to-sample step for clicks (the tests do exactly this).

## No device / device loss

`Audio::open()` never panics. No device or an unsupported sample format gives the null output and
`output().note` holds the `E0904` report. If the device disappears while running, `update()` switches to
the null output and `note` holds `E0905`; voices keep their state.

## Errors (E0900-E0908)

| Code | Name | Cause |
|---|---|---|
| E0900 | audio_file_unreadable | file cannot be opened |
| E0901 | audio_format_unsupported | not WAV/Ogg, unsupported encoding, or more than 2 channels |
| E0902 | audio_file_malformed | truncated data, bad header, undecodable packets (never skipped silently) |
| E0903 | audio_sound_too_large | decodes to more than 64 MB; stream it |
| E0904 | audio_device_unavailable | no usable output device; running on null output |
| E0905 | audio_device_lost | device vanished; switched to null output |
| E0906 | audio_stream_failed | stream could not start or its decoder failed |
| E0907 | audio_queue_full | command ring to the audio thread is full |
| E0908 | audio_invalid_argument | non-finite or out-of-range option |

`story-engine explain E0902` prints cause and fix.

## Cost (release, `cargo run --release -p story-engine --example audio_bench`)

32 looping 3D voices, 10 ms buffers, one thread, i7-1165G7. Measured while other builds kept the machine at
load average about 15, so `p99` and `max` include being preempted; `CPU time` comes from the scheduler and
ignores that.

```
32 looping 3D voices, 480 frames (10 ms) per buffer, 5000 buffers, single thread
pitch 1.0 (no interpolation)       CPU time (scheduler run time, ignores preemption): mean   57.8 us (0.578% of 10 ms)
pitch 1.0 (no interpolation)       mean    79.9 us (0.799% of 10 ms)  p50    56.1 us (0.561%)  p99   358.8 us (3.588%)  max 12264.1 us
pitch 1.01 (interpolation)         CPU time (scheduler run time, ignores preemption): mean  173.8 us (1.738% of 10 ms)
pitch 1.01 (interpolation)         mean   236.1 us (2.361% of 10 ms)  p50   172.0 us (1.720%)  p99  1863.7 us (18.637%)  max 10862.5 us
pitch 1.01 + occlusion low-pass    CPU time (scheduler run time, ignores preemption): mean  272.4 us (2.724% of 10 ms)
pitch 1.01 + occlusion low-pass    mean   330.1 us (3.301% of 10 ms)  p50   271.9 us (2.719%)  p99  1930.8 us (19.308%)  max 5448.6 us
```

Goal was under 2 percent of one core. Met for the common case (pitch 1, no filter) and for pitch-shifted
voices by CPU time; not met when all 32 voices also use the occlusion low-pass (about 2.7 percent).

## Example (compiled: `cargo run -p story-engine --example audio`)

```rust
//! Audio example: offline render of a 3D sound, error format, and an optional quiet live check.
//! Run: cargo run -p story-engine --example audio            (no sound device needed)
//!      cargo run -p story-engine --example audio -- --live   (one 0.4 s tone at volume 0.05)
use glam::Vec3;
use story_engine::audio::{Audio, Bus, PlayOptions};

fn tone(freq: f32, rate: u32, seconds: f32) -> Vec<f32> {
    (0..(rate as f32 * seconds) as usize)
        .map(|i| (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5)
        .collect()
}

fn peak(x: &[f32], channel: usize) -> f32 {
    x.iter().skip(channel).step_by(2).fold(0.0, |m, v| m.max(v.abs()))
}

fn main() {
    // Offline output: same mixer as the game, rendered into a buffer. No device, fully deterministic.
    let mut audio = Audio::offline(48_000);
    let sound = audio.sound_from_mono(&tone(440.0, 44_100, 1.0), 44_100); // resampled to 48 kHz here, once

    // Listener at the origin looking down -Z. A source 4 m to the right and 2 m ahead.
    audio.set_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y).unwrap();
    let opts = PlayOptions { volume: 0.8, bus: Bus::Effects, ..Default::default() }.at(Vec3::new(4.0, 0.0, -2.0), 1.0, 30.0);
    let handle = audio.play(&sound, opts).unwrap();

    let out = audio.render(24_000).unwrap(); // 0.5 s of interleaved stereo
    println!("playing: {}  peak left {:.3}  peak right {:.3}", audio.is_playing(handle), peak(&out, 0), peak(&out, 1));
    println!("stats: {:?}", audio.stats());

    // Errors use the fixed format. A truncated WAV:
    let truncated = b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x44\xac\x00\x00\x88\x58\x01\x00\x02\x00\x10\x00data\xff\xff\x00\x00";
    if let Err(e) = audio.load_bytes(truncated, "door.wav") {
        println!("{e}");
    }

    if std::env::args().any(|a| a == "--live") {
        // One short, very quiet check on the real device. Falls back to the null output without one.
        let mut live = Audio::open();
        println!(
            "live output: {:?} {} @ {} Hz, note: {:?}",
            live.output().kind,
            live.output().device,
            live.output().sample_rate,
            live.output().note
        );
        let s = live.sound_from_mono(&tone(440.0, 48_000, 0.4), 48_000);
        let h = live.play(&s, PlayOptions { volume: 0.05, ..Default::default() }).unwrap();
        while live.is_playing(h) {
            live.update();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        println!("live stats: {:?}", live.stats());
    }
}
```

Output:

```
playing: true  peak left 0.007  peak right 0.078
stats: AudioStats { active_voices: 1, started: 1, stolen: 0, rejected_lowest: 0, stream_underruns: 0, limiter_samples: 0, leaked: 0, commands_dropped: 0, blocks_mixed: 375 }
E0902 audio_file_malformed  door.wav
  ölçülen: data chunk claims 65535 bytes, only 0 present (truncated)   sınır: valid RIFF/WAVE file
  düzelt: Export the sound again from the source. Loading never skips bad data silently.
  bilgi: story-engine explain E0902
```

Do not play loud sound on a shared machine: `--live` plays one 0.4 s tone at volume 0.05.
