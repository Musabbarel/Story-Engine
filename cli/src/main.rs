//! `angine`: the single command agents use. Commands: `run`, `bench`, `explain`, `help`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use angine_engine::app::{self, BenchOptions, BenchScene, RunOptions};
use angine_engine::core::error::{self, AngineError};
use angine_engine::core::measure::CountingAlloc;

// This binary measures allocations, so it installs the counting allocator.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const DEFAULT_WARMUP: u32 = 60;
const DEFAULT_TRIANGLES: u32 = 100_000;
const DEFAULT_DRAWS: u32 = 500;
/// Sort keys hold 16 bits per material, and the stress scene makes one material per draw.
const MAX_DRAWS: u32 = 65_536;
const COMMANDS: &str = "run, bench, explain, help";

const HELP: &str = "\
angine - engine command for agents

USAGE
  angine run --headless --frames N [--screenshot out.png [--at FRAME]] [--json]
      Render N frames of the built-in sample scene without a window and print the
      state as JSON (with or without --json). --screenshot writes frame FRAME
      (1 to N, default N) as a 1280x720 PNG.
  angine bench --frames N [--warmup W] [--headless] [--json]
               [--scene empty|stress [--triangles T] [--draws D]]
      Open a window (--headless: none), skip W warm-up frames (default 60), measure
      N frames at 60 FPS, print frame/CPU/GPU times, draw counts and allocations.
      stress draws T triangles (default 100000) in D draw calls (default 500).
  angine explain <code> [--json]
      Print cause and fix for an error code such as E0101.
  angine help
      Print this text.

Failures print the fixed error format on stderr and exit with code 1.
";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Run { frames: u32, screenshot: Option<PathBuf>, at: u32 },
    Bench { frames: u32, warmup: u32, scene: BenchScene, headless: bool, json: bool },
    Explain { code: String, json: bool },
}

fn arg_err(
    info: &'static error::ErrorInfo,
    subject: &str,
    measured: impl Into<String>,
    limit: impl Into<String>,
) -> AngineError {
    AngineError::new(info, subject, measured, limit)
}

fn value<'a>(flag: &str, it: &mut std::slice::Iter<'a, String>, what: &str) -> Result<&'a str, AngineError> {
    it.next().map(String::as_str).ok_or_else(|| arg_err(error::MISSING_VALUE, flag, "no value", what))
}

fn required_frames(frames: Option<u32>) -> Result<u32, AngineError> {
    frames.ok_or_else(|| arg_err(error::MISSING_VALUE, "--frames", "absent", "required, whole number >= 1"))
}

fn parse_num(flag: &str, it: &mut std::slice::Iter<'_, String>, min: u32) -> Result<u32, AngineError> {
    let v = value(flag, it, "a whole number")?;
    match v.parse::<u32>() {
        Ok(n) if n >= min => Ok(n),
        _ => Err(arg_err(error::BAD_VALUE, flag, format!("`{v}`"), format!("whole number >= {min}"))),
    }
}

