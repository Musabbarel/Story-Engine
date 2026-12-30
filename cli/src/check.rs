//! `story-engine pack` and `story-engine check`. Every file is judged by the engine's own reader; this module
//! only finds files, supplies names and collects the errors.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use story_engine::anim::{Bone, Character, Clip, Skeleton, Tracks, Transform};
use story_engine::combat::{ClipInfo, ExplosiveSet, ItemSet, Markers};
use story_engine::core::error::{self, EngineError, Errors};
use story_engine::core::input::ActionMap;
use story_engine::core::names::Names;
use story_engine::core::system::Scheduler;
use story_engine::fps::{SoundSet, StageDef};
use story_engine::npc::{CharacterNames, NpcSet};
use story_engine::particles::Effect;
use story_engine::story::{Story, play};
use story_engine::vehicle::VehicleSet;
use story_engine_pack::{Report, bake};

use super::{Command, arg_err, value};

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Bake {
    Preview,
    Final,
}

pub(super) fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for x in a.bytes() {
        let mut prev = row[0];
        row[0] += 1;
        for (i, y) in b.bytes().enumerate() {
            let cost = (prev + usize::from(x != y)).min(row[i] + 1).min(row[i + 1] + 1);
            prev = row[i + 1];
            row[i + 1] = cost;
        }
    }
    row[b.len()]
}

pub(super) fn unknown_flag(arg: &str, flags: &[&str], usage: &str) -> EngineError {
    let near = flags.iter().map(|f| (distance(arg, f), *f)).min().filter(|&(d, _)| arg.starts_with('-') && d <= 3);
    let limit = match near {
        Some((_, f)) => format!("did you mean `{f}`? Accepted: {usage}"),
        None => usage.to_owned(),
    };
    arg_err(error::UNKNOWN_ARGUMENT, arg, format!("`{arg}`"), limit)
}

pub(super) fn parse_pack(it: &mut std::slice::Iter<'_, String>) -> Result<Command, EngineError> {
    let (mut input, mut out, mut bake, mut json) = (None, None, None, false);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value(a, it, "a .pak path")?)),
            "--bake" => {
                bake = Some(match value(a, it, "preview or final")? {
                    "preview" => Bake::Preview,
                    "final" => Bake::Final,
                    v => return Err(arg_err(error::BAD_VALUE, a, format!("`{v}`"), "preview or final")),
                })
            }
            "--json" => json = true,
            _ if input.is_none() && !a.starts_with('-') => input = Some(PathBuf::from(a)),
            _ => {
                let usage = "INPUT.glb --out OUT.pak [--bake preview|final] [--json]";
                return Err(unknown_flag(a, &["--out", "--bake", "--json"], usage));
            }
        }
    }
    let input = input.ok_or_else(|| arg_err(error::MISSING_VALUE, "pack", "no file", "INPUT.glb"))?;
    let out = out.ok_or_else(|| arg_err(error::MISSING_VALUE, "--out", "absent", "required, a .pak path"))?;
    let same = |p: &Path| std::fs::canonicalize(p).ok();
    if out == input || same(&out).is_some_and(|o| Some(o) == same(&input)) {
        return Err(arg_err(error::BAD_VALUE, "--out", out.display().to_string(), "a path other than the input"));
    }
    Ok(Command::Pack { input, out, bake, json })
}

pub(super) fn parse_check(it: &mut std::slice::Iter<'_, String>) -> Result<Command, EngineError> {
    let (mut paths, mut json) = (Vec::new(), false);
    for a in it {
        match a.as_str() {
            "--json" => json = true,
            _ if !a.starts_with('-') => paths.push(PathBuf::from(a)),
            _ => return Err(unknown_flag(a, &["--json"], "PATH... [--json]")),
        }
    }
    if paths.is_empty() {
        return Err(arg_err(error::MISSING_VALUE, "check", "no path", "one or more files or folders"));
    }
    Ok(Command::Check { paths, json })
}

/// `Ok` when there are none.
pub(super) fn fail(errors: Vec<EngineError>) -> Result<(), Errors> {
    if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
}

