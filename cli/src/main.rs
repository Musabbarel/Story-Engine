//! `story-engine`: the single command agents use. Commands: `run`, `bench`, `shader`, `pack`, `preview`, `check`, `new`, `explain`, `help`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

mod baseline;
mod check;
mod doc;
mod new;
mod preview;

use story_engine::app::{self, BenchOptions, Picture, RenderSize, RunOptions, SceneKind};
use story_engine::core::error::{self, EngineError, Errors};
use story_engine::core::measure::CountingAlloc;
use story_engine::render::CustomShader;
use story_engine::render::night::NightFeatures;

// This binary measures allocations, so it installs the counting allocator.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const DEFAULT_WARMUP: u32 = 60;
const DEFAULT_TRIANGLES: u32 = 100_000;
const DEFAULT_DRAWS: u32 = 500;
/// Sort keys hold 16 bits per material, and the stress scene makes one material per draw.
const MAX_DRAWS: u32 = 65_536;
const COMMANDS: &str = "run, bench, shader, pack, preview, check, new, explain, help";

const HELP: &str = "\
story-engine - engine command for agents

USAGE
  story-engine run [--scene sample|stress|night [--features LIST]] [PICTURE]
      Show a built-in scene in a window with a moving camera until it is closed or
      Escape is pressed. Space stops the camera; in night, number and letter
      keys switch features. Prints the key list.
  story-engine run --headless --frames N [--screenshot out.png [--at FRAME]] [--json]
             [--size WxH] [--scene sample|stress|night [--features LIST]] [PICTURE]
      Render N frames without a window, with a fixed camera, and print the state as
      JSON (with or without --json). --screenshot writes frame FRAME (1 to N,
      default N) as PNG, 1280x720 unless --size says otherwise. LIST: all (default), none, or names such as
      fog,sky,lights; a wrong name prints them all.
      PICTURE: --render WxH|native draws the 3D scene at that size (default 427x240)
      or at the size of the output; --aa smooths edges; --smooth blends texels.
  story-engine bench --frames N [--warmup W] [--headless] [--json]
               [--size WxH] [--scene empty|stress|night] [PICTURE]
      Open a window (--headless: none), skip W warm-up frames (default 60), measure
      N frames at 60 FPS, print frame/CPU/GPU times, draw counts and allocations.
      stress [--triangles T] [--draws D]: T triangles (default 100000) in D draw
      calls (default 500). night [--features LIST]: a lit street, LIST as for run.
      --headless --save-baseline FILE: run 5 times and store the result. --headless
      --baseline FILE: run 5 times, compare, exit 1 if worse (docs/ai/bench.md).
  story-engine shader FILE.glsl --out FILE.spv
      Compile a material shader (docs/ai/materials.md). Load the result with
      CustomShader::load. Needs glslc.
  story-engine pack INPUT.glb --out OUT.pak [--bake preview|final] [--json]
      Build a package and report triangles, textures, size, time and warnings. On any
      error nothing is written. --bake adds static lighting and reuses OUT.pak's cache.
  story-engine preview FILE.glb --out OUT.png [--clip NAME] [--node NAME] [--frames N]
                 [--size WxH] [--json]
      Look at a model without a scene: one PNG with the model from 4 sides, or with
      --clip N frames of an animation (default 8). Prints size, triangles, names,
      clips and checks of the clip as JSON (docs/ai/assets.md, docs/ai/animation.md).
  story-engine check PATH... [--json]
      Check .glb/.gltf files and game data (story, items, npcs, effects, characters,
      input, budgets.ron) in files or folders. Layout: docs/ai/assets.md.
  story-engine new game NAME DIR
      a small whole game in DIR (empty or absent); read DIR/AGENTS.md then.
  story-engine new system NAME DIR
      Write DIR/NAME.rs, a working gameplay system with its test, and print the
      lines that register it.
  story-engine explain <code> [--json]
      Print cause and fix for an error code such as E0101.
  story-engine explain --markdown
      Print all codes as Markdown (docs/ai/errors.md).
  story-engine help
      Print this text.

