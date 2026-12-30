//! Loading and decoding: WAV (own parser), Ogg Vorbis (symphonia), and the resampler.
//! Everything here runs on game or loader threads, never on the audio thread.

use std::io::Cursor;
use std::sync::Arc;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

use crate::core::error::{self, EngineError, ErrorInfo};

/// Largest decoded in-memory sound: 16 Mi samples (64 MB). Longer audio must be streamed.
pub const MAX_SOUND_SAMPLES: usize = 16 * 1024 * 1024;

fn err(info: &'static ErrorInfo, origin: &str, measured: impl Into<String>, limit: &str) -> EngineError {
    EngineError::new(info, origin, measured, limit)
}

/// Interleaved f32 audio at its original sample rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

impl Decoded {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
}

/// Detects WAV or Ogg by magic bytes and decodes the whole file.
pub fn decode_any(bytes: &[u8], origin: &str) -> Result<Decoded, EngineError> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        decode_wav(bytes, origin)
    } else if bytes.starts_with(b"OggS") {
        decode_ogg(bytes, origin)
    } else {
        let head: Vec<String> = bytes.iter().take(4).map(|b| format!("{b:02x}")).collect();
        Err(err(
            error::AUDIO_FORMAT_UNSUPPORTED,
            origin,
            format!("first bytes {}", head.join(" ")),
            "RIFF/WAVE or OggS",
        ))
    }
}

// ------------------------------------------------------------------- WAV

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// PCM 8/16/24/32-bit integer and 32-bit float WAV, mono or stereo.
pub fn decode_wav(bytes: &[u8], origin: &str) -> Result<Decoded, EngineError> {
    let bad = |m: String| err(error::AUDIO_FILE_MALFORMED, origin, m, "valid RIFF/WAVE file");
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(err(error::AUDIO_FORMAT_UNSUPPORTED, origin, "no RIFF/WAVE header", "RIFF/WAVE"));
    }
    let (mut fmt, mut data): (Option<&[u8]>, Option<&[u8]>) = (None, None);
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32le(bytes, at + 4) as usize;
        let body = at + 8;
        let end = body.checked_add(size).filter(|&e| e <= bytes.len());
        match (id, end) {
            (b"fmt ", Some(e)) => fmt = Some(&bytes[body..e]),
            (b"data", Some(e)) => data = Some(&bytes[body..e]),
            (b"data", None) => {
                return Err(bad(format!(
                    "data chunk claims {size} bytes, only {} present (truncated)",
                    bytes.len() - body
                )));
            }
            (_, None) => {
                return Err(bad(format!("chunk {:?} runs past the end of the file", String::from_utf8_lossy(id))));
            }
            _ => {}
        }
        at = end.unwrap_or(bytes.len()) + (size & 1); // chunks are word aligned
    }
    let fmt = fmt.ok_or_else(|| bad("missing fmt chunk".into()))?;
    let data = data.ok_or_else(|| bad("missing data chunk".into()))?;
    if fmt.len() < 16 {
        return Err(bad(format!("fmt chunk is {} bytes, need 16", fmt.len())));
    }
    let mut tag = u16le(fmt, 0);
    let (channels, rate, align, bits) =
        (usize::from(u16le(fmt, 2)), u32le(fmt, 4), usize::from(u16le(fmt, 12)), u16le(fmt, 14));
    if tag == 0xFFFE && fmt.len() >= 26 {
        tag = u16le(fmt, 24); // WAVE_FORMAT_EXTENSIBLE: the real tag is the first two bytes of the sub-format GUID
    }
    if !(1..=2).contains(&channels) {
        return Err(err(error::AUDIO_FORMAT_UNSUPPORTED, origin, format!("{channels} channels"), "1 or 2 channels"));
    }
    if !(1..=384_000).contains(&rate) {
        return Err(bad(format!("sample rate {rate}")));
    }
    let bytes_per = usize::from(bits) / 8;
    let supported = matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32));
    if !supported {
        return Err(err(
            error::AUDIO_FORMAT_UNSUPPORTED,
            origin,
            format!("format tag {tag}, {bits} bits"),
            "PCM 8/16/24/32 or float 32",
        ));
    }
    if align != channels * bytes_per || data.len() % align != 0 {
        return Err(bad(format!(
            "block align {align}, data {} bytes (partial frame or inconsistent header)",
            data.len()
        )));
    }
    if data.len() / bytes_per > MAX_SOUND_SAMPLES {
        return Err(err(
            error::AUDIO_SOUND_TOO_LARGE,
            origin,
            format!("{} samples", data.len() / bytes_per),
            "16777216 samples; stream it instead",
        ));
    }
    let samples = data
        .chunks_exact(bytes_per)
        .map(|c| match (tag, bits) {
            (1, 8) => (f32::from(c[0]) - 128.0) / 128.0,
            (1, 16) => f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0,
            (1, _) => (i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64 / 2_147_483_648.0) as f32,
            _ => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
        })
        .map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 })
        .collect();
    Ok(Decoded { rate, channels, samples })
}

