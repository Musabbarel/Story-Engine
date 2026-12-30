//! The background writer thread and the crash-safe replace of a file.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{Body, MAX_META, SaveMeta, SaveReport, SlotName, Target, fail, header, parse, settings, slot_path, split};
use crate::core::error::{self, EngineError};
use crate::story::SaveState;

const QUEUE: usize = 8;
const REPORTS: usize = 16;
/// Every queued job, the one being written and the one being filled.
const SPARE: usize = QUEUE + 2;

// Boxing the story would allocate on the frame thread.
#[allow(clippy::large_enum_variant)]
pub(super) enum Job<G> {
    Slot {
        slot: SlotName,
        checkpoint: Cow<'static, str>,
        play_seconds: u64,
        saved_unix: u64,
        story: SaveState,
        game: G,
    },
    Settings(String),
}

impl<G> Job<G> {
    fn target(&self) -> Target {
        match self {
            Job::Slot { slot, .. } => Target::Slot(*slot),
            Job::Settings(_) => Target::Settings,
        }
    }
}

struct State<G> {
    queue: Vec<Job<G>>,
    /// What was written, reused by the next `checkpoint`.
    spare: Vec<(SaveState, G)>,
    reports: VecDeque<SaveReport>,
    busy: bool,
    quit: bool,
}

struct Shared<G> {
    state: Mutex<State<G>>,
    wake: Condvar,
    idle: Condvar,
}

impl<G> Shared<G> {
    fn lock(&self) -> MutexGuard<'_, State<G>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Writer<G> {
    shared: Arc<Shared<G>>,
    thread: Option<JoinHandle<()>>,
}

impl<G: Serialize + DeserializeOwned + Send + 'static> Writer<G> {
    pub fn spawn(root: PathBuf, game_version: String) -> Result<Self, EngineError> {
        let state = State {
            queue: Vec::with_capacity(QUEUE),
            spare: Vec::with_capacity(SPARE),
            reports: VecDeque::with_capacity(REPORTS),
            busy: false,
            quit: false,
        };
        let shared = Arc::new(Shared { state: Mutex::new(state), wake: Condvar::new(), idle: Condvar::new() });
        let inner = shared.clone();
        let thread = std::thread::Builder::new()
            .name("story-engine-save".into())
            .spawn(move || run(&inner, &root, game_version))
            .map_err(|e| fail(error::SAVE_WRITE_FAILED, "writer thread", e.to_string(), "a new thread"))?;
        Ok(Self { shared, thread: Some(thread) })
    }
}

impl<G> Writer<G> {
    pub fn take_spare(&self) -> Option<(SaveState, G)> {
        self.shared.lock().spare.pop()
    }

    pub fn give_spare(&self, story: SaveState, game: G) {
        recycle(&mut self.shared.lock().spare, story, game);
    }

    pub fn queue(&self, job: Job<G>) -> Result<(), EngineError> {
        let target = job.target();
        let mut s = self.shared.lock();
        if let Some(i) = s.queue.iter().position(|j| j.target() == target) {
            if let Job::Slot { story, game, .. } = std::mem::replace(&mut s.queue[i], job) {
                recycle(&mut s.spare, story, game);
            }
        } else if s.queue.len() < QUEUE {
            s.queue.push(job);
        } else {
            return Err(fail(error::SAVE_QUEUE_FULL, "save", "8 different writes waiting", "at most 8"));
        }
        drop(s);
        self.shared.wake.notify_one();
        Ok(())
    }

    pub fn poll(&self) -> Option<SaveReport> {
        self.shared.lock().reports.pop_front()
    }