fn parse(args: &[String]) -> Result<Command, AngineError> {
    let mut it = args.iter();
    let Some(cmd) = it.next() else {
        return Ok(Command::Help);
    };
    match cmd.as_str() {
        "help" | "--help" | "-h" => Ok(Command::Help),
        "run" => {
            let (mut frames, mut screenshot, mut at, mut headless) = (None, None, None, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--headless" => headless = true,
                    "--frames" => frames = Some(parse_num(a, &mut it, 1)?),
                    "--screenshot" => screenshot = Some(PathBuf::from(value(a, &mut it, "a .png path")?)),
                    "--at" => at = Some(parse_num(a, &mut it, 1)?),
                    "--json" => {}
                    _ => {
                        let known = "--headless, --frames N, --screenshot PATH, --at FRAME, --json";
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), known));
                    }
                }
            }
            if !headless {
                return Err(arg_err(error::HEADLESS_REQUIRED, "run", "no --headless", "--headless"));
            }
            let frames = required_frames(frames)?;
            if at.is_some() && screenshot.is_none() {
                return Err(arg_err(error::MISSING_VALUE, "--screenshot", "absent", "required with --at"));
            }
            let at = at.unwrap_or(frames);
            if at > frames {
                return Err(arg_err(error::BAD_VALUE, "--at", at.to_string(), format!("1 to --frames ({frames})")));
            }
            Ok(Command::Run { frames, screenshot, at })
        }
        "bench" => {
            let (mut frames, mut warmup, mut headless, mut json) = (None, DEFAULT_WARMUP, false, false);
            let (mut stress, mut triangles, mut draws) = (false, None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--frames" => frames = Some(parse_num(a, &mut it, 1)?),
                    "--warmup" => warmup = parse_num(a, &mut it, 0)?,
                    "--headless" => headless = true,
                    "--json" => json = true,
                    "--scene" => {
                        stress = match value(a, &mut it, "empty or stress")? {
                            "empty" => false,
                            "stress" => true,
                            v => return Err(arg_err(error::BAD_VALUE, a, format!("`{v}`"), "empty or stress")),
                        }
                    }
                    "--triangles" => triangles = Some(parse_num(a, &mut it, 1)?),
                    "--draws" => draws = Some(parse_num(a, &mut it, 1)?),
                    _ => {
                        let known = "--frames N, --warmup W, --scene empty|stress, --triangles T, --draws D, --headless, --json";
                        return Err(arg_err(error::UNKNOWN_ARGUMENT, a, format!("`{a}`"), known));
                    }
                }
            }
            let frames = required_frames(frames)?;
            let scene = if stress {
                let (triangles, draws) = (triangles.unwrap_or(DEFAULT_TRIANGLES), draws.unwrap_or(DEFAULT_DRAWS));
                if draws > MAX_DRAWS || draws > triangles {
                    let limit = format!("1 to {} (at most one draw per triangle)", MAX_DRAWS.min(triangles));
                    return Err(arg_err(error::BAD_VALUE, "--draws", draws.to_string(), limit));
                }
                BenchScene::Stress { triangles, draws }
            } else if triangles.is_some() || draws.is_some() {
                let limit = "--scene stress with --triangles or --draws";
                return Err(arg_err(error::MISSING_VALUE, "--scene", "not stress", limit));
            } else {
                BenchScene::Empty
            };
            Ok(Command::Bench { frames, warmup, scene, headless, json })
        }
        "explain" => {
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

fn run(args: &[String], out: &mut impl Write) -> Result<(), AngineError> {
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
        Command::Run { frames, screenshot, at } => {
            say(&app::run_headless(RunOptions { frames, screenshot, at })?.to_json());
        }
        Command::Bench { frames, warmup, scene, headless, json } => {
            let report = app::run_bench(BenchOptions { frames, warmup, scene, headless })?;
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

    fn code(r: Result<Command, AngineError>) -> &'static str {
        r.unwrap_err().info.code
    }

    #[test]
    fn parses_bench() {
        assert_eq!(
            parse(&a(&["bench", "--frames", "600", "--json"])).unwrap(),
            Command::Bench {
                frames: 600,
                warmup: DEFAULT_WARMUP,
                scene: BenchScene::Empty,
                headless: false,
                json: true
            }
        );
        assert_eq!(
            parse(&a(&["bench", "--warmup", "0", "--frames", "5"])).unwrap(),
            Command::Bench { frames: 5, warmup: 0, scene: BenchScene::Empty, headless: false, json: false }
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
                scene: BenchScene::Stress { triangles: 9, draws: 3 },
                headless: true,
                json: false
            }
        );
    }

    #[test]
    fn parses_run() {
        let shot = |at| Command::Run { frames: 9, screenshot: Some("o.png".into()), at };
        let base = ["run", "--headless", "--frames", "9", "--screenshot", "o.png", "--at", "4"];
        assert_eq!(parse(&a(&base)).unwrap(), shot(4));
        assert_eq!(parse(&a(&base[..6])).unwrap(), shot(9));
        assert_eq!(code(parse(&a(&["run", "--frames", "9"]))), "E0407");
        assert_eq!(code(parse(&a(&["run", "--headless"]))), "E0003");
        assert_eq!(code(parse(&a(&["run", "--headless", "--frames", "3", "--at", "2"]))), "E0003");
        assert_eq!(code(parse(&a(&["run", "--headless", "--frames", "3", "--screenshot", "o", "--at", "4"]))), "E0004");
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
        assert_eq!(code(parse(&a(&["explain"]))), "E0003");
    }

    #[test]
    fn explain_known_and_unknown() {
        let mut out = Vec::new();
        run(&a(&["explain", "e0101"]), &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("E0101 no_suitable_gpu"));
        let e = run(&a(&["explain", "E9999"]), &mut Vec::new()).unwrap_err();
        assert_eq!(e.info.code, "E0005");
        assert!(e.limit.contains("E0101"));
    }
}
