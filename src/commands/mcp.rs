use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, BufRead as _, BufReader, IsTerminal as _, PipeReader, Write as _};
use std::mem;
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use steamship::cli::{self, FAILED, REFUSED};
use steamship::mcp::tools::Tool;
use steamship::mcp::{self, Call, Incoming, Outcome, Session, State};
use steamship::show;

use super::exit::fail;
use super::ready::home;

mod plan;
mod report;

use plan::{Folders, Job};

const POLL: Duration = Duration::from_millis(200);
const PROGRESS: Duration = Duration::from_secs(10);
const RUNNING_LINES: usize = 10;
const LOGS_KEPT: Duration = Duration::from_hours(7 * 24);

pub(crate) fn mcp_in(request: &cli::Mcp) -> ExitCode {
    if io::stdin().is_terminal() {
        how_to_add();
        return ExitCode::from(REFUSED);
    }
    let folders = match Folders::new(request) {
        Ok(folders) => folders,
        Err(why) => return fail(&why, REFUSED),
    };
    let (home, program) = match (home(), env::current_exe()) {
        (Ok(home), Ok(program)) => (home, program),
        (Err(code), _) => return code,
        (_, Err(error)) => return fail(&format!("steamship's own path: {error}"), FAILED),
    };
    clear_old_logs(&home.join("mcp"), SystemTime::now());
    let (events, received) = mpsc::channel();
    let reader = events.clone();
    drop(thread::spawn(move || read(&reader)));
    log("started");
    let mut server = Server {
        session: Session::new(request.full_access),
        folders,
        home,
        program,
        wait: Duration::from_secs(request.wait),
        events,
        runs: BTreeMap::new(),
        running: None,
        waiters: Vec::new(),
    };
    let why = server.serve(&received);
    server.stop();
    log(why);
    ExitCode::SUCCESS
}

fn clear_old_logs(folder: &Path, now: SystemTime) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let build_log = entry.file_name().to_string_lossy().starts_with("build-")
            && path.extension().is_some_and(|extension| extension == "log");
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > LOGS_KEPT);
        if build_log && old {
            let _kept = fs::remove_file(path);
        }
    }
}

fn how_to_add() {
    show::note("steamship mcp is started by an AI app, not typed at a terminal. To add it:");
    show::note("Claude Code: claude mcp add steamship -- steamship mcp");
    show::note("Codex: codex mcp add steamship -- steamship mcp <the game's folder>");
    show::note("Any other app: command steamship, arguments mcp and the game's folder");
}

fn log(line: &str) {
    let _lost = writeln!(io::stderr(), "steamship mcp: {line}");
}

enum Event {
    Line(Vec<u8>),
    Ended,
    Finished(u32, Box<Outcome>),
}

fn read(events: &Sender<Event>) {
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    while matches!(mcp::read_line(&mut input, &mut line), Ok(true)) {
        if events.send(Event::Line(line.clone())).is_err() {
            return;
        }
    }
    let _gone = events.send(Event::Ended);
}

struct Run {
    tool: &'static str,
    cancel: Arc<AtomicBool>,
    lines: Arc<Mutex<Vec<String>>>,
    worker: Option<JoinHandle<()>>,
    finished: Option<Box<Outcome>>,
    since: Instant,
}

struct Waiter {
    call: Call,
    run: Option<u32>,
    started: bool,
    since: Instant,
    told: Instant,
}

struct Server {
    session: Session,
    folders: Folders,
    home: PathBuf,
    program: PathBuf,
    wait: Duration,
    events: Sender<Event>,
    runs: BTreeMap<u32, Run>,
    running: Option<u32>,
    waiters: Vec<Waiter>,
}

impl Server {
    fn serve(&mut self, received: &Receiver<Event>) -> &'static str {
        loop {
            let sent = match received.recv_timeout(POLL) {
                Ok(Event::Line(line)) => self.line(&line),
                Ok(Event::Finished(run, outcome)) => self.finished(run, outcome),
                Ok(Event::Ended) | Err(RecvTimeoutError::Disconnected) => {
                    return "stopped: the input ended";
                }
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            if sent.and_then(|()| self.tick()).is_err() {
                return "stopped: the output closed";
            }
        }
    }

    fn line(&mut self, line: &[u8]) -> io::Result<()> {
        match self.session.receive(line) {
            Incoming::Reply(reply) => send(&reply),
            Incoming::Call(call) => self.call(call),
            Incoming::Cancelled(id) => {
                self.cancelled(&id);
                Ok(())
            }
            Incoming::Nothing => Ok(()),
        }
    }

