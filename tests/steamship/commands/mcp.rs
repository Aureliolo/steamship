use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Write as _};
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rmcp::model::{CallToolRequestParams, ProtocolVersion};
use rmcp::service::{ClientLifecycleMode, serve_client_with_lifecycle};
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};
use steamship::mcp::tools::FULL_ACCESS_HINT;
use steamship::run;
use tempfile::NamedTempFile;
use tokio::process::Command as Spawned;
use tokio::runtime::Builder;
use tokio::time::timeout;

use super::stoppable::{beating, started_beating, stopped_beating};
use super::upload::{BUILDING, settled_inn, testing_live};
#[cfg(windows)]
use crate::shell;
use crate::{
    BETAS, BUILDS, DESCRIBED, Session, UPDATED, at, faked, faked_with, project, pushed,
    pushed_game, saved_login, set_up, steamship, web_api, web_api_variables, with_demo,
};

const PATIENCE: Duration = Duration::from_secs(45);
const LONGEST: Duration = Duration::from_secs(90);

struct Client {
    server: Child,
    input: Option<ChildStdin>,
    said: Receiver<String>,
    log: NamedTempFile,
    last: u64,
    progress: Option<u64>,
}

impl Client {
    fn start(folder: &Path, home: &Path, args: &[&str], variables: &[(&str, &str)]) -> Self {
        let mut given = vec!["mcp"];
        given.extend_from_slice(args);
        let log = NamedTempFile::new().unwrap();
        let mut command = set_up(folder, &given, Some(home), variables);
        let _: &mut Command = command
            .env_remove("CLAUDE_PROJECT_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log.reopen().unwrap());
        let mut server = run::spawn(&mut command).unwrap();
        let output = BufReader::new(server.stdout.take().unwrap());
        let (sender, said) = mpsc::channel();
        let _reading = thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut client = Self {
            input: server.stdin.take(),
            server,
            said,
            log,
            last: 0,
            progress: None,
        };
        let asked = client.ask("initialize", &json!({"protocolVersion": "2025-11-25"}));
        assert_eq!(
            at(&client.reply(asked), "/result/protocolVersion"),
            "2025-11-25"
        );
        client
    }

    fn tell(&mut self, message: &Value) {
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: &Value) -> u64 {
        self.last = self.last.saturating_add(1);
        let id = self.last;
        self.tell(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    fn reply(&mut self, id: u64) -> Value {
        loop {
            let line = self.said.recv_timeout(PATIENCE).unwrap();
            let reply: Value = serde_json::from_str(&line).expect(&line);
            if at(&reply, "/method") == "notifications/progress" {
                let after = at(&reply, "/params/progress").as_u64();
                assert!(after >= Some(10), "{line}");
                self.progress = after;
                continue;
            }
            assert_eq!(at(&reply, "/id"), id, "{line}");
            return reply;
        }
    }

    fn send(&mut self, tool: &str, arguments: &Value) -> u64 {
        let params = json!({
            "name": tool,
            "arguments": arguments,
            "_meta": {"progressToken": "progress"},
        });
        self.ask("tools/call", &params)
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Value {
        let outcome = self.begin(tool, arguments);
        self.finish(outcome)
    }

    fn begin(&mut self, tool: &str, arguments: &Value) -> Value {
        let id = self.send(tool, arguments);
        at(&self.reply(id), "/result/structuredContent")
    }

    fn finish(&mut self, mut outcome: Value) -> Value {
        let began = Instant::now();
        while at(&outcome, "/state") == "running" {
            assert!(began.elapsed() < LONGEST, "{outcome}");
            outcome = self.begin("run_wait", &json!({"run": at(&outcome, "/run")}));
        }
        outcome
    }

    fn silent(&self) {
        assert_eq!(
            self.said.recv_timeout(Duration::from_secs(3)),
            Err(RecvTimeoutError::Timeout)
        );
    }

    fn close(&mut self) -> String {
        drop(self.input.take());
        let began = Instant::now();
        while self.server.try_wait().unwrap().is_none() {
            assert!(began.elapsed() < PATIENCE, "the server did not end");
            thread::sleep(Duration::from_millis(50));
        }
        fs::read_to_string(self.log.path()).unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.input.take());
        if thread::panicking() {
            let _gone = self.server.kill();
        }
        let _ended = self.server.wait();
    }
}

fn sh() -> String {
    #[cfg(windows)]
    let sh = shell().to_str().unwrap().replace('\\', "/");
    #[cfg(unix)]
    let sh = "sh".to_owned();
    sh
}

fn building(steps: &str) -> String {
    format!("build = {:?}\n", [sh(), "-c".to_owned(), steps.to_owned()])
}

fn text(value: &Value) -> String {
    value.to_string()
}

#[test]
fn an_upload_of_an_unreleased_app_reaches_the_test_branch_and_never_asks_for_default() {
    let toml = building("sleep 4; git config --file export/game.txt game.built now");
    let (_temp, root, home) = settled_inn(&toml);
    let (host, requests) = web_api(vec![
        ("200 OK", BETAS),
        ("200 OK", testing_live(4242)),
        ("200 OK", DESCRIBED),
        ("200 OK", UPDATED),
        ("200 OK", BETAS),
        ("200 OK", BUILDS),
    ]);
    let args = ["--allow-build", "true", "--wait", "1"];
    let mut client = Client::start(&root, home.path(), &args, &web_api_variables(&host));

    let first = client.begin("upload", &json!({}));
    assert_eq!(at(&first, "/state"), "running", "{first}");
    assert!(text(&at(&first, "/next")).contains("run_wait"), "{first}");
    let second = client.begin("status", &json!({}));
    assert_eq!(at(&second, "/run"), at(&first, "/run"), "{second}");
    assert_eq!(at(&second, "/state"), "refused", "{second}");
    assert_eq!(
        at(&second, "/summary"),
        "Another run is still going: upload",
        "{second}"
    );
    assert_eq!(
        at(&second, "/next"),
        "Call run_wait with run \"1\" until it ends, then call status again. run_cancel stops it \
         instead",
        "{second}"
    );

    let done = client.finish(first);
    assert_eq!(at(&done, "/state"), "done", "{done}");
    assert_eq!(
        at(&done, "/summary"),
        "BuildID 4242 is live on testing",
        "{done}"
    );
    assert_eq!(at(&done, "/data/branch"), "testing", "{done}");
    assert_eq!(at(&done, "/data/default"), false, "{done}");
    let asked: Vec<String> =
        iter::repeat_with(|| requests.recv_timeout(Duration::from_secs(10)).unwrap())
            .take(6)
            .collect();
    assert!(
        !asked
            .iter()
            .any(|each| each.contains("SetAppBuildLive") || each.contains("betakey=public")),
        "{asked:?}"
    );
}

#[derive(Debug, Clone, Copy)]
enum Ending {
    RunCancel,
    Cancelled,
    InputClosed,
}

fn assert_ending_leaves_nothing_running(
    mut client: Client,
    tool: &str,
    arguments: &Value,
    beat: &Path,
    ending: Ending,
) {
    let id = if matches!(ending, Ending::Cancelled) {
        client.ask("tools/call", &json!({"name": tool, "arguments": arguments}))
    } else {
        client.send(tool, arguments)
    };
    assert!(started_beating(beat), "{ending:?}: never started");
    match ending {
        Ending::RunCancel => {
            let first = at(&client.reply(id), "/result/structuredContent");
            let stopped = client.call("run_cancel", &json!({"run": at(&first, "/run")}));
            assert_eq!(at(&stopped, "/state"), "cancelled", "{stopped}");
        }
        Ending::Cancelled => {
            client.tell(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/cancelled",
                "params": {"requestId": id},
            }));
            client.silent();
        }
        Ending::InputClosed => {
            let log = client.close();
            let ended = format!(
                "steamship mcp: {tool} was stopped\nsteamship mcp: stopped: the input ended\n"
            );
            assert!(log.starts_with("steamship mcp: started\n"), "{log}");
            assert!(log.ends_with(&ended), "{log}");
        }
    }
    assert!(stopped_beating(beat), "{ending:?}: still running");
}

#[test]
fn cancelling_a_long_run_or_closing_the_input_leaves_no_steamcmd_and_no_build_command_running() {
    for ending in [Ending::RunCancel, Ending::Cancelled, Ending::InputClosed] {
        let wait = if matches!(ending, Ending::Cancelled) {
            "100"
        } else {
            "1"
        };
        let marks = tempfile::tempdir().unwrap();
        let built = marks.path().join("build");
        let (_temp, root) = pushed_game(Some(&building(&beating(&built))));
        let builder_home = faked();
        let args = ["--allow-build", "true", "--wait", wait];
        let client = Client::start(&root, builder_home.path(), &args, &[]);
        assert_ending_leaves_nothing_running(client, "upload", &json!({}), &built, ending);

        let cmd = marks.path().join("steamcmd");
        let home = faked_with(&format!("#!/bin/sh\n{}\n", beating(&cmd)));
        saved_login(home.path());
        let (game, script) = project(true);
        let scripted = game.path().join("gate (x86) 1a2b");
        let waiting = Client::start(&scripted, home.path(), &["--wait", wait], &[]);
        let arguments = json!({"script": script, "version": "1.4.0"});
        assert_ending_leaves_nothing_running(waiting, "dry_run", &arguments, &cmd, ending);
    }
}

#[test]
fn a_call_that_takes_long_tells_the_app_that_it_is_still_going() {
    let marks = tempfile::tempdir().unwrap();
    let built = marks.path().join("build");
    let (_temp, root) = pushed_game(Some(&building(&beating(&built))));
    let home = faked();
    let args = ["--allow-build", "true", "--wait", "20"];
    let mut client = Client::start(&root, home.path(), &args, &[]);
    let first = client.begin("upload", &json!({}));
    assert_eq!(at(&first, "/state"), "running", "{first}");
    assert!(client.progress >= Some(10), "{:?}", client.progress);
    let _log = client.close();
}

const PREVIEWED: &str = "#!/bin/sh\n\
    output=\"$HOME/apps/1000/output\"\n\
    mkdir -p \"$output\"\n\
    echo 'Successfully finished AppID 1000 build preview.' > \"$output/app_build_1000.log\"\n";

fn previewing() -> tempfile::TempDir {
    let home = faked_with(PREVIEWED);
    saved_login(home.path());
    home
}

fn root_of(script: &Path) -> PathBuf {
    script.parent().unwrap().parent().unwrap().to_path_buf()
}

fn resolved(folder: &Path) -> String {
    let long = fs::canonicalize(folder).unwrap().display().to_string();
    long.strip_prefix(r"\\?\").unwrap_or(&long).to_owned()
}

#[test]
fn a_folder_outside_the_allowed_ones_is_refused_with_what_to_do_until_full_access() {
    let (_allowed, script) = project(true);
    let allowed = root_of(&script);
    let (_other, other_script) = project(true);
    let other = root_of(&other_script);
    let allowed_name = allowed.to_str().unwrap();
    let (allowed_resolved, other_resolved) = (resolved(&allowed), resolved(&other));
    let home = previewing();
    let dry_run = json!({"script": other_script, "version": "1.4.0"});

    let mut client = Client::start(&allowed, home.path(), &[allowed_name], &[]);
    let args = json!(["mcp", allowed_resolved, other_resolved])
        .to_string()
        .replace(',', ", ");
    for (tool, arguments) in [
        ("check", &json!({"folder": other})),
        ("check", &json!({"script": other_script})),
        ("dry_run", &dry_run),
    ] {
        let refused = client.call(tool, arguments);
        assert_eq!(at(&refused, "/state"), "refused", "{refused}");
        assert!(
            text(&at(&refused, "/summary")).contains("is outside the folders allowed"),
            "{refused}"
        );
        let summary = at(&refused, "/summary");
        assert!(
            summary
                .as_str()
                .unwrap()
                .ends_with(&format!(". Folders allowed: {allowed_resolved}")),
            "{refused}"
        );
        let next = at(&refused, "/next");
        let next = next.as_str().unwrap();
        assert!(
            next.starts_with("Only the person can change this"),
            "{next}"
        );
        assert!(next.contains(&format!("\"args\": {args},")), "{next}");
        assert!(!text(&refused).contains("full-access"), "{refused}");
    }
    let _log = client.close();

    let lifted = [allowed_name, "--full-access", "true", "--wait", "20"];
    let mut trusted = Client::start(&allowed, home.path(), &lifted, &[]);
    let done = trusted.call("dry_run", &dry_run);
    assert_eq!(at(&done, "/state"), "done", "{done}");
    let status = trusted.call("status", &json!({}));
    assert!(text(&status).contains("mcp mode: full access"), "{status}");
    let ran = trusted.call("command", &json!({"args": ["--version"]}));
    assert!(text(&ran).contains("steamship "), "{ran}");
}

#[test]
fn status_and_a_folder_that_is_none_name_the_folders_allowed_without_a_login() {
    let (_one, script) = project(true);
    let (_two, other_script) = project(true);
    let (one, two) = (root_of(&script), root_of(&other_script));
    let names = [one.to_str().unwrap(), two.to_str().unwrap()];
    let listed = format!("{}, {}", resolved(&one), resolved(&two));
    let home = faked();
    let empty = tempfile::tempdir().unwrap();

    for (folder, args, said) in [
        (one.as_path(), &names[..], listed.as_str()),
        (empty.path(), &[], "none"),
        (one.as_path(), &["--full-access"], "any"),
    ] {
        let mut client = Client::start(folder, home.path(), args, &[]);
        let status = client.call("status", &json!({}));
        assert_eq!(at(&status, "/state"), "needs_login", "{status}");
        let report = at(&status, "/report");
        let line = json!(format!("Folders allowed: {said}"));
        assert!(report.as_array().unwrap().contains(&line), "{status}");

        let missing = client.call("check", &json!({"folder": "nowhere"}));
        assert_eq!(
            at(&missing, "/summary"),
            format!(
                "nowhere is no folder. Give folder as an absolute path. Folders allowed: {said}"
            ),
            "{missing}"
        );
        let _log = client.close();
    }
}

#[test]
fn a_refusal_names_a_step_the_tools_or_the_person_can_take() {
    let (_game, script) = project(false);
    let root = root_of(&script);
    let home = faked();
    let mut client = Client::start(&root, home.path(), &["--wait", "20"], &[]);
    let unnamed = client.call("dry_run", &json!({"script": script, "version": "1.4.0"}));
    let said = text(&unnamed);
    assert!(
        said.contains(
            "Ask the person to run steamship login at a terminal, then call dry_run again"
        ),
        "{said}"
    );
    assert!(!said.contains("STEAMSHIP_ACCOUNT"), "{said}");
    drop(client);

    saved_login(home.path());
    let mut signed = Client::start(&root, home.path(), &["--wait", "20"], &[]);
    let loose = text(&signed.call("upload", &json!({})));
    assert!(
        loose.contains("Make it a repository and push it, then call upload again"),
        "{loose}"
    );
    assert!(!loose.contains("--version <version>"), "{loose}");
}

#[test]
fn content_outside_the_games_folder_is_refused_until_full_access() {
    let (_other, other_script) = project(true);
    let elsewhere = root_of(&other_script).join("content");
    let (_game, script) = project(true);
    let vdf = fs::read_to_string(&script).unwrap();
    let elsewhere = elsewhere.to_str().unwrap().replace('\\', "/");
    fs::write(&script, vdf.replace("../content", &elsewhere)).unwrap();
    let root = root_of(&script);
    let home = previewing();
    let dry_run = json!({"script": script, "version": "1.4.0"});

    let mut client = Client::start(&root, home.path(), &["--wait", "20"], &[]);
    let refused = client.call("dry_run", &dry_run);
    assert_eq!(at(&refused, "/state"), "refused", "{refused}");
    assert!(
        text(&at(&refused, "/summary")).contains(&format!(
            "{}, and --inside uploads only what is inside it",
            root.file_name().unwrap().to_str().unwrap()
        )),
        "{refused}"
    );
    assert!(
        text(&at(&refused, "/report")).contains(FULL_ACCESS_HINT),
        "{refused}"
    );
    let _log = client.close();

    let args = ["--full-access", "true", "--wait", "20"];
    let mut trusted = Client::start(&root, home.path(), &args, &[]);
    let done = trusted.call("dry_run", &dry_run);
    assert_eq!(at(&done, "/state"), "done", "{done}");
}

#[test]
fn a_check_of_a_games_scripts_alone_by_folder_needs_no_build_and_no_web_api_key() {
    let (_temp, root) = pushed_game(None);
    fs::remove_dir_all(root.join("export")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let quiet = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];
    let mut client = Client::start(&root, home.path(), &["--wait", "20"], &quiet);

    let done = client.call("check", &json!({"folder": root, "scripts_only": true}));
    assert_eq!(at(&done, "/state"), "done", "{done}");
    assert!(text(&done).contains("scripts checked"), "{done}");
    assert!(!text(&done).contains("steamship achievements"), "{done}");
    assert!(!text(&done).contains("steamship builds"), "{done}");
}

#[test]
fn only_full_access_is_told_that_an_upload_with_default_sets_the_default_branch_live() {
    let (_temp, script) = project(true);
    let written = fs::read_to_string(&script).unwrap();
    fs::write(&script, written.replace("\"testing\"", "\"default\"")).unwrap();
    let home = faked();
    saved_login(home.path());
    let limited: &[&str] = &["--wait", "20"];
    let full: &[&str] = &["--full-access", "true", "--wait", "20"];
    for (args, told) in [(limited, false), (full, true)] {
        let mut client = Client::start(&root_of(&script), home.path(), args, &[]);
        for (tool, arguments) in [
            ("check", json!({"script": script})),
            ("dry_run", json!({"script": script, "version": "0.3.1"})),
        ] {
            let refused = client.call(tool, &arguments);
            assert_eq!(at(&refused, "/state"), "refused", "{refused}");
            let said = text(&refused);
            assert!(said.contains("steamcmd never sets live"), "{said}");
            assert_eq!(said.contains("--default sets it live"), told, "{said}");
        }
    }
}

#[test]
fn without_full_access_an_unbuilt_apps_first_build_is_left_to_the_person_at_a_terminal() {
    let held = r#"{"applist": {"apps": {"app": [
        {"appid": 1000, "app_type": "game", "app_name": "Spacewar"}
    ]}}}"#;
    let (_temp, script) = project(true);
    let written = fs::read_to_string(&script).unwrap();
    fs::write(&script, written.replace("\"testing\"", "\"beta2\"")).unwrap();
    let home = faked();
    let limited: &[&str] = &["--wait", "20"];
    let full: &[&str] = &["--full-access", "true", "--wait", "20"];
    for (args, told) in [(limited, false), (full, true)] {
        let (host, _requests) = web_api(vec![("500 Internal Server Error", ""), ("200 OK", held)]);
        let variables = web_api_variables(&host);
        let mut client = Client::start(&root_of(&script), home.path(), args, &variables);
        let checked = client.call("check", &json!({"script": script}));
        let said = text(&checked);
        assert!(said.contains("until it has."), "{said}");
        assert!(said.contains("Then make beta2 in Steamworks"), "{said}");
        assert_eq!(
            said.contains("--default, sets its first build"),
            told,
            "{said}"
        );
        let left_to_the_person = "While the app is unreleased, the person can set its first build \
                                  live by running steamship upload in the game's folder in a \
                                  terminal.";
        assert_eq!(said.contains(left_to_the_person), !told, "{said}");
    }
}

