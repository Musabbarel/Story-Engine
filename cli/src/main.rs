//! `angine`: the single command agents use. Phase F0 has `bench`, `explain`, `help`.

use std::io::Write;
use std::process::ExitCode;

use angine_engine::app::{self, BenchOptions};
use angine_engine::core::error::{self, AngineError};
use angine_engine::core::measure::CountingAlloc;

// This binary measures allocations, so it installs the counting allocator.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const DEFAULT_WARMUP: u32 = 60;
const COMMANDS: &str = "bench, explain, help";

const HELP: &str = "\
angine - engine command for agents

USAGE
  angine bench --frames N [--warmup W] [--json]
      Open an empty window, skip W warm-up frames (default 60), measure N frames,
      print frame/CPU/GPU times and allocations. N must be >= 1.
  angine explain <code> [--json]
      Print cause and fix for an error code such as E0101.
  angine help
      Print this text.

Failures print the fixed error format on stderr and exit with code 1.
";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Bench { frames: u32, warmup: u32, json: bool },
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

fn parse_num(flag: &str, it: &mut std::slice::Iter<'_, String>, min: u32) -> Result<u32, AngineError> {
    let v = it.next().ok_or_else(|| arg_err(error::MISSING_VALUE, flag, "no value", "a whole number"))?;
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
        "bench" => {
            let (mut frames, mut warmup, mut json) = (None, DEFAULT_WARMUP, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--frames" => frames = Some(parse_num(a, &mut it, 1)?),
                    "--warmup" => warmup = parse_num(a, &mut it, 0)?,
                    "--json" => json = true,
                    _ => {
                        return Err(arg_err(
                            error::UNKNOWN_ARGUMENT,
                            a,
                            format!("`{a}`"),
                            "--frames N, --warmup W, --json",
                        ));
                    }
                }
            }
            let frames = frames
                .ok_or_else(|| arg_err(error::MISSING_VALUE, "--frames", "absent", "required, whole number >= 1"))?;
            Ok(Command::Bench { frames, warmup, json })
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
        Command::Bench { frames, warmup, json } => {
            let report = app::run_bench(BenchOptions { frames, warmup })?;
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
            Command::Bench { frames: 600, warmup: DEFAULT_WARMUP, json: true }
        );
        assert_eq!(
            parse(&a(&["bench", "--warmup", "0", "--frames", "5"])).unwrap(),
            Command::Bench { frames: 5, warmup: 0, json: false }
        );
    }

    #[test]
    fn bad_input_gets_real_codes() {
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