pub(super) fn pack(
    input: &Path,
    out: &Path,
    quality: Option<Bake>,
    json: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), Errors> {
    let start = Instant::now();
    let settings = quality.map(|q| match q {
        Bake::Preview => bake::Settings::preview(),
        Bake::Final => bake::Settings::final_quality(),
    });
    let report = story_engine_pack::pack(input, out, settings);
    let seconds = start.elapsed().as_secs_f64();
    if json {
        let mut v = report.to_json();
        v["output"] = out.display().to_string().into();
        v["seconds"] = seconds.into();
        say(&serde_json::to_string_pretty(&v).expect("json"));
    } else if report.ok() {
        say(&format!("{report}\nwrote {} in {seconds:.2} s", out.display()));
    }
    fail(report.errors)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Model,
    Character,
    Story,
    Items,
    Explosives,
    Vehicles,
    Npcs,
    Effect,
    Input,
    Budgets,
    AssetProfile,
    Stage,
    Sounds,
    Table,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Model => "models",
            Kind::Character => "characters",
            Kind::Story => "story",
            Kind::Items => "items",
            Kind::Explosives => "explosives",
            Kind::Vehicles => "vehicles",
            Kind::Npcs => "npcs",
            Kind::Effect => "effects",
            Kind::Input => "input",
            Kind::Budgets => "budgets",
            Kind::AssetProfile => "asset profiles",
            Kind::Stage => "stages",
            Kind::Sounds => "sounds",
            Kind::Table => "tables",
        }
    }
}