fn many_achievements(count: usize, description: &str) -> (String, String) {
    let icon = |number: usize, state: u8| {
        format!(
            "https://steamcdn-a.akamaihd.net/steamcommunity/public/images/apps/480/{number:039}{state}.jpg"
        )
    };
    let achievements: Vec<Value> = (0..count)
        .map(|number| {
            json!({
                "name": format!("ACH_VOYAGE_{number:03}"),
                "displayName": format!("Voyage number {number:03}"),
                "description": description,
                "hidden": 0_i32,
                "icon": icon(number, 1),
                "icongray": icon(number, 0),
            })
        })
        .collect();
    let shares: Vec<Value> = (0..count)
        .map(|number| json!({"name": format!("ACH_VOYAGE_{number:03}"), "percent": "12.3"}))
        .collect();
    (
        json!({"game": {"availableGameStats": {"achievements": achievements}}}).to_string(),
        json!({"achievementpercentages": {"achievements": shares}}).to_string(),
    )
}

fn records_of_achievements(count: usize, description: &str) -> Value {
    let (schema, shares) = many_achievements(count, description);
    let (host, _requests) = web_api(vec![("200 OK", schema), ("200 OK", shares)]);
    let (_temp, script) = project(true);
    let home = faked();
    let variables = web_api_variables(&host);
    let mut client = Client::start(
        &root_of(&script),
        home.path(),
        &["--wait", "20"],
        &variables,
    );
    client.call("records", &json!({"kind": "achievements", "app": 480}))
}

