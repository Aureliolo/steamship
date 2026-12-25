use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::{Map, Value};
use steamship::cli::FAILED;
use steamship::mcp::tools::{FULL_ACCESS_HINT, Tool};
use steamship::mcp::{Outcome, State};
use steamship::run::Stoppable;
use steamship::update::Installed;

use super::plan::Job;
use super::{POLL, lines_of};
use crate::commands::ready::installed;
use crate::commands::upload::BUILD_REFUSED;

const MOST: usize = 20_000;
const LINE_MOST: usize = 500;
const OUTSIDE: &str = "and --inside uploads only what is inside it";
const KEY_LOGIN: &str = "steamship login --web-api-key-only";

pub(crate) fn run(
    program: &Path,
    job: &Job,
    cancel: &AtomicBool,
    lines: &Mutex<Vec<String>>,
) -> Outcome {
    match child(program, job, cancel, lines) {
        Ok((code, printed)) => {
            let said = lines.lock().map_or_default(|lines| lines.clone());
            ended(job, cancel.load(Ordering::Relaxed), code, said, &printed)
        }
        Err(error) => Outcome::new(
            State::of_exit(Some(i32::from(FAILED))),
            format!("steamship could not be run: {error}"),
        ),
    }
}

fn ended(job: &Job, cancel: bool, code: Option<i32>, said: Vec<String>, printed: &str) -> Outcome {
    if cancel && code != Some(0) {
        cancelled(job, said)
    } else {
        outcome(job, code, said, printed)
    }
}

fn environment() -> Vec<(OsString, OsString)> {
    let mut set: Vec<(String, String)> = [
        ("NO_COLOR", "1"),
        ("GCM_INTERACTIVE", "never"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("SSH_ASKPASS_REQUIRE", "never"),
        ("STEAMSHIP_NO_UPDATE_CHECK", "1"),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into();
    // Git runs a program that a cloned repository's own settings name, unless these are set.
    let mut count: u32 = env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or_default();
    for (key, value) in [
        ("safe.bareRepository", "explicit"),
        ("core.fsmonitor", "false"),
    ] {
        set.push((format!("GIT_CONFIG_KEY_{count}"), key.to_owned()));
        set.push((format!("GIT_CONFIG_VALUE_{count}"), value.to_owned()));
        count = count.saturating_add(1);
    }
    set.push(("GIT_CONFIG_COUNT".to_owned(), count.to_string()));
    set.into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect()
}

fn child(
    program: &Path,
    job: &Job,
    cancel: &AtomicBool,
    lines: &Mutex<Vec<String>>,
) -> io::Result<(Option<i32>, String)> {
    if let Some(folder) = job.log.as_deref().and_then(Path::parent) {
        fs::create_dir_all(folder)?;
    }
    let (said, errors) = io::pipe()?;
    let (mut printed, output) = if job.json {
        let (printed, output) = io::pipe()?;
        (Some(printed), output)
    } else {
        (None, errors.try_clone()?)
    };
    let mut args = vec![OsString::from("--parent-pipe")];
    args.extend(job.args.iter().cloned());
    let mut child = Stoppable::start(
        program,
        &args,
        &environment(),
        &job.directory,
        output,
        errors,
    )?;
    thread::scope(|scope| {
        let report = scope.spawn(move || lines_of(said, lines));
        let data = scope.spawn(move || {
            let mut text = String::new();
            if let Some(printed) = &mut printed {
                let _partial = printed.read_to_string(&mut text);
            }
            text
        });
        let code = loop {
            if cancel.load(Ordering::Relaxed) {
                break child.stop();
            }
            match child.wait(POLL) {
                Ok(None) => {}
                ended => break ended,
            }
        };
        if code.is_err() {
            drop(child);
        }
        let _done = report.join();
        Ok((code?, data.join().unwrap_or_default()))
    })
}

fn cancelled(job: &Job, said: Vec<String>) -> Outcome {
    let mut outcome = Outcome::new(State::Cancelled, format!("{} was stopped", job.tool.name()));
    outcome.report = said;
    if job.tool == Tool::Upload {
        outcome.next = Some("Call builds to see whether the upload arrived".to_owned());
    }
    outcome
}

fn outcome(job: &Job, code: Option<i32>, mut said: Vec<String>, printed: &str) -> Outcome {
    let state = State::of_exit(code);
    said.retain(|line| !line.is_empty());
    let data = printed
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|value| match value {
            Value::Object(object) => object,
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)) => Map::from_iter([("items".to_owned(), other)]),
        });
    if !job.json && !printed.is_empty() {
        said.extend(printed.lines().map(str::to_owned));
    }
    let failure = said
        .iter()
        .find(|line| line.trim_start().starts_with('\u{2717}'))
        .or_else(|| said.iter().find(|line| line.contains('\u{2717}')));
    let summary = match (state, failure) {
        (State::Done, _) => done(job, data.as_ref()),
        (_, Some(line)) => line.replace('\u{2717}', "").trim().to_owned(),
        (_, None) => said.last().map_or_else(
            || format!("{} failed", job.tool.name()),
            |line| line.trim().to_owned(),
        ),
    };
    let mut outcome = Outcome::new(state, summary);
    outcome.next = next(state, &said);
    let mut notes = job.notes.clone();
    if said.iter().any(|line| line.contains(BUILD_REFUSED)) {
        outcome.next = Some("Start steamship mcp with --allow-build true to allow it".to_owned());
        notes.push(FULL_ACCESS_HINT.to_owned());
    }
    if said.iter().any(|line| line.contains(OUTSIDE)) {
        notes.push(FULL_ACCESS_HINT.to_owned());
    }
    if let Some(log) = job.log.as_deref().filter(|log| log.is_file()) {
        notes.push(format!("The build's output is in {}", log.display()));
    }
    let size = data
        .as_ref()
        .map_or(0, |data| Value::Object(data.clone()).to_string().len());
    let text: usize = said.iter().map(|line| length(line)).sum();
    outcome.data = data;
    if size > 0 && size.saturating_add(text.min(MOST)) > MOST {
        outcome.data = None;
        notes.push(format!(
            "data is left out, as it makes the result over 20,000 characters. {}",
            narrower(job.tool)
        ));
    }
    outcome.report = ordered(state, said, notes);
    outcome
}

