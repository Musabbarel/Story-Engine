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
    let opts =
        PlayOptions { volume: 0.8, bus: Bus::Effects, ..Default::default() }.at(Vec3::new(4.0, 0.0, -2.0), 1.0, 30.0);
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