#[test]
fn every_one_of_a_hundred_achievements_is_in_what_records_answers() {
    let description = "Sail to the far shore and back without losing a single crate of the cargo, \
                       in one voyage and before the winter storms close the harbour.";
    let answer = records_of_achievements(100, description);
    assert_eq!(at(&answer, "/state"), "done", "{answer}");
    let held = at(&answer, "/data/achievements");
    assert_eq!(held.as_array().map(Vec::len), Some(100), "{answer}");
    assert_eq!(
        at(&answer, "/data/achievements/99"),
        json!({
            "api_name": "ACH_VOYAGE_099",
            "name": "Voyage number 099",
            "description": description,
            "hidden": false,
            "percent": 12.3_f64,
        }),
        "{answer}"
    );
    let report = text(&at(&answer, "/report"));
    assert!(!report.contains("ACH_VOYAGE_"), "{report}");
    assert!(report.contains("100 achievements on Steam"), "{report}");
    assert!(report.contains("leaves out the icons"), "{report}");
}

#[test]
fn records_of_more_achievements_than_fit_says_how_many_there_are_and_what_to_call() {
    let answer = records_of_achievements(500, "Sail to the far shore.");
    assert_eq!(at(&answer, "/state"), "done", "{answer}");
    assert_eq!(at(&answer, "/data"), Value::Null, "{answer}");
    let report = text(&at(&answer, "/report"));
    assert!(report.contains("achievements: 500"), "{report}");
    assert!(report.contains("compare true"), "{report}");
    assert!(report.contains("ACH_VOYAGE_499"), "{report}");
}