// ------------------------------------------------------------------ Ogg

/// A source of interleaved f32 frames that can start over (for looping streams).
pub trait PcmSource: Send {
    fn rate(&self) -> u32;
    /// 1 or 2.
    fn channels(&self) -> usize;
    /// Appends at least one frame (interleaved) to `out` and returns the frame count; 0 means end of audio.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, EngineError>;
    /// Restarts from the first frame.
    fn rewind(&mut self) -> Result<(), EngineError>;
}

type Opener = Box<dyn Fn() -> std::io::Result<Box<dyn MediaSource>> + Send>;

/// Ogg Vorbis decoder (symphonia). Opens the file or bytes again to rewind.
pub struct OggSource {
    open: Opener,
    origin: String,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    rate: u32,
    channels: usize,
}

impl OggSource {
    pub fn open(path: &std::path::Path) -> Result<Self, EngineError> {
        let p = path.to_path_buf();
        Self::new(
            Box::new(move || Ok(Box::new(std::fs::File::open(&p)?) as Box<dyn MediaSource>)),
            path.display().to_string(),
        )
    }

    pub fn from_bytes(bytes: Arc<[u8]>, origin: &str) -> Result<Self, EngineError> {
        Self::new(
            Box::new(move || Ok(Box::new(Cursor::new(bytes.clone())) as Box<dyn MediaSource>)),
            origin.to_string(),
        )
    }

    fn new(open: Opener, origin: String) -> Result<Self, EngineError> {
        let (format, decoder, track_id, rate, channels) = Self::start(&open, &origin)?;
        Ok(Self { open, origin, format, decoder, track_id, rate, channels })
    }

    #[allow(clippy::type_complexity)]
    fn start(
        open: &Opener,
        origin: &str,
    ) -> Result<(Box<dyn FormatReader>, Box<dyn AudioDecoder>, u32, u32, usize), EngineError> {
        let src = open().map_err(|e| err(error::AUDIO_FILE_UNREADABLE, origin, e.to_string(), "readable file"))?;
        let mss = MediaSourceStream::new(src, Default::default());
        let mut hint = Hint::new();
        hint.with_extension("ogg");
        let format = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| err(error::AUDIO_FORMAT_UNSUPPORTED, origin, e.to_string(), "Ogg Vorbis"))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| err(error::AUDIO_FILE_MALFORMED, origin, "no audio track", "an audio track"))?;
        let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| {
            err(error::AUDIO_FILE_MALFORMED, origin, "track has no audio parameters", "audio parameters")
        })?;
        let rate = params
            .sample_rate
            .ok_or_else(|| err(error::AUDIO_FILE_MALFORMED, origin, "no sample rate", "sample rate"))?;
        let channels = params.channels.as_ref().map_or(0, |c| c.count());
        if !(1..=2).contains(&channels) {
            return Err(err(
                error::AUDIO_FORMAT_UNSUPPORTED,
                origin,
                format!("{channels} channels"),
                "1 or 2 channels",
            ));
        }
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| err(error::AUDIO_FORMAT_UNSUPPORTED, origin, e.to_string(), "Vorbis codec"))?;
        let track_id = track.id;
        Ok((format, decoder, track_id, rate, channels))
    }
}

impl PcmSource for OggSource {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, EngineError> {
        let bad =
            |e: SymError| err(error::AUDIO_FILE_MALFORMED, &self.origin, e.to_string(), "decodable Vorbis packets");
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(0),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(e) => return Err(bad(e)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let buf = self.decoder.decode(&packet).map_err(bad)?;
            let (frames, ch) = (buf.frames(), buf.spec().channels().count());
            if ch != self.channels {
                return Err(err(
                    error::AUDIO_FILE_MALFORMED,
                    &self.origin,
                    format!("channel count changed to {ch}"),
                    "constant channel count",
                ));
            }
            if frames == 0 {
                continue;
            }
            let start = out.len();
            out.resize(start + frames * ch, 0.0);
            buf.copy_to_slice_interleaved::<f32, _>(&mut out[start..]);
            return Ok(frames);
        }
    }

    fn rewind(&mut self) -> Result<(), EngineError> {
        let (format, decoder, ..) = Self::start(&self.open, &self.origin)?;
        self.format = format;
        self.decoder = decoder;
        Ok(())
    }
}

