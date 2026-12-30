//! Save slots and player settings on disk. Docs: docs/ai/saves.md.
//!
//! A slot is `<slot>.sav` plus `<slot>.bak` (the previous good save). Every write goes to a temporary
//! file, is flushed to disk and renamed into place, on a background thread.

mod settings;
mod writer;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use settings::{Settings, SubtitleSize, Volumes};
use writer::{Job, Writer};

use crate::core::error::{self, EngineError, ErrorInfo};
use crate::story::{SaveState, Story};

/// Version of the file layout, not of the game or the story.
pub const FORMAT_VERSION: u32 = 1;
const MAGIC: &str = "story-engine-save";
const MAX_HEADER: u64 = 128;
const MAX_META: usize = 4096;
const MAX_NAME: usize = 32;

fn fail(info: &'static ErrorInfo, subject: impl Into<String>, measured: impl Into<String>, limit: &str) -> EngineError {
    EngineError::new(info, subject, measured, limit)
}

// ------------------------------------------------------------------ names and directories

/// A validated slot name or game id: 1-32 of `a-z 0-9 _ -`, starting with a letter or digit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SlotName {
    bytes: [u8; MAX_NAME],
    len: u8,
}

impl SlotName {
    pub fn new(name: &str) -> Result<Self, EngineError> {
        let b = name.as_bytes();
        // Windows treats these as devices in every directory.
        let reserved = matches!(name, "con" | "prn" | "aux" | "nul")
            || (b.len() == 4 && (name.starts_with("com") || name.starts_with("lpt")) && b[3].is_ascii_digit());
        // Lower case only: some file systems treat `A` and `a` as one file.
        let ok = (1..=MAX_NAME).contains(&b.len())
            && b.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
            && b[0].is_ascii_alphanumeric()
            && !reserved;
        if !ok {
            return Err(fail(
                error::SAVE_NAME_INVALID,
                "name",
                format!("{name:?}"),
                "1-32 of a-z 0-9 _ -, starting with a letter or digit, not a device name",
            ));
        }
        let mut bytes = [0; MAX_NAME];
        bytes[..b.len()].copy_from_slice(b);
        Ok(Self { bytes, len: b.len() as u8 })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl std::fmt::Debug for SlotName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

/// The platform's user data directory, from environment variables. Relative values are ignored.
fn base_dir(windows: bool, get: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let abs = |key: &str| get(key).map(PathBuf::from).filter(|p| p.is_absolute());
    if windows { abs("APPDATA") } else { abs("XDG_DATA_HOME").or_else(|| Some(abs("HOME")?.join(".local/share"))) }
}

/// `<user data directory>/<game_id>`. Nothing is created here.
pub fn data_dir(game_id: &str) -> Result<PathBuf, EngineError> {
    let id = SlotName::new(game_id)?;
    let base = base_dir(cfg!(windows), |k| std::env::var_os(k)).ok_or_else(|| {
        let vars = if cfg!(windows) { "APPDATA" } else { "XDG_DATA_HOME or HOME" };
        fail(error::SAVE_DIR_UNAVAILABLE, game_id, format!("{vars} unset or relative"), "an absolute path")
    })?;
    Ok(base.join(id.as_str()))
}

// ------------------------------------------------------------------ file format

/// What a slot menu shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveMeta {
    pub game_version: String,
    pub checkpoint: Cow<'static, str>,
    pub play_seconds: u64,
    /// Wall clock time of the save request, seconds since 1970.
    pub saved_unix: u64,
}

#[derive(Serialize, Deserialize)]
struct Body<S, G> {
    story: S,
    game: G,
}

/// A loaded slot.
#[derive(Debug)]
pub struct Loaded<G> {
    pub meta: SaveMeta,
    pub story: SaveState,
    pub game: G,
    /// Set when the newest save could not be used and this is the backup. Tell the player.
    pub damaged: Option<EngineError>,
}

/// One entry of `SaveStore::list`.
#[derive(Debug)]
pub struct SlotInfo {
    pub slot: SlotName,
    /// From the save, or from the backup when `problem` is set. `None`: neither is readable.
    pub meta: Option<SaveMeta>,
    pub problem: Option<EngineError>,
}

/// FNV-1a. Each step is a bijection of the state, so any single changed byte changes the result.
fn checksum(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn header(meta: &[u8], body: &[u8]) -> String {
    header_line(meta.len(), checksum(meta), body.len(), checksum(body))
}

fn header_line(meta_len: usize, meta_sum: u64, body_len: usize, body_sum: u64) -> String {
    format!("{MAGIC} {FORMAT_VERSION} {meta_len} {meta_sum:016x} {body_len} {body_sum:016x}\n")
}

struct Header {
    meta_len: usize,
    meta_sum: u64,
    body_len: usize,
    body_sum: u64,
}

fn parse_header(line: &[u8], path: &Path) -> Result<Header, EngineError> {
    let damaged = || fail(error::SAVE_DAMAGED, path.display().to_string(), "bad header", "an story-engine save header");
    let text = std::str::from_utf8(line).map_err(|_| damaged())?;
    let mut f = text.split_whitespace();
    if f.next() != Some(MAGIC) {
        return Err(damaged());
    }
    let version: u32 = f.next().and_then(|v| v.parse().ok()).ok_or_else(damaged)?;
    if version != FORMAT_VERSION {
        let limit = format!("format version {FORMAT_VERSION}");
        return Err(fail(error::SAVE_VERSION, path.display().to_string(), format!("version {version}"), &limit));
    }
    let mut next = |radix| f.next().and_then(|v| u64::from_str_radix(v, radix).ok()).ok_or_else(damaged);
    let h =
        Header { meta_len: next(10)? as usize, meta_sum: next(16)?, body_len: next(10)? as usize, body_sum: next(16)? };
    // The header has no checksum of its own, so it must be byte for byte what we would write.
    if header_line(h.meta_len, h.meta_sum, h.body_len, h.body_sum).as_bytes() != line {
        return Err(damaged());
    }
    Ok(h)
}

fn mismatch(path: &Path, what: &str) -> EngineError {
    fail(error::SAVE_DAMAGED, path.display().to_string(), what, "length and checksum of the header")
}

/// Splits a whole file into its checked meta and body bytes.
fn split<'a>(data: &'a [u8], path: &Path) -> Result<(&'a [u8], &'a [u8]), EngineError> {
    let end = data.iter().take(MAX_HEADER as usize).position(|&b| b == b'\n').map_or(0, |i| i + 1);
    let h = parse_header(&data[..end], path)?;
    let rest = &data[end..];
    if h.meta_len.checked_add(h.body_len) != Some(rest.len()) {
        return Err(mismatch(path, "truncated or extended"));
    }
    let (meta, body) = rest.split_at(h.meta_len);
    if checksum(meta) != h.meta_sum || checksum(body) != h.body_sum {
        return Err(mismatch(path, "checksum mismatch"));
    }
    Ok((meta, body))
}

fn parse<T: DeserializeOwned>(json: &[u8], path: &Path) -> Result<T, EngineError> {
    serde_json::from_slice(json).map_err(|e| {
        fail(error::SAVE_INCOMPATIBLE, path.display().to_string(), e.to_string(), "the types this game saves")
    })
}

fn unreadable(path: &Path, e: &io::Error) -> EngineError {
    fail(error::SAVE_READ_FAILED, path.display().to_string(), e.to_string(), "a readable file")
}

/// `None` when the file does not exist.
fn read_save<G: DeserializeOwned>(path: &Path, max_bytes: u64) -> Result<Option<Loaded<G>>, EngineError> {
    let file = match fs::File::open(path) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(path, &e)),
    };
    let mut data = Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut data).map_err(|e| unreadable(path, &e))?;
    if data.len() as u64 > max_bytes {
        return Err(fail(
            error::SAVE_DAMAGED,
            path.display().to_string(),
            "oversized save",
            &format!("at most {max_bytes} bytes"),
        ));
    }
    let (meta, body) = split(&data, path)?;
    let meta = parse(meta, path)?;
    let body: Body<SaveState, G> = parse(body, path)?;
    Ok(Some(Loaded { meta, story: body.story, game: body.game, damaged: None }))
}