#[test]
fn builds_answers_with_each_build_and_branch_once() {
    let builds: serde_json::Map<String, Value> = (0..20_u32)
        .map(|number| {
            let build_id = 20_000_001_u32.saturating_add(number);
            let build = json!({
                "BuildID": build_id,
                "CreationTime": 1_791_910_891_u32,
                "Description": format!("0.1.{number} a1b2c3d4e5f6"),
            });
            (build_id.to_string(), build)
        })
        .collect();
    let builds = json!({"response": {"result": 1_u32, "builds": builds}}).to_string();
    let (host, _requests) = web_api(vec![("200 OK", BETAS.to_owned()), ("200 OK", builds)]);
    let (_temp, script) = project(true);
    let home = faked();
    let variables = web_api_variables(&host);
    let args = ["--wait", "20"];
    let mut client = Client::start(&root_of(&script), home.path(), &args, &variables);

    let answer = client.call("builds", &json!({"app": 480_u32, "count": 20_u32}));
    assert_eq!(at(&answer, "/state"), "done", "{answer}");
    let held = at(&answer, "/data/builds");
    assert_eq!(held.as_array().map(Vec::len), Some(20), "{answer}");
    let report = text(&at(&answer, "/report"));
    assert!(!report.contains("a1b2c3d4e5f6"), "{report}");
    assert!(!report.contains("BuildID 7"), "{report}");
    assert!(report.contains("1 branch and 20 builds"), "{report}");
}