    fn cancelled(&mut self, id: &Value) {
        let Some(at) = self.waiters.iter().position(|waiter| waiter.call.id == *id) else {
            return;
        };
        let waiter = self.waiters.remove(at);
        if let (true, Some(run)) = (waiter.started, waiter.run) {
            self.cancel(run);
        }
    }

    fn cancel(&self, run: u32) {
        if let Some(run) = self.runs.get(&run) {
            run.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn call(&mut self, call: Call) -> io::Result<()> {
        log(&format!("called {}", call.tool.name()));
        if matches!(call.tool, Tool::RunWait | Tool::RunCancel) {
            return self.about_a_run(call);
        }
        let long = self
            .running
            .and_then(|run| self.runs.get(&run))
            .is_some_and(|run| run.since.elapsed() >= self.wait);
        if long {
            return answer(&call, &self.not_its_turn(call.tool));
        }
        self.waiters.push(Waiter::new(call, None));
        self.start_next()
    }

    fn start_next(&mut self) -> io::Result<()> {
        while self.running.is_none() {
            let Some(at) = self.waiters.iter().position(|waiter| waiter.run.is_none()) else {
                break;
            };
            let mut waiter = self.waiters.remove(at);
            let run = self.last_run().saturating_add(1);
            let log_file = self
                .home
                .join("mcp")
                .join(format!("build-{}-{run}.log", process::id()));
            match self.folders.job(&waiter.call, log_file) {
                Ok(job) => {
                    self.start(run, job);
                    waiter.run = Some(run);
                    waiter.started = true;
                    self.waiters.push(waiter);
                }
                Err(outcome) => answer(&waiter.call, &outcome)?,
            }
        }
        Ok(())
    }

    fn last_run(&self) -> u32 {
        u32::try_from(self.runs.len()).unwrap_or(u32::MAX)
    }

    fn not_its_turn(&self, tool: Tool) -> Outcome {
        let run = self.last_run();
        let mut outcome = self.still_running(run, "Another run is still going");
        outcome.state = State::Refused;
        outcome.next = Some(format!(
            "Call run_wait with run \"{run}\" until it ends, then call {} again. run_cancel stops \
             it instead",
            tool.name()
        ));
        outcome
    }

    fn about_a_run(&mut self, call: Call) -> io::Result<()> {
        let named = call.arguments.get("run").and_then(Value::as_str);
        let found = named
            .and_then(|named| named.parse::<u32>().ok())
            .and_then(|number| Some((number, self.runs.get(&number)?)));
        let Some((number, run)) = found else {
            let mut outcome = Outcome::new(State::Refused, "No run has that ID".to_owned());
            outcome.next = Some("Call builds to see whether an upload arrived".to_owned());
            return answer(&call, &outcome);
        };
        if let Some(outcome) = &run.finished {
            return answer(&call, outcome);
        }
        if call.tool == Tool::RunCancel {
            self.cancel(number);
        }
        self.waiters.push(Waiter::new(call, Some(number)));
        Ok(())
    }

    fn start(&mut self, number: u32, job: Job) {
        let cancel = Arc::new(AtomicBool::new(false));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let tool = job.tool.name();
        let program = self.program.clone();
        let events = self.events.clone();
        let (stop, said) = (Arc::clone(&cancel), Arc::clone(&lines));
        let worker = thread::spawn(move || {
            let outcome = report::run(&program, &job, &stop, &said);
            let _gone = events.send(Event::Finished(number, Box::new(outcome)));
        });
        drop(self.runs.insert(
            number,
            Run {
                tool,
                cancel,
                lines,
                worker: Some(worker),
                finished: None,
                since: Instant::now(),
            },
        ));
        self.running = Some(number);
    }

    fn finished(&mut self, number: u32, mut outcome: Box<Outcome>) -> io::Result<()> {
        outcome.run = Some(number.to_string());
        self.running = None;
        let Some(run) = self.runs.get_mut(&number) else {
            return Ok(());
        };
        log(&format!("{} ended: {}", run.tool, outcome.state.name()));
        let (done, waiting): (Vec<_>, Vec<_>) = mem::take(&mut self.waiters)
            .into_iter()
            .partition(|waiter| waiter.run == Some(number));
        self.waiters = waiting;
        let sent = done
            .iter()
            .try_for_each(|waiter| answer(&waiter.call, &outcome));
        run.finished = Some(outcome);
        sent
    }

    fn still_running(&self, number: u32, summary: &str) -> Outcome {
        let mut outcome = Outcome::new(State::Running, summary.to_owned());
        if let Some(run) = self.runs.get(&number) {
            outcome.summary = format!("{summary}: {}", run.tool);
            if let Ok(lines) = run.lines.lock() {
                let from = lines.len().saturating_sub(RUNNING_LINES);
                outcome.report = lines.iter().skip(from).cloned().collect();
            }
        }
        outcome.run = Some(number.to_string());
        outcome.next = Some(format!("Call run_wait with run \"{number}\""));
        outcome
    }

    fn tick(&mut self) -> io::Result<()> {
        let now = Instant::now();
        let wait = self.wait;
        let (due, waiting): (Vec<_>, Vec<_>) = mem::take(&mut self.waiters)
            .into_iter()
            .partition(|waiter| now.duration_since(waiter.since) >= wait);
        self.waiters = waiting;
        for waiter in due {
            let outcome = match waiter.run {
                Some(run) => self.still_running(run, "Still running"),
                None => self.not_its_turn(waiter.call.tool),
            };
            answer(&waiter.call, &outcome)?;
        }
        self.start_next()?;
        for waiter in &mut self.waiters {
            let untold = now.duration_since(waiter.told).checked_sub(PROGRESS);
            let (Some(token), Some(_)) = (&waiter.call.progress, untold) else {
                continue;
            };
            waiter.told = now;
            let said = waiter
                .run
                .and_then(|run| self.runs.get(&run))
                .and_then(|run| run.lines.lock().ok()?.last().cloned());
            send(&mcp::progress(
                token,
                now.duration_since(waiter.since).as_secs(),
                said.as_deref().unwrap_or_default(),
            ))?;
        }
        Ok(())
    }

    fn stop(&mut self) {
        let Some(run) = self.running.and_then(|run| self.runs.get_mut(&run)) else {
            return;
        };
        run.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = run.worker.take() {
            let _ended = worker.join();
        }
        log(&format!("{} was stopped", run.tool));
    }
}

impl Waiter {
    fn new(call: Call, run: Option<u32>) -> Self {
        let now = Instant::now();
        Self {
            call,
            run,
            started: false,
            since: now,
            told: now,
        }
    }
}

fn answer(call: &Call, outcome: &Outcome) -> io::Result<()> {
    send(&mcp::result(&call.id, call.era, outcome))
}

fn send(message: &Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{message}")?;
    out.flush()
}

pub(crate) fn lines_of(pipe: PipeReader, into: &Mutex<Vec<String>>) {
    for line in BufReader::new(pipe).split(b'\n') {
        let Ok(line) = line else {
            return;
        };
        if let Ok(mut lines) = into.lock() {
            lines.push(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::path::PathBuf;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant, SystemTime};

    use steamship::cli;
    use steamship::mcp::{Outcome, Session, State};

    use super::{Folders, Run, Server, clear_old_logs};

    #[test]
    fn a_run_that_ends_frees_the_server_for_the_next_call() {
        let request = cli::Mcp {
            folders: Vec::new(),
            allow_build: false,
            full_access: false,
            wait: 0,
        };
        let run = Run {
            tool: "status",
            cancel: Arc::default(),
            lines: Arc::default(),
            worker: None,
            finished: None,
            since: Instant::now(),
        };
        let mut server = Server {
            session: Session::new(false),
            folders: Folders::new(&request).unwrap(),
            home: PathBuf::new(),
            program: PathBuf::new(),
            wait: Duration::ZERO,
            events: mpsc::channel().0,
            runs: BTreeMap::from([(1, run)]),
            running: Some(1),
            waiters: Vec::new(),
        };
        let outcome = Box::new(Outcome::new(State::Done, String::new()));

        server.finished(1, outcome).unwrap();

        assert_eq!(server.running, None);
        assert!(server.runs.values().all(|held| held.finished.is_some()));
    }

    #[test]
    fn only_build_logs_older_than_seven_days_are_cleared() {
        let temp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let week = 7 * 24 * 60 * 60_u64;
        for (name, age) in [
            ("build-1-1.log", week + 1),
            ("build-2-1.log", week),
            ("build-3-1.txt", week + 1),
            ("other.log", week + 1),
        ] {
            let file = File::create(temp.path().join(name)).unwrap();
            file.set_modified(now - Duration::from_secs(age)).unwrap();
        }
        clear_old_logs(temp.path(), now);
        clear_old_logs(&temp.path().join("missing"), now);
        let mut left: Vec<_> = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["build-2-1.log", "build-3-1.txt", "other.log"]);
    }
}