Failures print the fixed error format on stderr and exit with code 1.
";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Shader { source: PathBuf, out: PathBuf },
    View { scene: SceneKind, picture: Picture },
    Run { scene: SceneKind, picture: Picture, frames: u32, size: (u32, u32), screenshot: Option<PathBuf>, at: u32 },
    Bench { frames: u32, warmup: u32, scene: SceneKind, picture: Picture, headless: bool, size: (u32, u32), json: bool },
    Explain { code: String, json: bool },
    ErrorsDoc,
    NewGame { name: String, dir: PathBuf },
    NewSystem { name: String, dir: PathBuf },
    Gate(baseline::Gate),
    Pack { input: PathBuf, out: PathBuf, bake: Option<check::Bake>, json: bool },
    Check { paths: Vec<PathBuf>, json: bool },
    Preview(preview::Options),
}

fn arg_err(
    info: &'static error::ErrorInfo,
    subject: &str,
    measured: impl Into<String>,
    limit: impl Into<String>,
) -> EngineError {
    EngineError::new(info, subject, measured, limit)
}

fn value<'a>(flag: &str, it: &mut std::slice::Iter<'a, String>, what: &str) -> Result<&'a str, EngineError> {
    it.next().map(String::as_str).ok_or_else(|| arg_err(error::MISSING_VALUE, flag, "no value", what))
}

fn required_frames(frames: Option<u32>) -> Result<u32, EngineError> {
    frames.ok_or_else(|| arg_err(error::MISSING_VALUE, "--frames", "absent", "required, whole number >= 1"))
}

fn parse_num(flag: &str, it: &mut std::slice::Iter<'_, String>, min: u32) -> Result<u32, EngineError> {
    let v = value(flag, it, "a whole number")?;
    match v.parse::<u32>() {
        Ok(n) if n >= min => Ok(n),
        _ => Err(arg_err(error::BAD_VALUE, flag, format!("`{v}`"), format!("whole number >= {min}"))),
    }
}

/// `1920x1080`
fn parse_size(flag: &str, it: &mut std::slice::Iter<'_, String>) -> Result<(u32, u32), EngineError> {
    let v = value(flag, it, "WIDTHxHEIGHT")?;
    let sides = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    sides
        .filter(|&(w, h)| (1..=8192).contains(&w) && (1..=4320).contains(&h))
        .ok_or_else(|| arg_err(error::BAD_VALUE, flag, format!("`{v}`"), "WIDTHxHEIGHT, at most 8192x4320"))
}