#[test]
fn a_build_command_is_refused_with_the_command_and_the_setting_that_allows_it() {
    let toml = format!("{BUILDING}[demo]\nbuild = [\"git\", \"help\"]\n");
    let (_temp, root, home) = settled_inn(&toml);
    with_demo(&root, "../../export/", crate::DEMO_TYPED);
    pushed(&root, "A demo");
    let quiet = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];

    let mut client = Client::start(&root, home.path(), &["--wait", "20"], &quiet);
    for (tool, arguments, command) in [
        ("upload", &json!({}), "git config --file export/game.txt"),
        ("dry_run", &json!({}), "git config --file export/game.txt"),
        ("upload", &json!({"demo": true}), "git help"),
    ] {
        let refused = client.call(tool, arguments);
        assert_eq!(at(&refused, "/state"), "refused", "{refused}");
        assert!(
            text(&at(&refused, "/summary")).contains(command),
            "{refused}"
        );
        let next = text(&at(&refused, "/next"));
        assert!(next.contains("Only the person can allow this"), "{next}");
        assert!(next.contains("--allow-build true"), "{next}");
    }
    let built = root.join("export").join("game.txt");
    assert!(!fs::read_to_string(&built).unwrap().contains("now"));
    let _log = client.close();

    let args = ["--full-access", "true", "--wait", "20"];
    let mut trusted = Client::start(&root, home.path(), &args, &quiet);
    let done = trusted.call("dry_run", &json!({}));
    assert_eq!(at(&done, "/state"), "done", "{done}");
    assert!(fs::read_to_string(&built).unwrap().contains("now"));
}

