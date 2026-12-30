//! Asks the models of the directional screen `coanalysis-model-screen-1`
//! (`PROTOCOL-MODEL-SCREEN.md` section 9), through the `claude` program.
//!
//! It is given the folder of the calls and nothing else: it cannot tell which arm a
//! request is from.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use coanalysis::screen::runner::{run, write_context, Program};
use coanalysis::screen::HEADLINE;

const USAGE: &str = "\
usage: model-caller <command> [--claude <program>] [--timeout <seconds>]

  probe --out <private dir>
      Ask each model a made-up question with the frozen flags. Write context.json for
      `coanalysis screen freeze`, and what each model says it was given.
  breach-test
      Ask one made-up question without the flags. It must be seen as a breach.
  run --calls <dir> [--jobs 4]
      Make every call that has no answer yet. It stops at the first call that was
      given a tool, note, hook or anything else beyond the request, when the account
      is at its limit, and after five failures in a row.
";

type Failure = Box<dyn std::error::Error>;

fn take(arguments: &mut Vec<String>, name: &str) -> Result<Option<String>, Failure> {
    let Some(at) = arguments.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if at + 1 == arguments.len() {
        return Err(format!("{name} needs a value\n\n{USAGE}").into());
    }
    let value = arguments.remove(at + 1);
    arguments.remove(at);
    Ok(Some(value))
}

fn main() -> Result<ExitCode, Failure> {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.is_empty() {
        return Err(USAGE.into());
    }
    let command = arguments.remove(0);
    let path = take(&mut arguments, "--claude")?.unwrap_or_else(|| "claude".into());
    let timeout = take(&mut arguments, "--timeout")?.map_or(Ok(300), |t| t.parse())?;
    let mut program = Program {
        path: path.into(),
        timeout: Duration::from_secs(timeout),
        plain: false,
    };
    let folder = match command.as_str() {
        "probe" => take(&mut arguments, "--out")?,
        "run" => take(&mut arguments, "--calls")?,
        "breach-test" => Some(String::new()),
        _ => None,
    };
    let folder = PathBuf::from(folder.ok_or(USAGE)?);
    let jobs = take(&mut arguments, "--jobs")?.map_or(Ok(4), |j| j.parse())?;
    if let Some(other) = arguments.first() {
        return Err(format!("{other} is unknown\n\n{USAGE}").into());
    }
    eprintln!("{HEADLINE}");
    match command.as_str() {
        "probe" => probe(&program, &folder),
        "breach-test" => {
            program.plain = true;
            match program.probe() {
                Err(e) if e.to_string().contains("breach") => {
                    println!("seen, as it must be: {e}");
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => Err(format!("the call failed for another reason: {e}").into()),
                Ok(_) => Err("a call without the flags was taken for a clean one".into()),
            }
        }
        _ => {
            let ran = run(&folder, &program, jobs)?;
            println!(
                "{} answered, {} failed, {} left",
                ran.answered, ran.failed, ran.left
            );
            Ok(match ran.stopped {
                None => ExitCode::SUCCESS,
                Some(why) => {
                    println!("the run stopped: {why}");
                    ExitCode::from(3)
                }
            })
        }
    }
}

fn probe(program: &Program, folder: &Path) -> Result<ExitCode, Failure> {
    let (context, replies) = program.probe()?;
    write_context(&folder.join("context.json"), &context)?;
    for (model, reply) in replies {
        let path = folder.join(format!("model-screen-probe-{}.txt", model.id()));
        std::fs::write(path, reply)?;
    }
    println!(
        "program version {}, shape {}, {} tokens",
        context.version, context.shape, context.tokens
    );
    Ok(ExitCode::SUCCESS)
}
