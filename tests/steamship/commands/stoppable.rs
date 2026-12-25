use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, PipeReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use steamship::run::{self, Stoppable};

#[cfg(windows)]
use crate::shell;
use crate::{common, faked, faked_with, project, pushed_game};

#[derive(Clone, Copy, Debug)]
enum During {
    Build,
    Steamcmd,
}

struct Upload {
    _marks: tempfile::TempDir,
    _project: tempfile::TempDir,
    home: tempfile::TempDir,
    folder: PathBuf,
    args: Vec<String>,
    beat: PathBuf,
}

pub(super) fn beating(beat: &Path) -> String {
    format!(
        "i=0; while [ $i -lt 600 ]; do echo >> '{}'; sleep 0.2; i=$((i+1)); done",
        beat.to_str().unwrap().replace('\\', "/")
    )
}

fn upload_hanging(during: During) -> Upload {
    let marks = tempfile::tempdir().unwrap();
    let beat = marks.path().join("beat");
    let typed = |args: &[&str]| args.iter().copied().map(str::to_owned).collect();
    match during {
        During::Steamcmd => {
            let home = faked_with(&format!("#!/bin/sh\n{}\n", beating(&beat)));
            let (game, script) = project(true);
            let args = typed(&[
                "--parent-pipe",
                "upload",
                script.to_str().unwrap(),
                "--version",
                "1.4.0",
                "--account",
                "build_bot",
            ]);
            Upload {
                folder: game.path().to_owned(),
                _marks: marks,
                _project: game,
                home,
                args,
                beat,
            }
        }
        During::Build => {
            #[cfg(windows)]
            let sh = shell().to_str().unwrap().replace('\\', "/");
            #[cfg(unix)]
            let sh = "sh".to_owned();
            let build = [sh, "-c".to_owned(), beating(&beat)];
            let (game, root) = pushed_game(Some(&format!("build = {build:?}\n")));
            Upload {
                folder: root,
                _marks: marks,
                _project: game,
                home: faked(),
                args: typed(&["--parent-pipe", "upload"]),
                beat,
            }
        }
    }
}

fn start(folder: &Path, home: &Path, args: &[String]) -> (Stoppable, thread::JoinHandle<String>) {
    let mut set: Vec<(OsString, OsString)> = [
        ("STEAMSHIP_NO_UPDATE_CHECK", "1"),
        ("GITHUB_ACTIONS", "false"),
    ]
    .into_iter()
    .chain(common::store::environment())
    .map(|(name, value)| (name.into(), value.into()))
    .collect();
    set.push(("STEAMSHIP_HOME".into(), home.into()));
    set.push(("GITHUB_OUTPUT".into(), home.join("github_output").into()));
    #[cfg(windows)]
    set.extend([
        ("STEAMSHIP_FAKE_STEAMCMD".into(), shell().into()),
        ("HOME".into(), home.into()),
    ]);
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let (reader, writer) = io::pipe().unwrap();
    let steamship = Stoppable::start(
        Path::new(env!("CARGO_BIN_EXE_steamship")),
        &args,
        &set,
        folder,
        writer.try_clone().unwrap(),
        writer,
    )
    .unwrap();
    (steamship, reading(reader))
}

fn reading(mut pipe: PipeReader) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut said = Vec::new();
        let _: usize = pipe.read_to_end(&mut said).unwrap();
        String::from_utf8_lossy(&said).into_owned()
    })
}

fn beats(beat: &Path) -> u64 {
    fs::metadata(beat).map_or(0, |found| found.len())
}

pub(super) fn started_beating(beat: &Path) -> bool {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(60) {
        if beats(beat) > 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

pub(super) fn stopped_beating(beat: &Path) -> bool {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(30) {
        let before = beats(beat);
        thread::sleep(Duration::from_secs(3));
        if beats(beat) == before {
            return true;
        }
    }
    false
}

#[test]
fn stopping_an_upload_leaves_no_steamcmd_and_no_build_command_running() {
    for during in [During::Steamcmd, During::Build] {
        let upload = upload_hanging(during);
        let (mut steamship, said) = start(&upload.folder, upload.home.path(), &upload.args);
        let began = started_beating(&upload.beat);
        let asked = Instant::now();
        let _code: Option<i32> = steamship.stop().unwrap();
        let took = asked.elapsed();
        assert!(stopped_beating(&upload.beat), "{during:?}: still running");
        let said = said.join().unwrap();
        assert!(began, "{during:?}: never started: {said}");
        assert!(took < Duration::from_secs(8), "{during:?}: took {took:?}");
    }
}

#[test]
#[ignore = "a part of the test below, which kills the process it runs in"]
fn the_parent_of_an_upload_that_hangs() {
    let given = |name: &str| env::var(name).unwrap();
    let args: Vec<String> = given("STEAMSHIP_TEST_ARGS")
        .lines()
        .map(str::to_owned)
        .collect();
    let (_steamship, said) = start(
        Path::new(&given("STEAMSHIP_TEST_FOLDER")),
        Path::new(&given("STEAMSHIP_TEST_HOME")),
        &args,
    );
    thread::sleep(Duration::from_secs(120));
    drop(said);
}

#[test]
fn killing_the_parent_of_an_upload_leaves_no_steamcmd_and_no_build_command_running() {
    for during in [During::Steamcmd, During::Build] {
        let upload = upload_hanging(during);
        let mut parent = run::spawn(
            run::command(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "commands::stoppable::the_parent_of_an_upload_that_hangs",
                    "--ignored",
                ])
                .env("STEAMSHIP_TEST_ARGS", upload.args.join("\n"))
                .env("STEAMSHIP_TEST_FOLDER", &upload.folder)
                .env("STEAMSHIP_TEST_HOME", upload.home.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .unwrap();
        let began = started_beating(&upload.beat);
        parent.kill().unwrap();
        let _: ExitStatus = parent.wait().unwrap();
        assert!(began, "{during:?}: never started");
        assert!(stopped_beating(&upload.beat), "{during:?}: still running");
    }
}