/// Reads header and meta only; the body is checked for length, not content.
fn read_meta(path: &Path) -> Result<Option<SaveMeta>, EngineError> {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(path, &e)),
    };
    let size = file.metadata().map_err(|e| unreadable(path, &e))?.len();
    let mut r = BufReader::new(file);
    let mut line = Vec::new();
    (&mut r).take(MAX_HEADER).read_until(b'\n', &mut line).map_err(|e| unreadable(path, &e))?;
    let h = parse_header(&line, path)?;
    if h.meta_len > MAX_META || (line.len() as u64 + h.meta_len as u64).checked_add(h.body_len as u64) != Some(size) {
        return Err(mismatch(path, "truncated or extended"));
    }
    let mut meta = vec![0; h.meta_len];
    r.read_exact(&mut meta).map_err(|e| unreadable(path, &e))?;
    if checksum(&meta) != h.meta_sum {
        return Err(mismatch(path, "checksum mismatch"));
    }
    parse(&meta, path).map(Some)
}

/// The newest usable copy of a slot: the save, else the backup with the reason.
fn newest<T>(
    path: &Path,
    read: impl Fn(&Path) -> Result<Option<T>, EngineError>,
) -> Result<Option<(T, Option<EngineError>)>, EngineError> {
    let main = read(path);
    if let Ok(Some(found)) = main {
        return Ok(Some((found, None)));
    }
    let backup = read(&path.with_extension("bak"));
    match (main, backup) {
        (main, Ok(Some(found))) => {
            let why = main.err().unwrap_or_else(|| {
                fail(error::SAVE_DAMAGED, path.display().to_string(), "missing, a write was interrupted", "a save file")
            });
            Ok(Some((found, Some(why))))
        }
        (Err(e), _) | (_, Err(e)) => Err(e),
        _ => Ok(None),
    }
}