fn folder(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

/// The layout rule of docs/ai/assets.md. `path` is canonical. Returns the kind and, for data that is
/// loaded as a whole folder, that folder; otherwise the file itself.
fn classify(path: &Path) -> Option<(Kind, PathBuf)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "glb" || ext == "gltf" {
        return Some((Kind::Model, path.into()));
    }
    if ext != "ron" {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let dir = path.parent()?;
    let file = |k| Some((k, path.to_path_buf()));
    let whole = |k, d: &Path| Some((k, d.to_path_buf()));
    if name == story_engine_pack::profile::FILE {
        return file(Kind::AssetProfile);
    }
    if name == "budgets.ron" {
        return file(Kind::Budgets);
    }
    if name == "stage.ron" {
        return file(Kind::Stage);
    }
    if name == "sounds.ron" {
        return whole(Kind::Sounds, dir);
    }
    if matches!(name, "input.ron" | "bindings.ron" | "menu.ron") || name.ends_with(".input.ron") {
        return file(Kind::Input);
    }
    if matches!(folder(dir), "lang" | "play") {
        return whole(Kind::Story, dir.parent()?);
    }
    if dir.join("lang").is_dir() || name == "story.ron" {
        return whole(Kind::Story, dir);
    }
    match folder(dir) {
        "items" => whole(Kind::Items, dir),
        "explosives" => whole(Kind::Explosives, dir),
        "vehicles" => whole(Kind::Vehicles, dir),
        "npcs" => whole(Kind::Npcs, dir),
        "effects" => file(Kind::Effect),
        "tables" => file(Kind::Table),
        "characters" => file(Kind::Character),
        "input" => file(Kind::Input),
        _ if dir.join("points.ron").is_file() => whole(Kind::Npcs, dir),
        _ => None,
    }
}

#[derive(Default)]
struct Run {
    errors: Vec<EngineError>,
    warnings: Vec<EngineError>,
    checked: BTreeMap<&'static str, usize>,
    not_checked: BTreeSet<String>,
    /// (kind, unit) -> path as the user would write it.
    units: BTreeMap<(Kind, PathBuf), PathBuf>,
    seen: BTreeSet<PathBuf>,
}

fn path_error(path: &Path, e: std::io::Error) -> EngineError {
    EngineError::new(error::CHECK_PATH, path.display().to_string(), e.to_string(), "an existing, readable path")
}

impl Run {
    fn add(&mut self, path: &Path, named: bool) {
        let full = match std::fs::canonicalize(path) {
            Ok(f) => f,
            Err(e) => return self.errors.push(path_error(path, e)),
        };
        if full.is_dir() {
            // Canonical paths stop symlink loops.
            if !self.seen.insert(full) {
                return;
            }
            let entries = std::fs::read_dir(path).and_then(|d| d.map(|e| e.map(|e| e.path())).collect());
            let mut entries: Vec<PathBuf> = match entries {
                Ok(v) => v,
                Err(e) => return self.errors.push(path_error(path, e)),
            };
            entries.sort();
            for p in entries {
                let name = folder(&p);
                if !name.starts_with('.') && !(p.is_dir() && name == "target") {
                    self.add(&p, false);
                }
            }
            return;
        }
        if !self.seen.insert(full.clone()) {
            return;
        }
        match classify(&full) {
            Some((kind, unit)) => {
                // Keep error subjects as short as what the user typed.
                let shown = if unit == full { path.to_path_buf() } else { shown_dir(path, &full, &unit) };
                *self.checked.entry(kind.label()).or_default() += 1;
                self.units.entry((kind, unit)).or_insert(shown);
            }
            None if named || path.extension().is_some_and(|x| x == "ron") => {
                let limit = "a name or folder listed in docs/ai/assets.md";
                let e = EngineError::new(error::CHECK_UNRECOGNISED, path.display().to_string(), "not checked", limit);
                if named { self.errors.push(e) } else { self.warnings.push(e) }
            }
            None => {}
        }
    }

    fn of(&self, kind: Kind) -> Vec<PathBuf> {
        self.units.iter().filter(|u| u.0.0 == kind).map(|u| u.1.clone()).collect()
    }
}

fn shown_dir(path: &Path, full: &Path, unit: &Path) -> PathBuf {
    let up = full.strip_prefix(unit).map_or(0, |r| r.components().count());
    match path.ancestors().nth(up) {
        Some(p) if !p.as_os_str().is_empty() => p.into(),
        _ => unit.into(),
    }
}

/// Runs a reader, adding each unregistered outside name it reports to `learn`, until none is new.
/// The errors of the last run are what is really wrong.
fn learning<N>(
    names: &mut N,
    mut read: impl FnMut(&N) -> Option<Errors>,
    mut learn: impl FnMut(&mut N, &EngineError) -> bool,
) -> Vec<EngineError> {
    loop {
        let Some(errors) = read(names) else { return Vec::new() };
        let mut new = false;
        for e in errors.iter() {
            new |= learn(names, e);
        }
        if !new {
            return errors.0;
        }
    }
}

/// The last word of an error subject, `<file> <field>`.
fn field(e: &EngineError) -> &str {
    e.subject.rsplit(' ').next().unwrap_or("")
}

/// Stands in for the clip length when no model gives one: the longest an item accepts.
const UNKNOWN_SECONDS: f64 = 60.0;

/// (action name, seconds, markers)
type ActionList = Vec<(String, f32, Markers)>;

struct Actions {
    /// (character file stem, its actions)
    characters: Vec<(String, ActionList)>,
}

fn characters(run: &mut Run) -> Actions {
    let mut lengths = BTreeMap::<String, f64>::new();
    for path in run.of(Kind::Model) {
        let report = story_engine_pack::check(&path);
        run.warnings.extend(report.warnings);
        run.errors.extend(report.errors);
        let mut ignored = Report::default();
        for clip in story_engine_pack::source::read(&path, &mut ignored).into_iter().flat_map(|m| m.clips) {
            let end = clip.channels.iter().filter_map(|c| c.times.last()).fold(0.0f32, |a, &b| a.max(b));
            lengths.insert(clip.name, f64::from(end));
        }
    }
    let mut out = Actions { characters: Vec::new() };
    let files = run.of(Kind::Character);
    if files.is_empty() {
        return out;
    }
    let root =
        Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: glam::Mat4::IDENTITY };
    let rig = Skeleton::new(vec![root], Vec::new()).expect("one bone");
    let empty = [Tracks { translation: Vec::new(), rotation: Vec::new(), scale: Vec::new() }];
    let from_models = !lengths.is_empty();
    if !from_models {
        run.not_checked.insert("character clip names and event times (no .glb with animations among the paths)".into());
    }
    run.not_checked.insert("character event names (the game supplies the list)".into());
    for path in files {
        let label = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                run.errors.push(EngineError::new(error::ANIM_FILE, label, e.to_string(), "readable RON"));
                continue;
            }
        };
        // Clips and events live as long as this file's parse; learn their names, then parse.
        let mut names = (lengths.clone(), BTreeSet::<String>::new());
        let mut actions = Vec::new();
        let errors = learning(
            &mut names,
            |(clips, events)| {
                let built: Vec<(&str, Clip)> = clips
                    .iter()
                    .map(|(n, &s)| (n.as_str(), Clip::new(&rig, s.max(1e-3), &empty).expect("empty clip")))
                    .collect();
                let refs: Vec<(&str, &Clip)> = built.iter().map(|c| (c.0, &c.1)).collect();
                let events: Vec<&str> = events.iter().map(String::as_str).collect();
                match Character::parse(&label, &text, &refs, &events) {
                    Ok(c) => {
                        actions = c
                            .actions()
                            .iter()
                            .map(|a| {
                                let markers = c.clip_info(a.name(), &events).map_or(Markers::NONE, |i| i.markers);
                                (a.name().to_owned(), a.seconds(), markers)
                            })
                            .collect();
                        None
                    }
                    Err(e) => Some(e),
                }
            },
            |(clips, events), e| {
                // The reader reports an unknown clip and an unknown event alike, so learn both.
                if e.info.code != error::ANIM_NAME.code {
                    return false;
                }
                let new = events.insert(e.measured.clone());
                let new_clip = !from_models && clips.insert(e.measured.clone(), UNKNOWN_SECONDS).is_none();
                new || new_clip
            },
        );
        run.errors.extend(errors);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        out.characters.push((stem, actions));
    }
    out
}