    pub fn flush(&self) {
        let mut s = self.shared.lock();
        while s.busy || !s.queue.is_empty() {
            s = self.shared.idle.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl<G> Drop for Writer<G> {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.wake.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn recycle<G>(spare: &mut Vec<(SaveState, G)>, story: SaveState, game: G) {
    if spare.len() < SPARE {
        spare.push((story, game));
    }
}

/// Reused between saves.
struct Buffers {
    meta: Vec<u8>,
    body: Vec<u8>,
}

fn run<G: Serialize + DeserializeOwned>(shared: &Shared<G>, root: &Path, game_version: String) {
    let mut buf = Buffers { meta: Vec::with_capacity(MAX_META), body: Vec::with_capacity(64 * 1024) };
    let mut info = SaveMeta { game_version, checkpoint: Cow::Borrowed(""), play_seconds: 0, saved_unix: 0 };
    loop {
        let mut s = shared.lock();
        while s.queue.is_empty() && !s.quit {
            s = shared.wake.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
        if s.queue.is_empty() {
            return;
        }
        let job = s.queue.remove(0);
        s.busy = true;
        drop(s);
        let target = job.target();
        // The game's `Serialize` runs here; a panic in it must not leave `flush` waiting forever.
        let result = catch_unwind(AssertUnwindSafe(|| match job {
            Job::Slot { slot, checkpoint, play_seconds, saved_unix, story, game } => {
                (info.checkpoint, info.play_seconds, info.saved_unix) = (checkpoint, play_seconds, saved_unix);
                let written = write_slot(&slot_path(root, slot), &info, &story, &game, &mut buf);
                (written, Some((story, game)))
            }
            Job::Settings(text) => (write_settings(&root.join(settings::FILE), &text), None),
        }))
        .unwrap_or_else(|_| (Err(fail(error::SAVE_WRITE_FAILED, "save", "the writer panicked", "no panic")), None));
        let (result, done) = result;
        let mut s = shared.lock();
        if let Some((story, game)) = done {
            recycle(&mut s.spare, story, game);
        }
        if s.reports.len() == REPORTS {
            s.reports.pop_front();
        }
        s.reports.push_back(SaveReport { target, result });
        s.busy = false;
        drop(s);
        shared.idle.notify_all();
    }
}

fn write_slot<G: Serialize + DeserializeOwned>(
    path: &Path,
    info: &SaveMeta,
    story: &SaveState,
    game: &G,
    buf: &mut Buffers,
) -> Result<(), EngineError> {
    buf.meta.clear();
    buf.body.clear();
    let bad = |e: serde_json::Error| {
        fail(error::SAVE_INCOMPATIBLE, path.display().to_string(), e.to_string(), "data that serializes to JSON")
    };
    serde_json::to_writer(&mut buf.meta, info).map_err(bad)?;
    serde_json::to_writer(&mut buf.body, &Body { story, game }).map_err(bad)?;
    if buf.meta.len() > MAX_META {
        let size = format!("{} bytes of metadata", buf.meta.len());
        return Err(fail(error::SAVE_INCOMPATIBLE, path.display().to_string(), size, "at most 4096 bytes"));
    }
    // Never replace a good save with one that cannot be read back (a NaN is written as `null`).
    parse::<Body<SaveState, G>>(&buf.body, path)?;
    let head = header(&buf.meta, &buf.body);
    replace(path, &[head.as_bytes(), &buf.meta, &buf.body], || keep_previous(path))
}

/// Turns the current save into the backup. A file that fails its checks is set aside, never
/// overwritten or deleted.
fn keep_previous(path: &Path) -> io::Result<()> {
    let backup = path.with_extension("bak");
    let good = |p: &Path| -> io::Result<Option<bool>> {
        match fs::read(p) {
            Ok(data) => Ok(Some(split(&data, p).is_ok())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    match good(path)? {
        Some(true) => {
            if good(&backup)? == Some(false) {
                set_aside(&backup)?;
            }
            fs::rename(path, &backup)
        }
        Some(false) => set_aside(path),
        None => Ok(()),
    }
}

/// Renames to `<name>.damaged-N`, the first free N.
fn set_aside(path: &Path) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let free = (1u32..).map(|n| path.with_file_name(format!("{name}.damaged-{n}"))).find(|p| !p.exists());
    fs::rename(path, free.ok_or(io::ErrorKind::AlreadyExists)?)
}

fn write_settings(path: &Path, text: &str) -> Result<(), EngineError> {
    replace(path, &[text.as_bytes()], || match fs::read_to_string(path) {
        // A file the player broke by hand is worth keeping.
        Ok(old) if !settings::is_map(&old) => set_aside(path),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => set_aside(path),
        _ => Ok(()),
    })
}

/// Temporary file in the same directory, flush to disk, `before_rename`, rename over `path`.
fn replace(path: &Path, parts: &[&[u8]], before_rename: impl FnOnce() -> io::Result<()>) -> Result<(), EngineError> {
    let tmp = path.with_extension("tmp");
    let attempt = || -> io::Result<()> {
        let dir = path.parent().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(dir)?;
        let mut file = fs::File::create(&tmp)?;
        for part in parts {
            file.write_all(part)?;
        }
        file.sync_all()?;
        drop(file);
        before_rename()?;
        fs::rename(&tmp, path)?;
        // Makes the renames survive a power cut. Windows cannot open a directory like this.
        #[cfg(unix)]
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    };
    attempt().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        fail(
            error::SAVE_WRITE_FAILED,
            path.display().to_string(),
            e.to_string(),
            "a writable directory with free space",
        )
    })
}
