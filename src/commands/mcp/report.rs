use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read as _};
use std::iter;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::{Map, Value};
use steamship::check::BY_DEFAULT;
use steamship::cli::FAILED;
use steamship::mcp::tools::{FULL_ACCESS_HINT, Tool};
use steamship::mcp::{Outcome, State};
use steamship::project::BY_SCRIPT;
use steamship::run::Stoppable;
use steamship::update::Installed;

use super::plan::Job;
use super::{POLL, lines_of};
use crate::commands::check::FIRST_BUILD;
use crate::commands::ready::{NAME_AN_ACCOUNT, installed};
use crate::commands::upload::BUILD_REFUSED;

const MOST: usize = 20_000;
const RECORDS_MOST: usize = 40_000;
const LINE_MOST: usize = 500;
const OUTSIDE: &str = "and --inside uploads only what is inside it";
const KEY_LOGIN: &str = "steamship login --web-api-key-only";
const FIRST_BUILD_BY_PERSON: &str = " While the app is unreleased, the person can set its first \
                                     build live by running steamship upload in the game's folder \
                                     in a terminal.";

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
    let mut outcome = if cancel && code != Some(0_i32) {
        cancelled(job, said)
    } else {
        outcome(job, code, said, printed)
    };
    if installed() == Installed::Npx {
        login_through_npx(&mut outcome, cfg!(windows));
    }
    outcome
}

fn npx(windows: bool) -> String {
    // PowerShell's default execution policy blocks npx.ps1, which a plain npx runs there.
    let launcher = if windows { "npx.cmd" } else { "npx" };
    format!(
        "{launcher} -y @aureliolo/steamship@{}",
        env!("CARGO_PKG_VERSION")
    )
}

fn login_through_npx(outcome: &mut Outcome, windows: bool) {
    let login = format!("{} login", npx(windows));
    for line in iter::once(&mut outcome.summary).chain(&mut outcome.report) {
        *line = line.replace("steamship login", &login);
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
    if job.tool != Tool::Command {
        for line in &mut said {
            *line = for_a_tool(line, job);
        }
    }
    let mut data = printed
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
    let faults = said
        .iter()
        .filter(|line| line.trim_start().starts_with('\u{2717}'))
        .count();
    let summary = match (state, failure) {
        (State::Done, _) => done(job, data.as_ref()),
        (State::Refused, Some(line)) if faults > 1 => {
            format!(
                "{faults} faults, the first: {}",
                line.replace('\u{2717}', "").trim()
            )
        }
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
        outcome.next = Some(
            "Only the person can allow this, by starting steamship mcp with --allow-build true. Do \
             not retry."
                .to_owned(),
        );
        notes.push(FULL_ACCESS_HINT.to_owned());
    }
    if said.iter().any(|line| line.contains(OUTSIDE)) {
        notes.push(FULL_ACCESS_HINT.to_owned());
    }
    if let Some(log) = job.log.as_deref().filter(|log| log.is_file()) {
        notes.push(format!("The build's output is in {}", log.display()));
    }
    let (most, written) = if job.tool == Tool::Records {
        (RECORDS_MOST, "40,000")
    } else {
        (MOST, "20,000")
    };
    let iconless = size(data.as_ref()) > MOST && data.as_mut().is_some_and(without_icons);
    let rows = data.as_ref().map_or_default(rows);
    let repeated = |line: &str| {
        rows.iter().any(|row| {
            line.strip_prefix("  ")
                .and_then(|line| line.strip_prefix(row.as_str()))
                .is_some_and(|rest| rest.starts_with(' '))
        })
    };
    let text: usize = said
        .iter()
        .filter(|line| !repeated(line))
        .map(|line| length(line))
        .sum();
    outcome.answers = job.tool == Tool::Status && state == State::NeedsLogin;
    if size(data.as_ref()).saturating_add(text.min(MOST)) > most {
        notes.push(format!(
            "data is left out, as it makes the result over {written} characters.{} {}",
            data.as_ref().map_or_default(held),
            narrower(job.tool)
        ));
    } else {
        said.retain(|line| !repeated(line));
        if iconless {
            notes.push("data leaves out the icons' addresses, to make room".to_owned());
        }
        outcome.data = data;
    }
    outcome.report = ordered(state, said, notes);
    outcome
}

fn size(data: Option<&Map<String, Value>>) -> usize {
    data.map_or(0, |data| Value::Object(data.clone()).to_string().len())
}

fn without_icons(data: &mut Map<String, Value>) -> bool {
    let mut left_out = false;
    let listed = data.get_mut("achievements").and_then(Value::as_array_mut);
    for achievement in listed
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        for icon in ["icon", "icon_locked"] {
            if achievement.get(icon).is_some_and(Value::is_string) {
                left_out = achievement.remove(icon).is_some();
            }
        }
    }
    left_out
}