#[test]
fn a_build_command_finds_git_told_to_run_nothing_a_repository_names() {
    let toml = building(
        "echo $GIT_CONFIG_COUNT $GIT_CONFIG_KEY_0 $GIT_CONFIG_KEY_1 $GIT_CONFIG_VALUE_1 \
         $GIT_CONFIG_KEY_2 $GIT_CONFIG_VALUE_2 $GIT_TERMINAL_PROMPT > export/game.txt",
    );
    let (_temp, root, home) = settled_inn(&toml);
    let variables = [
        ("STEAMSHIP_NO_UPDATE_CHECK", "1"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "user.name"),
        ("GIT_CONFIG_VALUE_0", "somebody"),
    ];
    let args = ["--allow-build", "true", "--wait", "20"];
    let mut client = Client::start(&root, home.path(), &args, &variables);
    let done = client.call("dry_run", &json!({}));
    assert_eq!(at(&done, "/state"), "done", "{done}");
    assert_eq!(
        fs::read_to_string(root.join("export").join("game.txt"))
            .unwrap()
            .trim(),
        "3 user.name safe.bareRepository explicit core.fsmonitor false 0"
    );
}

#[test]
fn a_server_that_starts_clears_old_build_logs() {
    let home = faked();
    let logs = home.path().join("mcp");
    fs::create_dir_all(&logs).unwrap();
    let old = logs.join("build-1-1.log");
    let long_ago = SystemTime::now() - Duration::from_hours(8 * 24);
    File::create(&old).unwrap().set_modified(long_ago).unwrap();
    let new = logs.join("build-2-1.log");
    drop(File::create(&new).unwrap());
    let mut client = Client::start(home.path(), home.path(), &[], &[]);
    let _log = client.close();
    assert!(!old.exists());
    assert!(new.exists());
}

