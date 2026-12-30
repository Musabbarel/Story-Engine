//! Asset pipeline: glTF/GLB in, one binary package out. See docs/ai/assets.md.
//!
//! Steps: [`source::read`] → [`checks::run`] → [`geom::build`] → [`tex::build`] →
//! [`Package::save`]. [`check`] and [`pack`] run them for the CLI.

pub mod bake;
#[doc(hidden)]
pub mod checks;
mod dress;
pub mod fracture;
#[doc(hidden)]
pub mod geom;
pub mod package;
pub mod profile;
#[doc(hidden)]
pub mod source;
#[doc(hidden)]
pub mod tex;

use std::fmt;
use std::path::{Path, PathBuf};

use story_engine::core::error::{EngineError, ErrorInfo, Errors};

pub use package::Package;

/// Numbers about one run, for the CLI report.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub objects: usize,
    pub meshes: usize,
    pub instances: usize,
    /// Triangles in the scene, every instance counted.
    pub triangles: u64,
    pub vertices_in: usize,
    pub vertices_out: usize,
    /// Average vertex cache misses per triangle (16-entry FIFO), before and after ordering.
    pub acmr_before: f64,
    pub acmr_after: f64,
    pub max_normal_error_deg: f32,
    pub max_uv_error: f32,
    pub max_uv2_error: f32,
    /// (name, format, width, height, PSNR in dB of the top mip)
    pub textures: Vec<(String, &'static str, u32, u32, f64)>,
    /// Object, pieces, triangles, welded positions, maximum relative hull volume error.
    pub fractures: Vec<(String, usize, usize, usize, f32)>,
    /// Total offline fracture time, excluded from deterministic reports.
    pub fracture_time: std::time::Duration,
    pub package_bytes: usize,
}

/// Every problem of one run, not only the first.
#[derive(Default)]
pub struct Report {
    pub profile: profile::Profile,
    pub file: String,
    pub errors: Vec<EngineError>,
    pub warnings: Vec<EngineError>,
    pub stats: Stats,
}

impl Report {
    fn for_model(input: &Path) -> Self {
        let mut report = Self { file: input.display().to_string(), ..Self::default() };
        match profile::Profile::for_model(input) {
            Ok(profile) => report.profile = profile,
            Err(e) => report.errors.push(e),
        }
        report
    }

    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    fn entry(&self, info: &'static ErrorInfo, object: &str, measured: String, limit: String) -> EngineError {
        let subject = if object.is_empty() { self.file.clone() } else { format!("{}: {object}", self.file) };
        EngineError::new(info, subject, measured, format!("{limit} [profile: {}]", self.profile.name()))
    }

    pub(crate) fn error(
        &mut self,
        info: &'static ErrorInfo,
        object: &str,
        measured: impl Into<String>,
        limit: impl Into<String>,
    ) {
        let e = self.entry(info, object, measured.into(), limit.into());
        self.errors.push(e);
    }

    pub(crate) fn warn(
        &mut self,
        info: &'static ErrorInfo,
        object: &str,
        measured: impl Into<String>,
        limit: impl Into<String>,
    ) {
        let e = self.entry(info, object, measured.into(), limit.into());
        self.warnings.push(e);
    }

    pub fn to_json(&self) -> serde_json::Value {
        let list = |l: &[EngineError]| {
            l.iter()
                .map(|e| {
                    serde_json::json!({"code": e.info.code, "name": e.info.name, "subject": e.subject,
                        "measured": e.measured, "limit": e.limit, "fix": e.info.fix})
                })
                .collect::<Vec<_>>()
        };
        let s = &self.stats;
        let textures: Vec<_> = s
            .textures
            .iter()
            .map(|t| serde_json::json!({"name": t.0, "format": t.1, "width": t.2, "height": t.3, "psnr_db": t.4}))
            .collect();
        serde_json::json!({
            "file": self.file, "ok": self.ok(), "errors": list(&self.errors), "warnings": list(&self.warnings),
            "stats": {"objects": s.objects, "meshes": s.meshes, "instances": s.instances, "triangles": s.triangles,
                "vertices_in": s.vertices_in, "vertices_out": s.vertices_out, "acmr_before": s.acmr_before,
                "acmr_after": s.acmr_after, "max_normal_error_deg": s.max_normal_error_deg,
                "max_uv_error": s.max_uv_error, "max_uv2_error": s.max_uv2_error,
                "fractures":s.fractures,"textures": textures, "package_bytes": s.package_bytes}
        })
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for e in self.errors.iter().chain(&self.warnings) {
            writeln!(f, "{e}")?;
        }
        let s = &self.stats;
        writeln!(f, "{}: {} errors, {} warnings", self.file, self.errors.len(), self.warnings.len())?;
        writeln!(
            f,
            "objects {}  meshes {}  instances {}  triangles {}  vertices {} -> {}  acmr {:.2} -> {:.2}",
            s.objects, s.meshes, s.instances, s.triangles, s.vertices_in, s.vertices_out, s.acmr_before, s.acmr_after
        )?;
        writeln!(
            f,
            "max error: normal {:.2} deg, uv {:.6}, uv2 {:.6}",
            s.max_normal_error_deg, s.max_uv_error, s.max_uv2_error
        )?;
        for t in &s.textures {
            writeln!(f, "texture {}  {} {}x{}  psnr {:.1} dB", t.0, t.1, t.2, t.3, t.4)?;
        }
        for (name, p, t, w, h) in &s.fractures {
            writeln!(f, "fracture {name}  pieces {p}  triangles {t}  welded {w}  max hull error {:.4}%", h * 100.)?;
        }
        write!(f, "package {} bytes", s.package_bytes)
    }
}

