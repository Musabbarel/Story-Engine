//! Material shaders written by game authors: compiled ahead of time, loaded at startup.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::core::error::{self, EngineError};
use crate::render::pipeline::fnv1a64;

/// Custom shaders per renderer.
pub const MAX_CUSTOM_SHADERS: usize = 8;
/// `tex` calls per pixel that one custom shader may make.
pub const MAX_TEXTURE_READS: usize = 8;

/// A compiled material function. See docs/ai/materials.md.
#[derive(Clone, Debug)]
pub struct CustomShader {
    name: String,
    spirv: Vec<u8>,
    /// The function writes `alpha`, so holes are possible.
    pub(crate) has_alpha: bool,
}

/// Everything the material function is compiled together with.
const ENGINE_SOURCES: [(&str, &str); 6] = [
    ("forward.frag", include_str!("../../shaders/forward.frag")),
    // Not included, but its outputs must match.
    ("forward.vert", include_str!("../../shaders/forward.vert")),
    ("vertex.glsl", include_str!("../../shaders/vertex.glsl")),
    ("common.glsl", include_str!("../../shaders/common.glsl")),
    ("textures.glsl", include_str!("../../shaders/textures.glsl")),
    ("sky.glsl", include_str!("../../shaders/sky.glsl")),
];
const MAGIC: &[u8; 8] = b"ANGSH001";

/// Changes with the engine's shader code, because compiled shaders contain it.
fn engine_version() -> u64 {
    ENGINE_SOURCES.iter().fold(0, |h, (_, text)| h.rotate_left(1) ^ fnv1a64(text.as_bytes()))
}

impl CustomShader {
    /// Compiled by build.rs together with the engine.
    pub(crate) fn built_in(name: &str, spirv: &[u8]) -> Self {
        Self { name: name.into(), spirv: spirv.to_vec(), has_alpha: false }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn spirv(&self) -> &[u8] {
        &self.spirv
    }

    /// Compiles a GLSL material function with `glslc`. For tools and build steps, not for the running game.
    /// The shader is named after the file.
    pub fn compile(path: &Path) -> Result<Self, EngineError> {
        let shown = path.display().to_string();
        let source = std::fs::read_to_string(path).map_err(|e| {
            EngineError::new(error::SHADER_COMPILE_FAILED, &shown, e.to_string(), "a readable GLSL file")
        })?;
        let code = strip_comments(&source);
        for (i, line) in code.lines().enumerate() {
            if let Some(word) = words(line).find(|w| ["for", "while", "do"].contains(w)) {
                let limit = "no loops: write the steps out, so that the cost is known";
                let at = format!("{shown}:{}", i + 1);
                return Err(EngineError::new(error::SHADER_LIMIT_EXCEEDED, at, format!("`{word}` loop"), limit));
            }
        }
        // The line directive makes compiler messages name the author's file.
        let quoted = shown.replace('\\', "/").replace('"', "'");
        let spirv = run_glslc(&format!("#line 1 \"{quoted}\"\n{source}"), &shown)?;
        let empty = run_glslc("void material(in MaterialIn m, inout MaterialOut o) {}", &shown)?;
        let reads = texture_reads(&spirv).saturating_sub(texture_reads(&empty));
        if reads > MAX_TEXTURE_READS {
            let limit = format!("{MAX_TEXTURE_READS} texture reads");
            return Err(EngineError::new(
                error::SHADER_LIMIT_EXCEEDED,
                shown.clone(),
                format!("{reads} texture reads"),
                limit,
            ));
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self { name, spirv, has_alpha: words(&code).any(|w| w == "alpha") })
    }

    pub fn save(&self, path: &Path) -> Result<(), EngineError> {
        let version = engine_version().to_le_bytes();
        let body = [&[u8::from(self.has_alpha)], self.spirv.as_slice()].concat();
        let file = [MAGIC.as_slice(), &version, &fnv1a64(&body).to_le_bytes(), &body].concat();
        std::fs::write(path, file).map_err(|e| {
            EngineError::new(error::SHADER_FILE_INVALID, path.display().to_string(), e.to_string(), "a writable path")
        })
    }

    /// Reads a file made by `save` or `story-engine shader`. The shader is named after the file.
    pub fn load(path: &Path) -> Result<Self, EngineError> {
        let bad = |what: String, limit: &str| {
            EngineError::new(error::SHADER_FILE_INVALID, path.display().to_string(), what, limit)
        };
        let file = std::fs::read(path).map_err(|e| bad(e.to_string(), "a readable file"))?;
        let parts = file.strip_prefix(MAGIC).and_then(|r| {
            let (version, r) = r.split_first_chunk::<8>()?;
            let (hash, body) = r.split_first_chunk::<8>()?;
            Some((u64::from_le_bytes(*version), u64::from_le_bytes(*hash), body))
        });
        let (version, hash, body) =
            parts.ok_or_else(|| bad("not a compiled shader".into(), "made by `story-engine shader`"))?;
        if version != engine_version() {
            return Err(bad("compiled for another engine version".into(), "compiled with this engine"));
        }
        let (Some((&alpha, spirv)), true) = (body.split_first(), fnv1a64(body) == hash) else {
            return Err(bad("damaged file".into(), "an intact file"));
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self { name, spirv: spirv.to_vec(), has_alpha: alpha != 0 })
    }
}

/// Replaces comments with spaces and keeps the line breaks.
fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find("//").into_iter().chain(rest.find("/*")).min() {
        out.push_str(&rest[..at]);
        let comment = &rest[at..];
        let end = if comment.starts_with("//") {
            comment.find('\n').unwrap_or(comment.len())
        } else {
            comment[2..].find("*/").map_or(comment.len(), |i| i + 4)
        };
        out.push(' ');
        out.extend(comment[..end].chars().filter(|&c| c == '\n'));
        rest = &comment[end..];
    }
    out + rest
}

fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| !w.is_empty())
}

/// Image reading instructions in optimized SPIR-V, where all functions are inlined.
fn texture_reads(spirv: &[u8]) -> usize {
    let mut code = spirv.as_chunks::<4>().0[5..].iter().map(|&w| u32::from_le_bytes(w));
    let mut count = 0;
    while let Some(word) = code.next() {
        // OpImageSampleImplicitLod to OpImageDrefGather.
        count += usize::from((87..=97).contains(&(word & 0xFFFF)));
        let operands = (word >> 16).saturating_sub(1);
        (0..operands).for_each(|_| _ = code.next());
    }
    count
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_glslc(material: &str, shown: &str) -> Result<Vec<u8>, EngineError> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let fail = |at: String, what: String, limit: &str| EngineError::new(error::SHADER_COMPILE_FAILED, at, what, limit);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = TempDir(std::env::temp_dir().join(format!("story_engine_shader_{}_{n}", std::process::id())));
    let files = ENGINE_SOURCES.into_iter().chain([("custom_material.glsl", material)]);
    let written = std::fs::create_dir_all(&dir.0)
        .and_then(|()| files.into_iter().try_for_each(|(name, text)| std::fs::write(dir.0.join(name), text)));
    written.map_err(|e| fail(dir.0.display().to_string(), e.to_string(), "a writable temporary directory"))?;

    let glslc = std::env::var("GLSLC").unwrap_or_else(|_| "glslc".into());
    let out = dir.0.join("out.spv");
    let run = Command::new(&glslc)
        .args(["--target-env=vulkan1.3", "-O", "-DCUSTOM_MATERIAL", "-o"])
        .args([&out, &dir.0.join("forward.frag")])
        .output()
        .map_err(|e| fail(glslc.clone(), e.to_string(), "glslc installed (package shaderc), or its path in GLSLC"))?;
    if !run.status.success() {
        let log = String::from_utf8_lossy(&run.stderr);
        // `file:line: error: message`
        let first = log.lines().find_map(|l| l.split_once(": error: "));
        let (at, message) = first.unwrap_or((shown, log.trim()));
        return Err(fail(at.into(), message.into(), "valid GLSL"));
    }
    std::fs::read(&out).map_err(|e| fail(shown.into(), e.to_string(), "output of glslc"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(name: &str, source: &str) -> Result<CustomShader, EngineError> {
        let path = std::env::temp_dir().join(format!("story_engine_{}_{name}.glsl", std::process::id()));
        std::fs::write(&path, source).unwrap();
        let result = CustomShader::compile(&path);
        std::fs::remove_file(&path).unwrap();
        result
    }

    fn body(code: &str) -> String {
        format!("// first line\nvoid material(in MaterialIn m, inout MaterialOut o) {{\n{code}\n}}\n")
    }

    #[test]
    fn errors_name_file_and_line() {
        let e = compile("typo", &body("o.base_color = vec3(missing);")).unwrap_err();
        assert_eq!(e.info.code, "E0410");
        assert!(e.subject.ends_with("typo.glsl:3") && e.measured.contains("missing"), "{e}");
        let e = compile("loop", &body("/* for\n */ for (int i = 0; i < 9; i++) {}")).unwrap_err();
        assert_eq!(e.info.code, "E0411");
        assert!(e.subject.ends_with("loop.glsl:4"), "{e}");
    }

    #[test]
    fn texture_reads_are_counted_through_helper_functions() {
        let helper = "vec3 two(vec2 uv) { return tex(0, uv).rgb + tex(1, uv * 2.0).rgb; }\n";
        let calls = |n: usize| {
            let code: String = (0..n).map(|i| format!("o.base_color += two(m.uv * {}.0);\n", i + 3)).collect();
            format!("{helper}{}", body(&code))
        };
        assert!(compile("eight", &calls(4)).is_ok());
        let e = compile("ten", &calls(5)).unwrap_err();
        assert_eq!((e.info.code, e.measured.as_str()), ("E0411", "10 texture reads"));
    }

    #[test]
    fn files_round_trip_and_damage_is_refused() {
        let shader = compile("saved", &body("o.alpha = tex(0, m.uv).a;")).unwrap();
        assert!(shader.has_alpha && !compile("solid", &body("")).unwrap().has_alpha);
        let path = std::env::temp_dir().join(format!("story_engine_{}_saved.spv", std::process::id()));
        shader.save(&path).unwrap();
        let loaded = CustomShader::load(&path).unwrap();
        assert!(loaded.spirv == shader.spirv && loaded.has_alpha);
        let good = std::fs::read(&path).unwrap();
        for i in [0, 9, 20, 24, good.len() - 1] {
            let mut bad = good.clone();
            bad[i] ^= 1;
            std::fs::write(&path, bad).unwrap();
            assert_eq!(CustomShader::load(&path).unwrap_err().info.code, "E0412", "byte {i}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