fn length(line: &str) -> usize {
    line.chars().count().min(LINE_MOST).saturating_add(1)
}

// The report's cap drops its first lines, so a failure's own lines go first and the rest is cut
// here to what fits after them.
fn ordered(state: State, said: Vec<String>, notes: Vec<String>) -> Vec<String> {
    let mut first = notes;
    let mut rest = Vec::new();
    let mut failing = false;
    for line in said {
        failing = line.contains('\u{2717}') || failing && line.starts_with("    ");
        if failing && state != State::Done {
            first.push(line);
        } else {
            rest.push(line);
        }
    }
    let mut room = MOST
        .saturating_sub(100)
        .saturating_sub(first.iter().map(|line| length(line)).sum());
    let fits = rest
        .iter()
        .rev()
        .take_while(|line| {
            room.checked_sub(length(line))
                .map(|left| room = left)
                .is_some()
        })
        .count();
    let skipped = rest.len().saturating_sub(fits);
    first.extend(rest.into_iter().skip(skipped));
    first
}

fn done(job: &Job, data: Option<&Map<String, Value>>) -> String {
    let field = |key: &str| data?.get(key);
    let build = field("build_id").and_then(Value::as_u64);
    let branch = field("branch")
        .and_then(Value::as_str)
        .filter(|_| field("live").and_then(Value::as_bool) == Some(true));
    match (job.tool, build, branch) {
        (Tool::Upload, Some(build), Some(branch)) => {
            format!("BuildID {build} is live on {branch}")
        }
        (Tool::Upload, Some(build), None) => format!("BuildID {build} is uploaded"),
        _ => format!("{} done", job.tool.name()),
    }
}

fn narrower(tool: Tool) -> &'static str {
    if tool == Tool::Builds {
        "Call builds with a smaller count"
    } else {
        "Call records with compare true, which lists only the differences"
    }
}

fn next(state: State, said: &[String]) -> Option<String> {
    let failed = failing(said);
    let says = |what: &str| failed.iter().any(|line| line.contains(what));
    let command = if state == State::Done {
        None
    } else if says(KEY_LOGIN) {
        Some(KEY_LOGIN)
    } else if state == State::NeedsLogin || says("steamship login") {
        Some("steamship login")
    } else {
        None
    };
    command.map(typed).or_else(|| match state {
        State::Unfinished => {
            Some("Do not upload again. Call builds to see what arrived".to_owned())
        }
        State::Limited => Some("Wait before trying again".to_owned()),
        State::Done
        | State::Running
        | State::Cancelled
        | State::Refused
        | State::Failed
        | State::NeedsLogin => None,
    })
}

fn failing(said: &[String]) -> Vec<&String> {
    let mut within = false;
    said.iter()
        .filter(|line| {
            within = line.contains('\u{2717}') || within && line.starts_with("    ");
            within
        })
        .collect()
}

// An unpacked archive, as an app's bundle is, has not put steamship on PATH.
fn typed(command: &str) -> String {
    match env::current_exe() {
        Ok(program) if installed() == Installed::Archive => {
            command.replacen("steamship", &format!("\"{}\"", program.display()), 1)
        }
        _ => command.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use steamship::mcp::State;
    use steamship::mcp::tools::Tool;

    use super::{Job, ended};

    #[test]
    fn an_upload_that_finished_as_the_cancel_arrived_still_says_its_build_id() {
        let job = Job {
            tool: Tool::Upload,
            args: Vec::new(),
            directory: PathBuf::new(),
            json: true,
            log: None,
            notes: Vec::new(),
        };
        let printed = r#"{"build_id":4242,"live":false}"#;
        let finished = ended(&job, true, Some(0_i32), Vec::new(), printed);
        assert_eq!(finished.summary, "BuildID 4242 is uploaded");
        let stopped = ended(&job, true, Some(1_i32), Vec::new(), "");
        assert_eq!(stopped.state, State::Cancelled);
    }
}