/// A game's own tables: only the game knows their fields.
fn tables(run: &mut Run) {
    for path in run.of(Kind::Table) {
        run.not_checked.insert(format!("{} (the game's own table)", path.display()));
    }
}

/// Names of the level spawns in the models of this run.
fn spawn_names(run: &Run) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for path in run.of(Kind::Model) {
        if let Some(p) = story_engine_pack::build(&path, false).0 {
            names.extend(p.volumes.iter().filter(|v| v.kind == 1).map(|v| p.name(v.name).to_owned()));
        }
    }
    names
}

fn npcs(run: &mut Run, known: &Actions) {
    let spawns = if run.of(Kind::Npcs).is_empty() { BTreeSet::new() } else { spawn_names(run) };
    for dir in run.of(Kind::Npcs) {
        let have = !known.characters.is_empty();
        run.not_checked.insert("npc noise names (the game supplies the list)".into());
        if !have {
            run.not_checked.insert("npc character and action names (no characters/*.ron among the paths)".into());
        }
        let levels = !spawns.is_empty();
        if !levels {
            run.not_checked.insert("npc points without `at` (no .glb with spawns among the paths)".into());
        }
        // (characters, actions of learnt characters, noises, level spawns)
        let mut names: [BTreeSet<String>; 4] = Default::default();
        names[3] = spawns.clone();
        let errors = learning(
            &mut names,
            |[chars, actions, noises, spawns]| {
                let learnt: Vec<(&str, f32)> = actions.iter().map(|a| (a.as_str(), 1.0)).collect();
                let real: Vec<Vec<(&str, f32)>> =
                    known.characters.iter().map(|c| c.1.iter().map(|a| (a.0.as_str(), a.1)).collect()).collect();
                let characters: Vec<CharacterNames> = if have {
                    let pairs = known.characters.iter().zip(&real);
                    pairs.map(|(c, a)| CharacterNames { name: &c.0, actions: a }).collect()
                } else {
                    chars.iter().map(|c| CharacterNames { name: c, actions: &learnt }).collect()
                };
                let noises: Vec<&str> = noises.iter().map(String::as_str).collect();
                let spawns: Vec<(&str, glam::Vec3)> = spawns.iter().map(|s| (s.as_str(), glam::Vec3::ZERO)).collect();
                let names = Names { characters: &characters, noises: &noises, ..Names::NONE };
                NpcSet::load_dir(&dir, &names, &spawns).err()
            },
            |[chars, actions, noises, spawns], e| {
                if e.info.code != error::NPC_UNKNOWN_NAME.code {
                    return false;
                }
                let set = match field(e) {
                    "reactions.on" => noises,
                    "points" if !levels => spawns,
                    "character" if !have => chars,
                    f if !have && (f.starts_with("actions.") || f == "reactions.do") => actions,
                    _ => return false,
                };
                set.insert(e.measured.clone())
            },
        );
        run.errors.extend(errors);
    }
}