pub fn decode_ogg(bytes: &[u8], origin: &str) -> Result<Decoded, EngineError> {
    let mut src = OggSource::from_bytes(Arc::from(bytes), origin)?;
    let mut samples = Vec::new();
    while src.read(&mut samples)? > 0 {
        if samples.len() > MAX_SOUND_SAMPLES {
            return Err(err(
                error::AUDIO_SOUND_TOO_LARGE,
                origin,
                format!("over {} samples", samples.len()),
                "16777216 samples; stream it instead",
            ));
        }
    }
    if samples.is_empty() {
        return Err(err(error::AUDIO_FILE_MALFORMED, origin, "no audio frames decoded", "at least one frame"));
    }
    Ok(Decoded { rate: src.rate, channels: src.channels, samples })
}

// ------------------------------------------------------------- resampler

const HALF_TAPS: usize = 16;
const MAX_PHASES: u64 = 2048;

/// Streaming windowed-sinc resampler (32 taps). Output depends only on the input samples and the
/// output index, never on how the input was chunked, so streamed audio equals fully decoded audio.
/// A rate pair that is already equal is a bit-exact copy.
pub struct Resampler {
    from: u64,
    to: u64,
    ch: usize,
    phases: u64,
    /// `table[phase * 2H ..][..2H]`: taps for input frames floor(t)-H+1 ..= floor(t)+H.
    table: Vec<f32>,
    /// Input frames, interleaved, starting `HALF_TAPS` zero frames before the first real one.
    buf: Vec<f32>,
    /// Absolute index (in the padded input) of buf[0].
    base: u64,
    next_out: u64,
    real_in: u64,
    finished: bool,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let (from, to) = (u64::from(from.max(1)), u64::from(to.max(1)));
        let g = gcd(from, to);
        let phases = (to / g).min(MAX_PHASES);
        let cutoff = (to as f64 / from as f64).min(1.0);
        let h = HALF_TAPS as f64;
        let mut table = Vec::with_capacity(phases as usize * 2 * HALF_TAPS);
        for p in 0..phases {
            let frac = p as f64 / phases as f64;
            let start = table.len();
            for k in 0..2 * HALF_TAPS {
                let d = (k as f64 - (h - 1.0)) - frac; // input position minus output position
                let x = d * cutoff * std::f64::consts::PI;
                let sinc = if x.abs() < 1e-12 { 1.0 } else { x.sin() / x };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * d / h).cos();
                table.push((sinc * window * cutoff) as f32);
            }
            let sum: f32 = table[start..].iter().sum();
            table[start..].iter_mut().for_each(|t| *t /= sum);
        }
        Self {
            from,
            to,
            ch: channels,
            phases,
            table,
            buf: vec![0.0; HALF_TAPS * channels],
            base: 0,
            next_out: 0,
            real_in: 0,
            finished: false,
        }
    }

    /// Appends resampled interleaved frames to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.from == self.to {
            out.extend_from_slice(input);
            return;
        }
        self.real_in += (input.len() / self.ch) as u64;
        self.buf.extend_from_slice(input);
        self.run(out);
    }

    /// Flushes the tail. Call once at the true end of the audio (not at a loop point).
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.from == self.to || self.finished {
            return;
        }
        self.finished = true;
        self.buf.extend(std::iter::repeat_n(0.0, HALF_TAPS * self.ch));
        self.run(out);
    }

    fn run(&mut self, out: &mut Vec<f32>) {
        let avail = self.base + (self.buf.len() / self.ch) as u64;
        let g = gcd(self.from, self.to);
        let exact = self.to / g <= MAX_PHASES;
        let (to, from, h) = (u128::from(self.to), u128::from(self.from), HALF_TAPS as u64);
        loop {
            let num = u128::from(self.next_out) * from; // output time in input frames is num / to
            let idx = (num / to) as u64 + h; // padded index of floor(t)
            let past_end = self.finished && num >= u128::from(self.real_in) * to;
            if idx + h >= avail || past_end {
                break;
            }
            let rem = (num % to) as u64;
            let phase = if exact { rem / g } else { rem * self.phases / self.to };
            let taps = &self.table[phase as usize * 2 * HALF_TAPS..][..2 * HALF_TAPS];
            let first = (idx + 1 - h - self.base) as usize;
            for c in 0..self.ch {
                let mut acc = 0.0f32;
                for (k, t) in taps.iter().enumerate() {
                    acc += t * self.buf[(first + k) * self.ch + c];
                }
                out.push(acc);
            }
            self.next_out += 1;
        }
        // Drop input frames no later output can use.
        let keep_from = (u128::from(self.next_out) * from / to) as u64 + 1;
        if keep_from > self.base {
            let drop_frames = ((keep_from - self.base) as usize).min(self.buf.len() / self.ch);
            self.buf.drain(..drop_frames * self.ch);
            self.base += drop_frames as u64;
        }
    }
}

/// Resamples a whole interleaved buffer (load-time use).
pub fn resample(input: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    let mut r = Resampler::new(from, to, channels);
    let mut out = Vec::with_capacity(input.len() * to as usize / from.max(1) as usize + 64);
    r.process(input, &mut out);
    r.finish(&mut out);
    out
}