#[test]
fn a_switch_given_bare_is_true_and_a_folder_after_it_is_told_where_to_go() {
    let (_temp, script) = project(true);
    let home = faked();
    let root = root_of(&script);
    for (args, mode) in [
        (&["--full-access"][..], "full access"),
        (&["--allow-build"], "running build commands"),
        (&["--full-access", "false"], "running no build command"),
    ] {
        let mut client = Client::start(&root, home.path(), args, &[]);
        let status = client.call("status", &json!({}));
        assert!(text(&status).contains(mode), "{args:?}: {status}");
        let _log = client.close();
    }
    let (code, _, stderr) = steamship(&["mcp", "--full-access", "game"], None, &[]);
    assert_eq!(code, Some(2_i32), "{stderr}");
    assert!(
        stderr.contains("a folder goes before the switches"),
        "{stderr}"
    );
    let (_, help, _) = steamship(&["mcp", "--help"], None, &[]);
    assert!(
        help.contains("steamship mcp [FOLDER]... [OPTIONS]"),
        "{help}"
    );
}

#[test]
fn status_answers_without_an_error_when_no_login_is_saved() {
    let (_temp, script) = project(true);
    let home = faked();
    let mut client = Client::start(&root_of(&script), home.path(), &["--wait", "20"], &[]);
    let asked = client.send("status", &json!({}));
    let answer = client.reply(asked);
    let outcome = at(&answer, "/result/structuredContent");
    assert_eq!(at(&outcome, "/state"), "needs_login", "{answer}");
    assert!(text(&at(&outcome, "/next")).contains("login"), "{answer}");
    assert_eq!(at(&answer, "/result/isError"), false, "{answer}");
    let unknown = client.call("run_wait", &json!({"run": "99"}));
    assert_eq!(at(&unknown, "/summary"), "No run has that ID", "{unknown}");
    assert_eq!(
        at(&unknown, "/next"),
        "Call builds to see whether an upload arrived",
        "{unknown}"
    );
}

#[test]
fn a_person_who_types_it_at_a_terminal_is_told_how_to_add_it_to_an_app() {
    let home = tempfile::tempdir().unwrap();
    let steamship = env!("CARGO_BIN_EXE_steamship");
    #[cfg(windows)]
    let line = format!("{steamship} mcp");
    #[cfg(unix)]
    let line = format!("'{steamship}' mcp");
    let mut session = Session::start(&line, home.path());
    session.wait_for("claude mcp add steamship -- steamship mcp");
    assert_eq!(session.end().wait().unwrap(), Some(2_i32));
}

#[test]
#[expect(
    clippy::significant_drop_tightening,
    reason = "cancel takes the client, so nothing is left to drop early"
)]
fn the_official_client_lists_the_tools_and_calls_one_in_both_eras() {
    let (_temp, script) = project(true);
    let home = faked();
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    for lifecycle in [
        ClientLifecycleMode::Initialize,
        ClientLifecycleMode::Discover {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        },
    ] {
        let talk = async {
            let command = set_up(&root_of(&script), &["mcp"], Some(home.path()), &[]);
            let transport = TokioChildProcess::new(Spawned::from(command)).unwrap();
            let client = serve_client_with_lifecycle((), transport, lifecycle)
                .await
                .unwrap();
            let tools = client.list_all_tools().await.unwrap();
            assert_eq!(tools.len(), 8, "{tools:?}");
            let status = client
                .call_tool(CallToolRequestParams::new("status"))
                .await
                .unwrap();
            let said = status.structured_content.unwrap();
            assert!(text(&said).contains("mcp mode: the test branch"), "{said}");
            let _quit = client.cancel().await.unwrap();
        };
        runtime.block_on(async { timeout(PATIENCE, talk).await.unwrap() });
    }
}

fn waiting_for(gate: &Path) -> String {
    format!(
        "i=0; while [ ! -f '{}' ] && [ $i -lt 600 ]; do sleep 0.2; i=$((i+1)); done; \
         git config --file export/game.txt game.built now",
        gate.to_str().unwrap().replace('\\', "/")
    )
}

fn outcome_of(client: &mut Client, id: u64) -> Value {
    at(&client.reply(id), "/result/structuredContent")
}

fn cancel(client: &mut Client, id: u64) {
    client.tell(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": {"requestId": id},
    }));
}