fn items(run: &mut Run, known: &Actions) {
    for dir in run.of(Kind::Items) {
        let have = !known.characters.is_empty();
        run.not_checked
            .insert("item model, socket, sound, damage kind and event names (the game supplies the lists)".into());
        if !have {
            run.not_checked.insert("item clip names, lengths and markers (no characters/*.ron among the paths)".into());
        }
        let mut names: [BTreeSet<String>; 6] = Default::default();
        const FIELDS: [&str; 6] = ["model", "socket", "sounds", "clips", "kind", "use"];
        let errors = learning(
            &mut names,
            |names| {
                let list = |i: usize| names[i].iter().map(String::as_str).collect::<Vec<_>>();
                let (models, sockets, sounds, kinds, events) = (list(0), list(1), list(2), list(4), list(5));
                let clips: Vec<ClipInfo> = if have {
                    let all = known.characters.iter().flat_map(|c| &c.1);
                    all.map(|a| ClipInfo { name: &a.0, seconds: a.1, markers: a.2 }).collect()
                } else {
                    let seconds = UNKNOWN_SECONDS as f32;
                    list(3).into_iter().map(|name| ClipInfo { name, seconds, markers: Markers::NONE }).collect()
                };
                let names = Names {
                    models: &models,
                    sockets: &sockets,
                    sounds: &sounds,
                    clips: &clips,
                    kinds: &kinds,
                    events: &events,
                    ..Names::NONE
                };
                ItemSet::load_dir(&dir, &names).err()
            },
            |names, e| {
                if e.info.code != error::ITEM_UNKNOWN_NAME.code {
                    return false;
                }
                match FIELDS.iter().position(|f| *f == field(e)) {
                    Some(3) if have => false,
                    Some(i) => names[i].insert(e.measured.clone()),
                    None => false,
                }
            },
        );
        run.errors.extend(errors);
    }
}

fn explosives(run: &mut Run) {
    // Particle effects are files, so their names are known when the run includes them.
    let effects: Vec<String> =
        run.of(Kind::Effect).iter().map(|p| p.file_stem().unwrap_or_default().to_string_lossy().into_owned()).collect();
    for dir in run.of(Kind::Explosives) {
        run.not_checked.insert("explosive damage kind, sound and event names (the game supplies the lists)".into());
        let have = !effects.is_empty();
        if !have {
            run.not_checked.insert("explosive effect names (no effects/*.ron among the paths)".into());
        }
        let mut names: [BTreeSet<String>; 4] = Default::default();
        names[1].extend(effects.iter().cloned());
        const FIELDS: [&str; 4] = ["kind", "effect", "sound", "triggers.Event"];
        let errors = learning(
            &mut names,
            |names| {
                let [kinds, effects, sounds, events] =
                    names.each_ref().map(|n| n.iter().map(String::as_str).collect::<Vec<_>>());
                let names = Names { kinds: &kinds, effects: &effects, sounds: &sounds, events: &events, ..Names::NONE };
                ExplosiveSet::load_dir(&dir, &names).err()
            },
            |names, e| {
                if e.info.code != error::EXPLOSIVE_UNKNOWN_NAME.code {
                    return false;
                }
                match FIELDS.iter().position(|f| *f == field(e)) {
                    Some(1) if have => false,
                    Some(i) => names[i].insert(e.measured.clone()),
                    None => false,
                }
            },
        );
        run.errors.extend(errors);
    }
}

fn story(run: &mut Run) {
    for dir in run.of(Kind::Story) {
        if let Err(Errors(e)) = Story::load_dir(&dir) {
            run.errors.extend(e);
            continue;
        }
        let Ok(scripts) = std::fs::read_dir(dir.join("play")) else { continue };
        let mut scripts: Vec<PathBuf> = scripts.flatten().map(|e| e.path()).collect();
        scripts.sort();
        for path in scripts.iter().filter(|p| p.extension().is_some_and(|x| x == "ron")) {
            let result =
                std::fs::read_to_string(path).map_err(|e| Errors::from(path_error(path, e))).and_then(|text| {
                    let mut story = Story::load_dir(&dir)?;
                    play(&mut story, &text)
                });
            if let Err(errors) = result {
                run.errors.extend(errors.into_iter().map(|mut e| {
                    e.subject = format!("{}: {}", path.display(), e.subject);
                    e
                }));
            }
        }
    }
}