// ------------------------------------------------------------------ store

/// What a background write was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Slot(SlotName),
    Settings,
}

/// Outcome of one background write.
#[derive(Debug)]
pub struct SaveReport {
    pub target: Target,
    pub result: Result<(), EngineError>,
}

/// Save slots and settings of one game. `G` is the game's own part of a save.
/// Dropping it waits for pending writes. Use one per game process.
pub struct SaveStore<G> {
    root: PathBuf,
    writer: Writer<G>,
}

impl<G: Serialize + DeserializeOwned + Send + 'static> SaveStore<G> {
    /// Files live in the user data directory under `game_id`.
    pub fn open(game_id: &str, game_version: &str) -> Result<Self, EngineError> {
        Self::open_in(data_dir(game_id)?, game_version)
    }

    /// Like `open`, in a directory you choose (tests, tools).
    pub fn open_in(root: impl Into<PathBuf>, game_version: &str) -> Result<Self, EngineError> {
        let root = root.into();
        let writer = Writer::spawn(root.clone(), game_version.to_owned())?;
        Ok(Self { root, writer })
    }

    pub fn dir(&self) -> &Path {
        &self.root
    }

    fn path(&self, slot: SlotName) -> PathBuf {
        slot_path(&self.root, slot)
    }

    /// Queues a save and returns at once, without allocating. A newer request for the same slot
    /// replaces a waiting one. The outcome arrives through `poll`.
    pub fn save(
        &self,
        slot: &str,
        checkpoint: impl Into<Cow<'static, str>>,
        play_seconds: u64,
        story: SaveState,
        game: G,
    ) -> Result<(), EngineError> {
        let slot = SlotName::new(slot)?;
        let saved_unix = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.writer.queue(Job::Slot { slot, checkpoint: checkpoint.into(), play_seconds, saved_unix, story, game })
    }

    /// `save` for the frame thread: snapshots `story` into a buffer the writer hands back, so a
    /// repeated checkpoint allocates nothing once the buffers in flight have grown.
    pub fn checkpoint(
        &self,
        slot: &str,
        checkpoint: impl Into<Cow<'static, str>>,
        play_seconds: u64,
        story: &Story,
        game: G,
    ) -> Result<(), EngineError> {
        self.checkpoint_with(slot, checkpoint, play_seconds, story, |_| game)
    }

    /// `checkpoint` that also hands back a written game value, for its memory: `make` turns it into the new one.
    pub fn checkpoint_with(
        &self,
        slot: &str,
        checkpoint: impl Into<Cow<'static, str>>,
        play_seconds: u64,
        story: &Story,
        make: impl FnOnce(Option<G>) -> G,
    ) -> Result<(), EngineError> {
        let (mut state, old) = self.writer.take_spare().map_or_else(Default::default, |(s, g)| (s, Some(g)));
        story.save_into(&mut state);
        self.save(slot, checkpoint, play_seconds, state, make(old))
    }

    /// Makes the buffers `checkpoint_with` needs for one slot, at load: one being written, one waiting, one being
    /// filled.
    pub fn prime(&self, story: &Story, make: impl Fn() -> G) {
        for _ in 0..3 {
            let mut state = SaveState::default();
            story.save_into(&mut state);
            self.writer.give_spare(state, make());
        }
    }

    /// The next finished write, oldest first. Only the latest 16 are kept.
    pub fn poll(&self) -> Option<SaveReport> {
        self.writer.poll()
    }

    /// Blocks until every queued write is on disk (or has failed).
    pub fn flush(&self) {
        self.writer.flush();
    }

    /// Waits for pending writes, then reads the slot. A damaged or missing save falls back to the
    /// backup and says so in `Loaded::damaged`. Damaged files are never deleted.
    pub fn load(&self, slot: &str) -> Result<Loaded<G>, EngineError> {
        self.load_bounded(slot, u64::MAX)
    }

    /// Like load, with a byte limit on each copy before deserialization.
    pub fn load_bounded(&self, slot: &str, max_bytes: u64) -> Result<Loaded<G>, EngineError> {
        let slot = SlotName::new(slot)?;
        self.flush();
        let path = self.path(slot);
        match newest(&path, |p| read_save::<G>(p, max_bytes))? {
            Some((mut loaded, damaged)) => {
                loaded.damaged = damaged;
                Ok(loaded)
            }
            None => Err(fail(error::SAVE_NOT_FOUND, path.display().to_string(), "no save", "a saved slot")),
        }
    }

    /// Every slot in name order, with the metadata only.
    pub fn list(&self) -> Result<Vec<SlotInfo>, EngineError> {
        self.flush();
        let dir = self.root.join("saves");
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(unreadable(&dir, &e)),
        };
        let mut names = BTreeSet::new();
        for entry in entries {
            let file = entry.map_err(|e| unreadable(&dir, &e))?.file_name();
            let slot = file.to_str().and_then(|f| f.strip_suffix(".sav").or_else(|| f.strip_suffix(".bak")));
            if let Some(slot) = slot.filter(|s| SlotName::new(s).is_ok()) {
                names.insert(slot.to_owned());
            }
        }
        let mut out = Vec::new();
        for name in names {
            let slot = SlotName::new(&name)?;
            let (meta, problem) = match newest(&self.path(slot), read_meta) {
                Ok(Some((meta, problem))) => (Some(meta), problem),
                Ok(None) => continue,
                Err(e) => (None, Some(e)),
            };
            out.push(SlotInfo { slot, meta, problem });
        }
        Ok(out)
    }

    /// Reads `settings.ron`. Anything unknown or out of range falls back to its default and is
    /// listed; the rest is kept. `defaults` holds the game's own key bindings and must be valid.
    pub fn load_settings(&self, defaults: &crate::core::input::InputConfig) -> (Settings, Vec<EngineError>) {
        self.flush();
        settings::load(&self.root.join(settings::FILE), defaults)
    }

    /// Queues the settings file. The outcome arrives through `poll`.
    pub fn save_settings(&self, s: &Settings) -> Result<(), EngineError> {
        self.writer.queue(Job::Settings(s.to_text()?))
    }
}