// The command line also lists as rows what it prints as JSON.
fn rows(data: &Map<String, Value>) -> Vec<String> {
    let listed = |kind| {
        data.get(kind)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let named = [("achievements", ""), ("stats", "stat ")]
        .into_iter()
        .flat_map(|(kind, label)| {
            listed(kind)
                .filter_map(|held| held.get("api_name")?.as_str())
                .map(move |name| format!("{label}{name}"))
        });
    let builds = listed("builds")
        .filter_map(|held| held.get("build_id")?.as_u64())
        .map(|build_id| build_id.to_string());
    let branches = listed("branches").map(|_| "branch".to_owned());
    named.chain(builds).chain(branches).collect()
}

fn held(data: &Map<String, Value>) -> String {
    let counts: Vec<String> = data
        .iter()
        .filter_map(|(kind, held)| Some(format!("{kind}: {}", held.as_array()?.len())))
        .collect();
    if counts.is_empty() {
        String::new()
    } else {
        format!(" It holds {}.", counts.join(", "))
    }
}

fn for_a_tool(line: &str, job: &Job) -> String {
    let tool = job.tool.name();
    let line = if job.full_access {
        line.to_owned()
    } else {
        line.replace(BY_DEFAULT, "")
            .replace(FIRST_BUILD, FIRST_BUILD_BY_PERSON)
    };
    line.replace(BY_SCRIPT, &format!(", then call {tool} again"))
        .replace(
            NAME_AN_ACCOUNT,
            &format!("Ask the person to run steamship login at a terminal, then call {tool} again"),
        )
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
        (Tool::Check, ..) if job.args.iter().any(|arg| arg == "--scripts-only") => {
            "check passed, only the scripts were checked. See report for any notes".to_owned()
        }
        (Tool::Check, ..) => {
            "check passed. See report for any notes and anything not checked".to_owned()
        }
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

// An unpacked archive, as an app's bundle is, and npx have not put steamship on PATH.
fn typed(command: &str) -> String {
    env::current_exe().map_or_else(
        |_| command.to_owned(),
        |program| typed_for(command, installed(), &program, cfg!(windows)),
    )
}

fn typed_for(command: &str, installed: Installed, program: &Path, windows: bool) -> String {
    if installed.on_path() {
        return command.to_owned();
    }
    let path = program.display().to_string();
    let plain = |one: char| one.is_alphanumeric() || r"\/:._-+~".contains(one);
    let run = if installed == Installed::Npx {
        npx(windows)
    } else if !windows {
        format!("\"{path}\"")
    } else if path.chars().all(plain) {
        path
    } else {
        // PowerShell runs a quoted path only after &.
        format!("& '{}'", path.replace('\'', "''"))
    };
    command.replacen("steamship", &run, 1)
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use steamship::mcp::tools::Tool;
    use steamship::mcp::{Outcome, State};
    use steamship::update::Installed;

    use super::{
        BY_SCRIPT, Job, MOST, NAME_AN_ACCOUNT, RECORDS_MOST, ended, login_through_npx, next,
        ordered, outcome, typed, typed_for,
    };

    fn login_for(program: &str, windows: bool) -> String {
        let parts: PathBuf = program.split(['/', '\\']).collect();
        let installed = Installed::of(&parts, |_| false);
        typed_for("steamship login", installed, Path::new(program), windows)
    }

    fn npx_login(windows: bool) -> String {
        let launcher = if windows { "npx.cmd" } else { "npx" };
        let version = env!("CARGO_PKG_VERSION");
        format!("{launcher} -y @aureliolo/steamship@{version} login")
    }

    #[test]
    fn a_program_npx_started_is_run_again_through_npx() {
        for (program, windows) in [
            (
                r"C:\Users\someone\npm-cache\_npx\0a1b\node_modules\@aureliolo\steamship-win32-x64\bin\steamship.exe",
                true,
            ),
            (
                "/home/someone/.npm/_npx/0a1b/node_modules/@aureliolo/steamship-linux-x64/bin/steamship",
                false,
            ),
        ] {
            assert_eq!(login_for(program, windows), npx_login(windows));
        }
    }

    #[test]
    fn a_program_off_the_path_is_named_as_its_terminal_runs_it() {
        assert_eq!(
            login_for(r"C:\tools\steamship.exe", true),
            r"C:\tools\steamship.exe login"
        );
        assert_eq!(
            login_for(r"C:\Someone's tools\steamship.exe", true),
            r"& 'C:\Someone''s tools\steamship.exe' login"
        );
        assert_eq!(
            login_for("/opt/my tools/steamship", false),
            "\"/opt/my tools/steamship\" login"
        );
    }

    #[test]
    fn a_report_read_through_npx_names_the_login_npx_runs() {
        let said = lines(&["run steamship login"]);
        let kept = ended(
            &job(Tool::Check, false),
            false,
            Some(3_i32),
            said.clone(),
            "",
        );
        assert_eq!(kept.report, said);
        for windows in [true, false] {
            let mut outcome = Outcome::new(State::NeedsLogin, "run steamship login".to_owned());
            outcome.report = lines(&["    run steamship login --web-api-key-only", "steamship ci"]);
            login_through_npx(&mut outcome, windows);
            let login = npx_login(windows);
            assert_eq!(outcome.summary, format!("run {login}"));
            assert_eq!(
                outcome.report,
                [
                    format!("    run {login} --web-api-key-only"),
                    "steamship ci".to_owned()
                ]
            );
        }
    }

    fn job(tool: Tool, json: bool) -> Job {
        Job {
            tool,
            args: Vec::new(),
            directory: PathBuf::new(),
            json,
            log: None,
            notes: Vec::new(),
            full_access: false,
        }
    }

    fn lines(of: &[&str]) -> Vec<String> {
        of.iter().copied().map(str::to_owned).collect()
    }

    #[test]
    fn only_a_command_without_data_reports_what_it_printed() {
        let ran = |json, printed| {
            outcome(
                &job(Tool::Command, json),
                Some(0_i32),
                lines(&["said"]),
                printed,
            )
        };
        assert_eq!(ran(false, "one\ntwo\n").report, ["said", "one", "two"]);
        assert_eq!(ran(true, "{\"count\":1}\n").report, ["said"]);
    }

    #[test]
    fn only_the_command_tool_is_told_how_a_terminal_would_do_it() {
        let said = format!("  \u{2717} no origin{BY_SCRIPT}. {NAME_AN_ACCOUNT}");
        let ran = |tool| outcome(&job(tool, false), Some(2_i32), lines(&[&said]), "").summary;
        assert_eq!(
            ran(Tool::Check),
            "no origin, then call check again. Ask the person to run steamship login at a \
             terminal, then call check again"
        );
        assert_eq!(ran(Tool::Command), said.replace('\u{2717}', "").trim());
    }

    #[test]
    fn data_is_left_out_once_it_and_the_report_pass_the_limit_with_how_to_ask_for_less() {
        let ran = |tool, size: usize, said: &[&str]| {
            let printed = format!("{{\"a\":\"{}\"}}", "x".repeat(size.saturating_sub(8)));
            assert_eq!(printed.len(), size);
            outcome(&job(tool, true), Some(0_i32), lines(said), &printed)
        };
        let told =
            |given: &Outcome, what: &str| given.report.iter().any(|line| line.ends_with(what));

        assert!(ran(Tool::Builds, MOST, &[]).data.is_some());
        let over = ran(Tool::Builds, MOST.saturating_add(1), &[]);
        assert_eq!(over.data, None);
        assert!(told(&over, "Call builds with a smaller count"), "{over:?}");

        let line = "y".repeat(99);
        let fits = [line.as_str(); 100];
        let one_more = [line.as_str(); 101];
        let half = MOST.div_euclid(2);
        assert!(ran(Tool::Builds, half, &fits).data.is_some());
        let both = ran(Tool::Builds, half, &one_more);
        assert_eq!(both.data, None);
        assert!(told(&both, "Call builds with a smaller count"), "{both:?}");

        assert!(ran(Tool::Records, RECORDS_MOST, &[]).data.is_some());
        let records = ran(Tool::Records, RECORDS_MOST.saturating_add(1), &[]);
        assert_eq!(records.data, None);
        assert_eq!(
            records.report,
            [
                "data is left out, as it makes the result over 40,000 characters. Call records \
                 with compare true, which lists only the differences"
            ]
        );
    }

    #[test]
    fn achievements_lose_their_icons_addresses_only_when_they_need_the_room() {
        let ran = |size: usize| {
            let printed = |name: &str| {
                format!(
                    r#"{{"achievements":[{{"api_name":"{name}","icon":"w","icon_locked":null}}]}}"#
                )
            };
            let name = "x".repeat(size.saturating_sub(printed("").len()));
            assert_eq!(printed(&name).len(), size);
            outcome(
                &job(Tool::Records, true),
                Some(0_i32),
                Vec::new(),
                &printed(&name),
            )
        };
        let first = |given: Outcome| {
            let data = Value::Object(given.data.unwrap());
            data.pointer("/achievements/0").unwrap().clone()
        };

        assert_eq!(first(ran(MOST)).get("icon"), Some(&json!("w")));
        let over = ran(MOST.saturating_add(1));
        assert_eq!(
            over.report,
            ["data leaves out the icons' addresses, to make room"]
        );
        let achievement = first(over);
        assert_eq!(achievement.get("icon"), None);
        assert_eq!(achievement.get("icon_locked"), Some(&Value::Null));
    }

    #[test]
    fn the_rows_data_holds_are_not_reported_again_unless_data_is_left_out() {
        let said = [
            "  steam     2 achievements on Steam",
            "  ACH_WIN   Winner: Win one game.",
            "  stat WINS starts at 0",
            "  ACH_WIN_MORE is not one of them",
            "    ACH_WIN is published",
        ];
        let ran = |filler: usize| {
            let printed = json!({
                "achievements": [{"api_name": "ACH_WIN", "name": "x".repeat(filler)}],
                "stats": [{"api_name": "WINS"}],
            });
            outcome(
                &job(Tool::Records, true),
                Some(0_i32),
                lines(&said),
                &printed.to_string(),
            )
        };

        assert_eq!(ran(1).report, [said[0], said[3], said[4]]);
        let over = ran(RECORDS_MOST);
        assert_eq!(over.data, None);
        assert_eq!(
            over.report.first().map(String::as_str),
            Some(
                "data is left out, as it makes the result over 40,000 characters. It holds \
                 achievements: 1, stats: 1. Call records with compare true, which lists only the \
                 differences"
            )
        );
        assert!(over.report.iter().skip(1).eq(&said), "{over:?}");
    }

    #[test]
    fn the_build_and_branch_rows_are_reported_only_when_data_is_left_out() {
        let said = [
            "  steam     1 branch and 1 build",
            "  branch    testing: BuildID 4242",
            "  4242      2026-10-13, 0.1.0, live on testing",
        ];
        let ran = |filler: usize| {
            let printed = json!({
                "branches": [{"name": "testing", "build_id": 4242_u32}],
                "builds": [{"build_id": 4242_u32, "description": "x".repeat(filler)}],
            });
            outcome(
                &job(Tool::Builds, true),
                Some(0_i32),
                lines(&said),
                &printed.to_string(),
            )
        };

        assert_eq!(ran(1).report, [said[0]]);
        let over = ran(MOST);
        assert_eq!(over.data, None);
        assert!(over.report.iter().skip(1).eq(&said), "{over:?}");
    }

    #[test]
    fn a_failures_own_lines_come_first_and_a_run_that_worked_keeps_its_order() {
        let said = [
            "checking",
            "  \u{2717} refused",
            "    why",
            "  carried on",
            "    with this",
        ];
        assert_eq!(
            ordered(State::Failed, lines(&said), lines(&["a note"])),
            [
                "a note",
                "  \u{2717} refused",
                "    why",
                "checking",
                "  carried on",
                "    with this",
            ]
        );
        assert_eq!(ordered(State::Done, lines(&said), Vec::new()), said);
    }

    #[test]
    fn what_to_do_next_names_the_login_only_when_the_failure_asks_for_it() {
        let login = typed("steamship login");
        assert!(login.contains(&env::current_exe().unwrap().display().to_string()));
        let after = |state, said: &[&str]| next(state, &lines(said));

        assert_eq!(after(State::NeedsLogin, &[]), Some(login.clone()));
        let within = ["  \u{2717} no login", "    run steamship login"];
        assert_eq!(after(State::Failed, &within), Some(login.clone()));
        assert_eq!(
            after(
                State::Failed,
                &["  \u{2717} no key: steamship login --web-api-key-only"]
            ),
            Some(format!("{login} --web-api-key-only"))
        );
        assert_eq!(after(State::Done, &within), None);
        assert_eq!(after(State::Failed, &["    run steamship login"]), None);
        assert_eq!(
            after(
                State::Failed,
                &["  \u{2717} refused", "  hint", "    run steamship login"]
            ),
            None
        );
    }

    #[test]
    fn a_refusal_for_several_faults_says_how_many_and_names_the_first() {
        let ran = |code, said: &[&str]| {
            outcome(&job(Tool::Check, false), Some(code), lines(said), "").summary
        };
        let two = [
            "  branch    \u{2717} not on Steam",
            "  \u{2717} refused: first",
            "  \u{2717} refused: second",
        ];
        assert_eq!(ran(2_i32, &two), "2 faults, the first: refused: first");
        assert_eq!(ran(2_i32, &two[..2]), "refused: first");
        assert_eq!(ran(1_i32, &two), "refused: first");
    }

    #[test]
    fn a_check_that_ends_well_says_it_passed_and_points_at_what_it_noted() {
        let said = ["  content   not checked (upload checks it once the game is built)"];
        let mut full = job(Tool::Check, false);
        full.args = vec!["check".into(), "--for-upload".into()];
        let passed = outcome(&full, Some(0_i32), lines(&said), "");
        assert_eq!(
            passed.summary,
            "check passed. See report for any notes and anything not checked"
        );
    }

    #[test]
    fn a_check_of_the_scripts_alone_that_ends_well_says_only_they_were_checked() {
        let mut scripts_only = job(Tool::Check, false);
        scripts_only.args = vec!["check".into(), "--scripts-only".into()];
        assert_eq!(
            outcome(&scripts_only, Some(0_i32), Vec::new(), "").summary,
            "check passed, only the scripts were checked. See report for any notes"
        );
    }

    #[test]
    fn only_status_takes_a_missing_login_as_its_answer() {
        let answers =
            |tool, code| outcome(&job(tool, false), Some(code), lines(&["said"]), "").answers;
        assert!(answers(Tool::Status, 3_i32));
        assert!(!answers(Tool::Status, 1_i32));
        assert!(!answers(Tool::Records, 3_i32));
    }

    #[test]
    fn an_upload_that_finished_as_the_cancel_arrived_still_says_its_build_id() {
        let job = job(Tool::Upload, true);
        let printed = r#"{"build_id":4242,"live":false}"#;
        let finished = ended(&job, true, Some(0_i32), Vec::new(), printed);
        assert_eq!(finished.summary, "BuildID 4242 is uploaded");
        let stopped = ended(&job, true, Some(1_i32), Vec::new(), "");
        assert_eq!(stopped.state, State::Cancelled);
        assert_eq!(
            stopped.next.as_deref(),
            Some("Call builds to see whether the upload arrived")
        );
    }
}