fn vehicles(run: &mut Run) {
    for dir in run.of(Kind::Vehicles) {
        run.not_checked.insert("vehicle model, sound and part names (the game supplies the lists)".into());
        let mut names: [BTreeSet<String>; 3] = Default::default();
        let errors = learning(
            &mut names,
            |names| {
                let [models, sounds, parts] =
                    names.each_ref().map(|n| n.iter().map(String::as_str).collect::<Vec<_>>());
                let names = Names { models: &models, sounds: &sounds, parts: &parts, ..Names::NONE };
                VehicleSet::load_dir(&dir, &names).err()
            },
            |names, e| {
                if e.info.code != error::VEHICLE_UNKNOWN_NAME.code {
                    return false;
                }
                let list = match field(e).split('.').next() {
                    Some("sounds") => 1,
                    Some("parts") => 2,
                    _ => 0,
                };
                names[list].insert(e.measured.clone())
            },
        );
        run.errors.extend(errors);
    }
}

/// An empty scheduler knows no system, so the reader stops at the first name: syntax is all it judges.
fn budgets(run: &mut Run) {
    for path in run.of(Kind::Budgets) {
        run.not_checked.insert("budgets.ron system names and values (the game registers the systems)".into());
        if let Err(e) = Scheduler::<()>::new().load_budgets_file(&path)
            && e.info.code != error::BUDGET_UNKNOWN_SYSTEM.code
        {
            run.errors.push(e);
        }
    }
}

pub(super) fn check(paths: &[PathBuf], json: bool, say: &mut impl FnMut(&str)) -> Result<(), Errors> {
    let mut run = Run::default();
    for p in paths {
        run.add(p, true);
    }
    let known = characters(&mut run);
    story(&mut run);
    items(&mut run, &known);
    explosives(&mut run);
    vehicles(&mut run);
    npcs(&mut run, &known);
    tables(&mut run);
    for path in run.of(Kind::Effect) {
        run.errors.extend(Effect::load(&path).err().into_iter().flatten());
    }
    for path in run.of(Kind::Input) {
        run.errors.extend(ActionMap::load(&path).err());
    }
    for path in run.of(Kind::Stage) {
        run.not_checked.insert("stage.ron names of models, items, spawns and materials (the game loads them)".into());
        match StageDef::load(&path) {
            Ok(def) if def.credits.author.trim().is_empty() || def.credits.game.trim().is_empty() => {
                let at = path.display().to_string();
                let need = "credits: (game: \"..\", author: \"..\")";
                run.warnings.push(EngineError::new(error::CHECK_NO_CREDITS, at, "no game or author", need));
            }
            Ok(_) => {}
            Err(errors) => run.errors.extend(errors),
        }
    }
    // With the recordings in `sounds/` beside it.
    for path in run.of(Kind::Sounds) {
        run.errors.extend(SoundSet::load(&path).err().into_iter().flatten());
    }
    budgets(&mut run);
    for (kind, path) in run.units.keys() {
        if *kind != Kind::AssetProfile {
            continue;
        }
        run.errors.extend(story_engine_pack::profile::Profile::read(path).err());
    }
    let mut seen = std::collections::BTreeSet::new();
    run.errors.retain(|e| e.info.code != error::ASSET_PROFILE.code || seen.insert(e.subject.clone()));

    let files: usize = run.checked.values().sum();
    if json {
        let list = |l: &[EngineError]| {
            let one = |e: &EngineError| {
                serde_json::json!({"code": e.info.code, "name": e.info.name, "subject": e.subject,
                    "measured": e.measured, "limit": e.limit, "fix": e.info.fix})
            };
            l.iter().map(one).collect::<Vec<_>>()
        };
        let v = serde_json::json!({"ok": run.errors.is_empty(), "files": files, "checked": run.checked,
            "errors": list(&run.errors), "warnings": list(&run.warnings), "not_checked": run.not_checked});
        say(&serde_json::to_string_pretty(&v).expect("json"));
    } else {
        for w in &run.warnings {
            say(&w.to_string());
        }
        let kinds: Vec<String> = run.checked.iter().map(|(k, n)| format!("{k} {n}")).collect();
        say(&format!(
            "checked {files} files ({}): {} errors, {} warnings",
            kinds.join(", "),
            run.errors.len(),
            run.warnings.len()
        ));
        for n in &run.not_checked {
            say(&format!("not checked: {n}"));
        }
    }
    fail(run.errors)
}