/// Reads and builds everything in memory. `None` when the report has errors.
pub fn build(input: &Path, encode_textures: bool) -> (Option<Package>, Report) {
    build_with(input, encode_textures, false)
}

/// For looking at a file: every node keeps a mesh of its own, and breakables are not cut. Only mirrored static nodes
/// are still merged, because a mesh cannot be placed with a negative scale.
#[doc(hidden)]
pub fn build_separate(input: &Path) -> (Option<Package>, Report) {
    build_with(input, true, true)
}

fn build_with(input: &Path, encode_textures: bool, separate: bool) -> (Option<Package>, Report) {
    let mut report = Report::for_model(input);
    let Some(mut model) = source::read(input, &mut report) else { return (None, report) };
    dress::apply(&mut model, &mut report);
    checks::run(&model, &mut report);
    if separate {
        for n in &mut model.nodes {
            n.extras.insert("breakable".into(), false.into());
            if n.world.determinant() > 0.0 {
                n.extras.insert("light_static".into(), false.into());
            }
        }
    }
    let mut package = Package::default();
    geom::build(&model, &mut package, &mut report);
    if encode_textures {
        tex::build(&model, &mut package, &mut report);
    } else {
        tex::check(&model, &mut report);
        tex::materials(&model, &mut package, &[]);
    }
    if report.ok() && !package.breakables.is_empty() {
        let start = std::time::Instant::now();
        fracture::build(&model, &mut package, &mut report);
        report.stats.fracture_time = start.elapsed();
    }
    (report.ok().then_some(package), report)
}

/// The package of `glb` with its textures, kept in the file `pak`: packs and writes only when the model, an image or
/// `.bin` beside it or its `asset-profile.ron` is newer than `pak`, or `pak` is of another package version. Then load it
/// with `Renderer::load_level(pak)`. `bake` adds static light; unchanged zones come from the old `pak`. Delete `pak`
/// after changing the bake settings. On errors the old `pak` stays.
pub fn cached(glb: &Path, pak: &Path, bake: Option<bake::Settings>) -> Result<Package, Errors> {
    let changed = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    let old = Package::load(pak).ok();
    let newest = sources(glb).iter().filter_map(|p| changed(p)).max();
    let fresh = glb.exists() && newest < changed(pak);
    if let Some(p) = old.as_ref().filter(|p| fresh && p.lighting.is_empty() == bake.is_none()) {
        return Ok(p.clone());
    }
    let (package, report) = match bake {
        Some(settings) => bake::build(glb, settings, old.as_ref()),
        None => build(glb, true),
    };
    let package = package.ok_or(Errors(report.errors))?;
    if let Some(dir) = pak.parent() {
        // A failure shows as the error of `save`.
        let _ = std::fs::create_dir_all(dir);
    }
    package.save(pak)?;
    Ok(package)
}

/// [`cached`] for every `.glb` in `models`: `name.glb` goes to `paks/name.pak`, as `story_engine::fps::Stage::load`
/// wants them. `level` is the name of the model with static light and how to bake it. The error has the problems of
/// all models.
pub fn cached_dir(models: &Path, paks: &Path, level: Option<(&str, bake::Settings)>) -> Result<(), Errors> {
    // Two threads of one program, such as its tests, would write the same file.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let unreadable = |e: std::io::Error| {
        story_engine::fps::level::fail(models.display().to_string(), e.to_string(), "a folder of .glb files")
    };
    let mut files: Vec<PathBuf> = models.read_dir().map_err(unreadable)?.flatten().map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "glb"));
    files.sort_unstable();
    let mut errors = Vec::new();
    for glb in files {
        let name = glb.file_stem().unwrap_or_default().to_string_lossy();
        let bake = level.as_ref().filter(|l| l.0 == name).map(|l| l.1);
        if let Err(e) = cached(&glb, &paks.join(format!("{name}.pak")), bake) {
            errors.extend(e);
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(Errors(errors)) }
}

/// The model and the files beside it that it may be made of.
fn sources(glb: &Path) -> Vec<PathBuf> {
    let Ok(glb) = glb.canonicalize() else { return Vec::new() };
    let part = |p: &PathBuf| p.extension().is_some_and(|e| ["png", "jpg", "jpeg", "bin"].iter().any(|x| e == *x));
    let beside = glb.parent().and_then(|d| d.read_dir().ok()).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<PathBuf> = beside.filter(part).collect();
    all.extend(glb.ancestors().skip(1).map(|d| d.join(profile::FILE)).find(|p| p.exists()));
    all.push(glb);
    all
}

/// `story-engine check`: all errors and warnings, nothing written, textures not encoded.
pub fn check(input: &Path) -> Report {
    build(input, false).1
}

/// `story-engine pack`: writes `output` only when there are no errors. For the numbers of the report; a game wants
/// [`cached`]. `bake` adds static light and takes unchanged zones from the old `output`.
pub fn pack(input: &Path, output: &Path, bake: Option<bake::Settings>) -> Report {
    let (package, mut report) = match bake {
        // A missing or damaged old package only means there is nothing to reuse.
        Some(settings) => bake::build(input, settings, Package::load(output).ok().as_ref()),
        None => build(input, true),
    };
    if let Some(p) = package {
        match p.save(output) {
            Ok(bytes) => report.stats.package_bytes = bytes,
            Err(e) => report.errors.push(e),
        }
    }
    report
}