#[test]
fn calls_sent_during_a_run_wait_their_turn_and_answer_with_their_own_results() {
    let marks = tempfile::tempdir().unwrap();
    let gate = marks.path().join("go");
    let (_temp, root, home) = settled_inn(&building(&waiting_for(&gate)));
    let (_other, other_script) = project(true);
    let args = ["--allow-build", "true", "--wait", "100"];
    let quiet = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];
    let mut client = Client::start(&root, home.path(), &args, &quiet);

    let first = client.send("dry_run", &json!({}));
    let second = client.send("status", &json!({}));
    let outside = client.send("check", &json!({"folder": root_of(&other_script)}));
    let dropped = client.send("status", &json!({}));
    let third = client.send("check", &json!({"scripts_only": true}));
    let unknown = client.send("run_wait", &json!({"run": "7"}));
    let refused = outcome_of(&mut client, unknown);
    assert_eq!(at(&refused, "/state"), "refused", "{refused}");
    let ping = client.ask("ping", &json!({}));
    let _pong = client.reply(ping);
    cancel(&mut client, dropped);
    drop(File::create(&gate).unwrap());

    let done = outcome_of(&mut client, first);
    assert_eq!(at(&done, "/state"), "done", "{done}");
    assert_eq!(at(&done, "/run"), "1", "{done}");
    let status = outcome_of(&mut client, second);
    assert_eq!(at(&status, "/run"), "2", "{status}");
    assert!(text(&status).contains("mcp mode"), "{status}");
    let kept_out = outcome_of(&mut client, outside);
    assert!(
        text(&kept_out).contains("is outside the folders allowed"),
        "{kept_out}"
    );
    let checked = outcome_of(&mut client, third);
    assert_eq!(at(&checked, "/run"), "3", "{checked}");
    assert!(text(&checked).contains("scripts checked"), "{checked}");
    client.silent();
}

#[test]
fn a_call_that_waited_too_long_for_its_turn_is_refused_and_never_runs() {
    let marks = tempfile::tempdir().unwrap();
    let gate = marks.path().join("go");
    let (_temp, root, home) = settled_inn(&building(&waiting_for(&gate)));
    let args = ["--allow-build", "true", "--wait", "1"];
    let quiet = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];
    let mut client = Client::start(&root, home.path(), &args, &quiet);

    let first = client.begin("dry_run", &json!({}));
    assert_eq!(at(&first, "/state"), "running", "{first}");
    let late = client.begin("upload", &json!({}));
    assert_eq!(at(&late, "/state"), "refused", "{late}");
    assert_eq!(
        at(&late, "/next"),
        "Call run_wait with run \"1\" until it ends, then call upload again. run_cancel stops it \
         instead",
        "{late}"
    );
    drop(File::create(&gate).unwrap());
    let done = client.finish(first);
    assert_eq!(at(&done, "/state"), "done", "{done}");
    let after = client.call("status", &json!({}));
    assert_eq!(at(&after, "/run"), "2", "{after}");
}

#[test]
fn a_call_sent_once_a_run_has_gone_on_past_the_wait_is_refused_at_once() {
    let marks = tempfile::tempdir().unwrap();
    let gate = marks.path().join("go");
    let (_temp, root, home) = settled_inn(&building(&waiting_for(&gate)));
    let args = ["--allow-build", "true", "--wait", "4"];
    let quiet = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];
    let mut client = Client::start(&root, home.path(), &args, &quiet);

    let first = client.begin("dry_run", &json!({}));
    assert_eq!(at(&first, "/state"), "running", "{first}");
    thread::sleep(Duration::from_millis(500));
    let asked = Instant::now();
    let late = client.begin("status", &json!({}));
    assert!(asked.elapsed() < Duration::from_secs(2), "{late}");
    assert_eq!(at(&late, "/state"), "refused", "{late}");
    assert_eq!(at(&late, "/run"), "1", "{late}");
    drop(File::create(&gate).unwrap());
    let done = client.finish(first);
    assert_eq!(at(&done, "/state"), "done", "{done}");
}

#[test]
fn a_call_that_started_after_waiting_is_stopped_when_it_is_cancelled() {
    let marks = tempfile::tempdir().unwrap();
    let beat = marks.path().join("beat");
    let (_temp, root) = pushed_game(Some(&building(&beating(&beat))));
    let home = faked();
    let args = ["--allow-build", "true", "--wait", "100"];
    let mut client = Client::start(&root, home.path(), &args, &[]);

    let first = client.send("dry_run", &json!({}));
    let second = client.send("dry_run", &json!({}));
    assert!(started_beating(&beat), "never started");
    let asked_to_stop = client.send("run_cancel", &json!({"run": "1"}));
    for id in [first, asked_to_stop] {
        let stopped = outcome_of(&mut client, id);
        assert_eq!(at(&stopped, "/state"), "cancelled", "{stopped}");
    }
    fs::remove_file(&beat).unwrap();
    assert!(started_beating(&beat), "the queued call never started");
    cancel(&mut client, second);
    assert!(stopped_beating(&beat), "still running");
    let ping = client.ask("ping", &json!({}));
    let _pong = client.reply(ping);
}