/// Reads `flag` when it is one of the picture options.
fn picture_option(
    picture: &mut Picture,
    flag: &str,
    it: &mut std::slice::Iter<'_, String>,
) -> Result<bool, EngineError> {
    match flag {
        "--aa" => picture.anti_alias = true,
        "--smooth" => picture.smooth_textures = true,
        "--render" if it.as_slice().first().is_some_and(|v| v == "native") => {
            it.next();
            picture.size = RenderSize::Native;
        }
        "--render" => {
            let (w, h) = parse_size(flag, it)?;
            picture.size = RenderSize::Fixed(w, h);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn one_of<'a>(flag: &str, it: &mut std::slice::Iter<'a, String>, options: &[&str]) -> Result<&'a str, EngineError> {
    let v = value(flag, it, &options.join(" or "))?;
    if options.contains(&v) {
        Ok(v)
    } else {
        Err(arg_err(error::BAD_VALUE, flag, format!("`{v}`"), options.join(" or ")))
    }
}

fn check_features(features: Option<NightFeatures>, scene: &str) -> Result<(), EngineError> {
    if features.is_some() && scene != "night" {
        return Err(arg_err(error::MISSING_VALUE, "--scene", scene, "--scene night with --features"));
    }
    Ok(())
}

fn parse(args: &[String]) -> Result<Command, EngineError> {
    let mut it = args.iter();
    let Some(cmd) = it.next() else {
        return Ok(Command::Help);
    };
    match cmd.as_str() {
        "help" | "--help" | "-h" => Ok(Command::Help),
        "run" => {
            let (mut frames, mut screenshot, mut at, mut headless) = (None, None, None, false);
            let (mut scene, mut features, mut size) = ("sample", None, None);
            let mut picture = Picture::default();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--headless" => headless = true,
                    "--frames" => frames = Some(parse_num(a, &mut it, 1)?),
                    "--screenshot" => screenshot = Some(PathBuf::from(value(a, &mut it, "a .png path")?)),
                    "--at" => at = Some(parse_num(a, &mut it, 1)?),
                    "--size" => size = Some(parse_size(a, &mut it)?),
                    "--scene" => scene = one_of(a, &mut it, &["sample", "stress", "night"])?,
                    "--features" => features = Some(NightFeatures::parse(value(a, &mut it, "all, none or names")?)?),
                    "--json" => {}
                    _ if picture_option(&mut picture, a, &mut it)? => {}
                    _ => {
                        let known = "--headless, --frames N, --screenshot PATH, --at FRAME, --size WxH, --scene sample|stress|night, --features LIST, --render WxH|native, --aa, --smooth, --json";
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), known));
                    }
                }
            }
            check_features(features, scene)?;
            let scene = match scene {
                "night" => SceneKind::Night { features: features.unwrap_or(NightFeatures::ALL) },
                "stress" => SceneKind::Stress { triangles: DEFAULT_TRIANGLES, draws: DEFAULT_DRAWS },
                _ => SceneKind::Sample,
            };
            if !headless {
                if frames.is_some() || screenshot.is_some() || at.is_some() || size.is_some() {
                    let limit = "--headless with --frames, --size, --screenshot or --at";
                    return Err(arg_err(error::HEADLESS_REQUIRED, "run", "no --headless", limit));
                }
                return Ok(Command::View { scene, picture });
            }
            let frames = required_frames(frames)?;
            if at.is_some() && screenshot.is_none() {
                return Err(arg_err(error::MISSING_VALUE, "--screenshot", "absent", "required with --at"));
            }
            let at = at.unwrap_or(frames);
            if at > frames {
                return Err(arg_err(error::BAD_VALUE, "--at", at.to_string(), format!("1 to --frames ({frames})")));
            }
            Ok(Command::Run { scene, picture, frames, size: size.unwrap_or(app::OUTPUT_SIZE), screenshot, at })
        }
        "bench" => {
            let (mut frames, mut warmup, mut headless, mut json) = (None, DEFAULT_WARMUP, false, false);
            let (mut scene, mut triangles, mut draws, mut features) = ("empty", None, None, None);
            let mut size = app::OUTPUT_SIZE;
            let mut gate = None;
            let mut picture = Picture::default();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--frames" => frames = Some(parse_num(a, &mut it, 1)?),
                    "--warmup" => warmup = parse_num(a, &mut it, 0)?,
                    "--headless" => headless = true,
                    "--size" => size = parse_size(a, &mut it)?,
                    "--json" => json = true,
                    "--baseline" | "--save-baseline" => {
                        if gate.is_some() {
                            let limit = "one of --baseline, --save-baseline";
                            return Err(arg_err(error::BAD_VALUE, a, "both or twice", limit));
                        }
                        gate = Some((PathBuf::from(value(a, &mut it, "a .json path")?), a == "--save-baseline"));
                    }
                    "--scene" => scene = one_of(a, &mut it, &["empty", "stress", "night"])?,
                    "--features" => features = Some(NightFeatures::parse(value(a, &mut it, "all, none or names")?)?),
                    "--triangles" => triangles = Some(parse_num(a, &mut it, 1)?),
                    "--draws" => draws = Some(parse_num(a, &mut it, 1)?),
                    _ if picture_option(&mut picture, a, &mut it)? => {}
                    _ => {
                        let known = "--frames N, --warmup W, --size WxH, --scene empty|stress|night, --triangles T, --draws D, --features LIST, --render WxH|native, --aa, --smooth, --headless, --baseline FILE, --save-baseline FILE, --json";
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), known));
                    }
                }
            }
            let frames = required_frames(frames)?;
            check_features(features, scene)?;
            let scene = if scene == "stress" {
                let (triangles, draws) = (triangles.unwrap_or(DEFAULT_TRIANGLES), draws.unwrap_or(DEFAULT_DRAWS));
                if draws > MAX_DRAWS || draws > triangles {
                    let limit = format!("1 to {} (at most one draw per triangle)", MAX_DRAWS.min(triangles));
                    return Err(arg_err(error::BAD_VALUE, "--draws", draws.to_string(), limit));
                }
                SceneKind::Stress { triangles, draws }
            } else if triangles.is_some() || draws.is_some() {
                let limit = "--scene stress with --triangles or --draws";
                return Err(arg_err(error::MISSING_VALUE, "--scene", "not stress", limit));
            } else if scene == "night" {
                SceneKind::Night { features: features.unwrap_or(NightFeatures::ALL) }
            } else {
                SceneKind::Empty
            };
            let Some((path, save)) = gate else {
                return Ok(Command::Bench { frames, warmup, scene, picture, headless, size, json });
            };
            if !headless {
                // A window can only be made once per process, and its present timing is not the engine's.
                let limit = "--headless with --baseline or --save-baseline";
                return Err(arg_err(error::HEADLESS_REQUIRED, "bench", "no --headless", limit));
            }
            Ok(Command::Gate(baseline::Gate { path, save, frames, warmup, scene, picture, size, json }))
        }
        "shader" => {
            let (mut source, mut out) = (None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--out" => out = Some(PathBuf::from(value(a, &mut it, "a .spv path")?)),
                    _ if source.is_none() && !a.starts_with('-') => source = Some(PathBuf::from(a)),
                    _ => {
                        let known = "FILE.glsl --out FILE.spv";
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), known));
                    }
                }
            }
            let source = source.ok_or_else(|| arg_err(error::MISSING_VALUE, "shader", "no file", "FILE.glsl"))?;
            let out = out.ok_or_else(|| arg_err(error::MISSING_VALUE, "--out", "absent", "required, a .spv path"))?;
            Ok(Command::Shader { source, out })
        }
        "pack" => check::parse_pack(&mut it),
        "check" => check::parse_check(&mut it),
        "preview" => preview::parse(&mut it),
        "new" => {
            let words: Vec<&String> = it.collect();
            match words[..] {
                [kind, name, dir] if kind == "game" => {
                    Ok(Command::NewGame { name: name.clone(), dir: PathBuf::from(dir) })
                }
                [kind, name, dir] if kind == "system" => {
                    Ok(Command::NewSystem { name: name.clone(), dir: PathBuf::from(dir) })
                }
                [kind, ..] if kind != "system" && kind != "game" => {
                    Err(arg_err(error::BAD_VALUE, "new", format!("`{kind}`"), "game or system (no scene or prop yet)"))
                }
                _ => {
                    Err(arg_err(error::MISSING_VALUE, "new", format!("{} words", words.len()), "game|system NAME DIR"))
                }
            }
        }
        "explain" => {
            if args[1..] == ["--markdown"] {
                return Ok(Command::ErrorsDoc);
            }
            let (mut code, mut json) = (None, false);
            for a in it {
                match a.as_str() {
                    "--json" => json = true,
                    _ if code.is_none() && !a.starts_with('-') => code = Some(a.clone()),
                    _ => {
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), "<code> [--json]"));
                    }
                }
            }
            let code =
                code.ok_or_else(|| arg_err(error::MISSING_VALUE, "explain", "no code", "<code>, for example E0101"))?;
            Ok(Command::Explain { code, json })
        }
        other => Err(arg_err(error::UNKNOWN_COMMAND, other, format!("`{other}`"), format!("one of: {COMMANDS}"))),
    }
}