fn slot_path(root: &Path, slot: SlotName) -> PathBuf {
    let mut path = root.join("saves");
    path.push(slot.as_str());
    path.set_extension("sav");
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape_the_directory() {
        for bad in ["", ".", "..", "../a", "a/b", "a\\b", "/etc", "a.sav", "A", "con", "com1", "lpt9", "-a", "a b", "é"]
        {
            assert_eq!(SlotName::new(bad).unwrap_err().info.code, "E0951", "{bad:?}");
            assert_eq!(data_dir(bad).unwrap_err().info.code, "E0951", "{bad:?}");
        }
        assert!(SlotName::new(&"a".repeat(33)).is_err());
        for good in ["a", "slot-1", "auto_save", "comet", &"a".repeat(32)] {
            assert_eq!(SlotName::new(good).unwrap().as_str(), good);
        }
    }

    #[test]
    fn user_data_directory_follows_the_environment() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| OsString::from(p.1))
        };
        let dir = |windows, e: &'static [(&str, &str)]| base_dir(windows, env(e));
        assert_eq!(dir(false, &[("XDG_DATA_HOME", "/x"), ("HOME", "/h")]), Some("/x".into()));
        assert_eq!(dir(false, &[("XDG_DATA_HOME", "rel"), ("HOME", "/h")]), Some("/h/.local/share".into()));
        assert_eq!(dir(false, &[("XDG_DATA_HOME", ""), ("HOME", "rel")]), None);
        assert_eq!(dir(false, &[]), None);
        // `is_absolute` follows the host, so use a host-absolute path for the Windows branch.
        assert_eq!(dir(true, &[("APPDATA", "/roaming"), ("HOME", "/h")]), Some("/roaming".into()));
        assert_eq!(dir(true, &[("HOME", "/h")]), None);
    }
}
