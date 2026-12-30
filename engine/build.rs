//! Build-time GLSL -> SPIR-V shader compilation via `glslc`.

use std::env;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

const SHADERS: &[&str] = &[
    "forward.vert",
    "forward.frag",
    "alpha_depth.frag",
    "shadow.vert",
    "shadow_alpha.frag",
    "sky.vert",
    "sky.frag",
    "particle.vert",
    "particle.frag",
    "blob.vert",
    "blob.frag",
    "fullscreen.vert",
    "tone.frag",
    "bloom_down.frag",
    "bloom_up.frag",
    "upscale.frag",
    "upscale_aa.frag",
    "ui.vert",
    "ui.frag",
];
/// Material functions that ship with the engine, in shaders/materials.
const MATERIALS: &[&str] = &["wet_asphalt"];

fn main() {
    println!("cargo:rerun-if-env-changed=GLSLC");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shaders");

    let glslc = env::var("GLSLC").unwrap_or_else(|_| "glslc".to_string());
    match Command::new(&glslc).arg("--version").output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            panic!(
                "`{glslc} --version` failed with status {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            panic!(
                "missing shader compiler `{glslc}` (not found on PATH; set GLSLC=/path/to/glslc to override).\n\
                 Install shaderc before building story-engine:\n\
                 - Arch / CachyOS: sudo pacman -S shaderc\n\
                 - Debian / Ubuntu: sudo apt install glslc\n\
                 - Fedora: sudo dnf install glslc\n\
                 - macOS: brew install shaderc\n\
                 - Windows: install the Vulkan SDK (vulkan.lunarg.com), which puts glslc on PATH"
            );
        }
        Err(e) => {
            panic!("failed to execute shader compiler `{glslc}`: {e}");
        }
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    for name in SHADERS {
        let src = manifest_dir.join("shaders").join(name);
        let dst = out_dir.join(format!("{name}.spv"));
        compile_shader(&glslc, &src, &dst, None);
    }
    for name in MATERIALS {
        // forward.frag includes the material under this fixed name.
        let dir = out_dir.join(name);
        std::fs::create_dir_all(&dir).expect("OUT_DIR is writable");
        std::fs::copy(manifest_dir.join(format!("shaders/materials/{name}.glsl")), dir.join("custom_material.glsl"))
            .unwrap_or_else(|e| panic!("shaders/materials/{name}.glsl: {e}"));
        let dst = out_dir.join(format!("{name}.spv"));
        compile_shader(&glslc, &manifest_dir.join("shaders/forward.frag"), &dst, Some(&dir));
    }
}

fn compile_shader(glslc: &str, src: &Path, dst: &Path, material: Option<&Path>) {
    let mut command = Command::new(glslc);
    if let Some(dir) = material {
        command.arg("-DCUSTOM_MATERIAL").arg("-I").arg(dir);
    }
    let out = command
        .arg("--target-env=vulkan1.3")
        .arg("-O")
        .arg(src)
        .arg("-o")
        .arg(dst)
        .output()
        .unwrap_or_else(|e| panic!("failed to run `{glslc}` on {}: {e}", src.display()));
    if !out.status.success() {
        panic!(
            "glslc failed compiling {}:\n{}{}",
            src.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let meta = std::fs::metadata(dst).unwrap_or_else(|e| panic!("missing compiled SPIR-V {}: {e}", dst.display()));
    assert!(meta.len() > 0 && meta.len() % 4 == 0, "invalid SPIR-V byte length {} for {}", meta.len(), dst.display());
}