fn run(args: &[String], out: &mut impl Write) -> Result<(), Errors> {
    let mut say = |s: &str| {
        // Output goes to a pipe the agent reads; a closed pipe is not our error.
        let _ = writeln!(out, "{s}");
    };
    match parse(args)? {
        Command::Help => say(HELP.trim_end()),
        Command::Explain { code, json } => {
            let info = error::lookup(&code).ok_or_else(|| {
                let all: Vec<&str> = error::CATALOG.iter().map(|e| e.code).collect();
                arg_err(error::UNKNOWN_ERROR_CODE, &code, format!("`{code}`"), format!("one of: {}", all.join(", ")))
            })?;
            if json {
                let v = serde_json::json!({"code": info.code, "name": info.name, "cause": info.cause, "fix": info.fix});
                say(&serde_json::to_string_pretty(&v).expect("json"));
            } else {
                say(&format!("{} {}\n  cause: {}\n  fix: {}", info.code, info.name, info.cause, info.fix));
            }
        }
        Command::ErrorsDoc => say(doc::errors_markdown().trim_end()),
        Command::NewGame { name, dir } => say(&new::game(&name, &dir)?),
        Command::NewSystem { name, dir } => say(&new::system(&name, &dir)?),
        Command::Gate(gate) => baseline::run(&gate, &mut say)?,
        Command::Pack { input, out, bake, json } => check::pack(&input, &out, bake, json, &mut say)?,
        Command::Check { paths, json } => check::check(&paths, json, &mut say)?,
        Command::Preview(options) => preview::run(&options, &mut say)?,
        Command::Shader { source, out } => {
            CustomShader::compile(&source)?.save(&out)?;
            say(&format!("compiled {}", out.display()));
        }
        Command::View { scene, picture } => {
            say(&app::view_keys(scene));
            app::run_view(scene, picture)?;
        }
        Command::Run { scene, picture, frames, size, screenshot, at } => {
            say(&app::run_headless(RunOptions { scene, picture, frames, size, screenshot, at })?.to_json());
        }
        Command::Bench { frames, warmup, scene, picture, headless, size, json } => {
            let report = app::run_bench(BenchOptions { frames, warmup, scene, picture, headless, size })?;
            let text = if json { report.to_json() } else { report.to_text() };
            say(text.trim_end());
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    fn code(r: Result<Command, EngineError>) -> &'static str {
        r.unwrap_err().info.code
    }

    #[test]
    fn parses_bench() {
        assert_eq!(
            parse(&a(&["bench", "--frames", "600", "--json"])).unwrap(),
            Command::Bench {
                frames: 600,
                warmup: DEFAULT_WARMUP,
                scene: SceneKind::Empty,
                picture: Picture::default(),
                headless: false,
                size: app::OUTPUT_SIZE,
                json: true
            }
        );
        assert_eq!(
            parse(&a(&["bench", "--warmup", "0", "--frames", "5", "--size", "1920x1080"])).unwrap(),
            Command::Bench {
                frames: 5,
                warmup: 0,
                scene: SceneKind::Empty,
                picture: Picture::default(),
                headless: false,
                size: (1920, 1080),
                json: false
            }
        );
        assert_eq!(
            parse(&a(&[
                "bench",
                "--headless",
                "--scene",
                "stress",
                "--triangles",
                "9",
                "--draws",
                "3",
                "--frames",
                "5"
            ]))
            .unwrap(),
            Command::Bench {
                frames: 5,
                warmup: DEFAULT_WARMUP,
                scene: SceneKind::Stress { triangles: 9, draws: 3 },
                picture: Picture::default(),
                headless: true,
                size: app::OUTPUT_SIZE,
                json: false
            }
        );
    }

    #[test]
    fn parses_run() {
        let shot = |at| Command::Run {
            scene: SceneKind::Sample,
            picture: Picture::default(),
            frames: 9,
            size: app::OUTPUT_SIZE,
            screenshot: Some("o.png".into()),
            at,
        };
        let base = ["run", "--headless", "--frames", "9", "--screenshot", "o.png", "--at", "4"];
        assert_eq!(parse(&a(&base)).unwrap(), shot(4));
        assert_eq!(parse(&a(&base[..6])).unwrap(), shot(9));
        let night = ["run", "--headless", "--frames", "1", "--scene", "night"];
        let features = NightFeatures::ALL;
        let expected = Command::Run {
            scene: SceneKind::Night { features },
            picture: Picture::default(),
            frames: 1,
            size: app::OUTPUT_SIZE,
            screenshot: None,
            at: 1,
        };
        assert_eq!(parse(&a(&night)).unwrap(), expected);
        assert_eq!(code(parse(&a(&["run", "--headless", "--frames", "1", "--features", "fog"]))), "E0003");
        assert_eq!(
            parse(&a(&["run"])).unwrap(),
            Command::View { scene: SceneKind::Sample, picture: Picture::default() }
        );
        let sharp = Picture { size: RenderSize::Native, anti_alias: true, smooth_textures: false };
        let native = parse(&a(&["run", "--render", "native", "--aa"])).unwrap();
        assert_eq!(native, Command::View { scene: SceneKind::Sample, picture: sharp });
        let sized = parse(&a(&["bench", "--frames", "5", "--render", "854x480"])).unwrap();
        assert!(matches!(sized, Command::Bench { picture: Picture { size: RenderSize::Fixed(854, 480), .. }, .. }));
        assert_eq!(code(parse(&a(&["run", "--render", "big"]))), "E0004");
        assert_eq!(code(parse(&a(&["run", "--frames", "9"]))), "E0407");
        assert_eq!(code(parse(&a(&["run", "--headless"]))), "E0003");
        assert_eq!(code(parse(&a(&["run", "--headless", "--frames", "3", "--at", "2"]))), "E0003");
        assert_eq!(code(parse(&a(&["run", "--headless", "--frames", "3", "--screenshot", "o", "--at", "4"]))), "E0004");
    }

    #[test]
    fn parses_shader() {
        let expected = Command::Shader { source: "a.glsl".into(), out: "a.spv".into() };
        assert_eq!(parse(&a(&["shader", "a.glsl", "--out", "a.spv"])).unwrap(), expected);
        assert_eq!(code(parse(&a(&["shader", "a.glsl"]))), "E0003");
        assert_eq!(code(parse(&a(&["shader", "--out", "a.spv"]))), "E0003");
    }

    #[test]
    fn bad_input_gets_real_codes() {
        assert_eq!(code(parse(&a(&["bench", "--frames", "5", "--scene", "x"]))), "E0004");
        assert_eq!(code(parse(&a(&["bench", "--frames", "5", "--draws", "2"]))), "E0003");
        let many = ["bench", "--frames", "5", "--scene", "stress", "--triangles", "10", "--draws", "11"];
        assert_eq!(code(parse(&a(&many))), "E0004");
        assert_eq!(code(parse(&a(&["nope"]))), "E0001");
        assert_eq!(code(parse(&a(&["bench", "--frames", "5", "--wat"]))), "E0002");
        assert_eq!(code(parse(&a(&["bench", "--frames"]))), "E0003");
        assert_eq!(code(parse(&a(&["bench"]))), "E0003");
        assert_eq!(code(parse(&a(&["bench", "--frames", "0"]))), "E0004");
        assert_eq!(code(parse(&a(&["bench", "--frames", "x"]))), "E0004");
        for size in ["1920", "0x5", "axb", "9000x9"] {
            assert_eq!(code(parse(&a(&["bench", "--frames", "5", "--size", size]))), "E0004");
        }
        assert_eq!(code(parse(&a(&["run", "--size", "10x10"]))), "E0407");
        assert_eq!(code(parse(&a(&["explain"]))), "E0003");
    }

    #[test]
    fn parses_baseline_and_new() {
        let gate = ["bench", "--headless", "--frames", "5", "--baseline", "b.json"];
        assert!(matches!(parse(&a(&gate)).unwrap(), Command::Gate(g) if !g.save && g.frames == 5));
        assert_eq!(code(parse(&a(&["bench", "--frames", "5", "--save-baseline", "b.json"]))), "E0407");
        let both = ["bench", "--frames", "5", "--baseline", "a", "--save-baseline", "b"];
        assert_eq!(code(parse(&a(&both))), "E0004");
        let new = Command::NewSystem { name: "door".into(), dir: "src".into() };
        assert_eq!(parse(&a(&["new", "system", "door", "src"])).unwrap(), new);
        assert_eq!(code(parse(&a(&["new", "scene", "x", "src"]))), "E0004");
        assert_eq!(code(parse(&a(&["new", "system", "door"]))), "E0003");
        assert_eq!(parse(&a(&["explain", "--markdown"])).unwrap(), Command::ErrorsDoc);
    }

    #[test]
    fn explain_known_and_unknown() {
        let mut out = Vec::new();
        run(&a(&["explain", "e0101"]), &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("E0101 no_suitable_gpu"));
        let e = run(&a(&["explain", "E9999"]), &mut Vec::new()).unwrap_err();
        assert_eq!(e[0].info.code, "E0005");
        assert!(e[0].limit.contains("E0101"));
    }
}
