use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufReader, PipeWriter, Read, Write as _};
#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
use std::path::Path;
#[cfg(feature = "fake-steamcmd")]
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(unix)]
use crate::unix as native;
#[cfg(windows)]
use crate::windows as native;

#[must_use]
pub fn command<Program>(program: Program) -> Command
where
    Program: AsRef<OsStr>,
{
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place a command is made, so that every one is made out of sight"
    )]
    #[cfg_attr(
        not(windows),
        expect(unused_mut, reason = "only Windows has a window to keep it from")
    )]
    let mut command = Command::new(program);
    #[cfg(windows)]
    let _: &mut Command = command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// # Errors
/// When the program cannot be started.
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    #[cfg(unix)]
    native::default_sigchld();
    #[cfg(windows)]
    let _handing_down = native::handing_down();
    #[expect(
        clippy::disallowed_methods,
        reason = "the one place the standard library starts a program, with nothing handed down \
                  that is not the program's"
    )]
    command.spawn()
}

/// # Errors
/// When the program cannot be started or what it writes cannot be read.
pub fn output(command: &mut Command) -> io::Result<Output> {
    spawn(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?
    .wait_with_output()
}

const GRACE: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct Stoppable {
    child: native::Stoppable,
    code: Option<i32>,
}

impl Stoppable {
    /// # Errors
    /// When the program cannot be started.
    pub fn start(
        program: &Path,
        args: &[OsString],
        environment: &[(OsString, OsString)],
        directory: &Path,
        output: PipeWriter,
        errors: PipeWriter,
    ) -> io::Result<Self> {
        let child =
            native::Stoppable::start(program, args, environment, directory, output, errors)?;
        Ok(Self { child, code: None })
    }

    /// # Errors
    /// When the program cannot be waited for.
    pub fn wait(&mut self, limit: Duration) -> io::Result<Option<i32>> {
        if self.code.is_none() {
            let unstopped = AtomicBool::new(false);
            self.code = waited(limit, &unstopped, None, |pause| {
                self.child.ended_within(pause)
            })?;
            if self.code.is_some() {
                self.child.stop_all();
            }
        }
        Ok(self.code)
    }

    /// # Errors
    /// When the program cannot be waited for.
    pub fn stop(&mut self) -> io::Result<Option<i32>> {
        self.child.ask_to_end();
        if self.wait(GRACE)?.is_none() {
            self.child.stop_all();
        }
        self.wait(GRACE)
    }
}

#[cfg_attr(
    windows,
    expect(
        clippy::missing_const_for_fn,
        reason = "const only where a job does this, and on Unix a thread does"
    )
)]
pub fn watch_parent_pipe() {
    #[cfg(unix)]
    native::watch_parent_pipe();
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub code: Option<i32>,
    pub output: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct Startup<'file> {
    limit: Duration,
    shown_in: &'file Path,
    from: u64,
}

impl<'file> Startup<'file> {
    #[must_use]
    pub fn new(limit: Duration, shown_in: &'file Path) -> Self {
        Self {
            limit,
            shown_in,
            from: length(shown_in),
        }
    }

    #[must_use]
    pub fn begun(&self) -> bool {
        length(self.shown_in) != self.from
    }

    #[cfg(feature = "fake-steamcmd")]
    fn ready_file(&self) -> PathBuf {
        self.shown_in.with_file_name(READY)
    }

    #[cfg(feature = "fake-steamcmd")]
    fn ready(&self) -> Option<bool> {
        fs::metadata(self.ready_file())
            .ok()
            .map(|found| found.len() > 0)
    }

    /// # Errors
    /// When the ready file cannot be emptied.
    #[cfg(feature = "fake-steamcmd")]
    pub(crate) fn rearm(&self) -> io::Result<()> {
        let file = self.ready_file();
        if file.try_exists()? {
            fs::write(&file, b"")
        } else {
            Ok(())
        }
    }
}

#[cfg(feature = "fake-steamcmd")]
pub(crate) const READY: &str = "steamship-stand-in-ready";

#[cfg(feature = "fake-steamcmd")]
const READY_LOOKS: u32 = 1_200;

/// # Errors
/// When a look fails, or nothing is written to the ready file in [`READY_LOOKS`] looks.
#[cfg(feature = "fake-steamcmd")]
fn readied<Ended, Look>(startup: Option<Startup<'_>>, look: &mut Look) -> io::Result<Option<Ended>>
where
    Look: FnMut(Duration) -> io::Result<Option<Ended>>,
{
    let Some(startup) = startup else {
        return Ok(None);
    };
    for _ in 0..READY_LOOKS {
        if startup.ready() != Some(false) {
            return Ok(None);
        }
        if let Some(ended) = look(POLL)? {
            return Ok(Some(ended));
        }
    }
    if startup.ready() == Some(false) {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "{}: the stand-in wrote nothing to it",
                startup.ready_file().display()
            ),
        ));
    }
    Ok(None)
}

fn length(file: &Path) -> u64 {
    fs::metadata(file).map_or(0, |found| found.len())
}

/// # Errors
/// When the program cannot be started or its output cannot be read.
pub fn run(
    program: &Path,
    args: &[OsString],
    environment: &[(OsString, OsString)],
    directory: &Path,
    limit: Duration,
    hopeless: &'static [&'static str],
    startup: Option<Startup<'_>>,
) -> io::Result<Finished> {
    native::run(
        program,
        args,
        environment,
        directory,
        limit,
        hopeless,
        startup,
    )
}

#[must_use]
#[cfg_attr(
    windows,
    expect(
        clippy::missing_const_for_fn,
        reason = "const only where nothing tells steamship to stop, and on Unix a signal does"
    )
)]
pub fn told() -> Option<&'static str> {
    native::told()
}

#[must_use]
pub fn held(allowed: &[usize], cores: usize) -> &[usize] {
    allowed.get(..cores).unwrap_or(allowed)
}

/// # Errors
/// When the system will not say which processors steamship may run on, or not hold it to some.
#[cfg_attr(
    not(any(windows, target_os = "linux")),
    expect(
        clippy::missing_const_for_fn,
        reason = "only where the system holds no program to some processors is there nothing to call"
    )
)]
pub fn hold_to(cores: usize) -> io::Result<Option<(usize, usize)>> {
    #[cfg(any(windows, target_os = "linux"))]
    return native::hold_to(cores).map(Some);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _: usize = cores;
        Ok(None)
    }
}

pub fn end_as_told() {
    if told().is_some() {
        drop(io::stdout().flush());
        drop(io::stderr().flush());
        native::end_as_told();
    }
}

const POLL: Duration = Duration::from_millis(50);

/// # Errors
/// When a look fails, or a ready file is never written to.
pub(crate) fn waited<Ended, Look>(
    limit: Duration,
    seen: &AtomicBool,
    startup: Option<Startup<'_>>,
    mut look: Look,
) -> io::Result<Option<Ended>>
where
    Look: FnMut(Duration) -> io::Result<Option<Ended>>,
{
    #[cfg(feature = "fake-steamcmd")]
    if let Some(ended) = readied(startup, &mut look)? {
        return Ok(Some(ended));
    }
    let began = Instant::now();
    let deadline = began.checked_add(limit);
    let mut starting = startup.map(|awaited| (awaited, began.checked_add(awaited.limit)));
    loop {
        let start_by = starting.and_then(|(_, by)| by);
        let nearest = deadline.map_or(start_by, |deadline| {
            Some(start_by.map_or(deadline, |by| by.min(deadline)))
        });
        let pause = nearest.map_or(POLL, |nearest| {
            nearest.saturating_duration_since(Instant::now()).min(POLL)
        });
        if let Some(ended) = look(pause)? {
            return Ok(Some(ended));
        }
        if seen.load(Ordering::Relaxed)
            || deadline.is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Ok(None);
        }
        if starting.is_some_and(|(awaited, _)| awaited.begun()) {
            starting = None;
        }
        if starting.is_some_and(|(_, by)| by.is_some_and(|by| Instant::now() >= by)) {
            return Ok(None);
        }
    }
}

/// # Errors
/// When the output cannot be read.
pub fn watch<Output>(output: Output, hopeless: &[&str], seen: &AtomicBool) -> io::Result<Vec<u8>>
where
    Output: Read,
{
    let mut written = Vec::new();
    for byte in BufReader::new(output).bytes() {
        written.push(byte?);
        if hopeless
            .iter()
            .any(|words| written.ends_with(words.as_bytes()))
        {
            seen.store(true, Ordering::Relaxed);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::io::PipeReader;
    use std::sync::mpsc;
    use std::thread;
    #[cfg(windows)]
    use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

    #[test]
    fn a_program_held_to_some_processors_runs_on_the_first_it_may() {
        assert_eq!(held(&[0, 2, 3, 5, 7], 3), [0, 2, 3]);
        assert_eq!(held(&[1, 2], 4), [1, 2]);
        assert_eq!(held(&[1, 2], 2), [1, 2]);
    }

    #[test]
    fn holding_steamship_to_more_processors_than_it_has_leaves_it_every_one() {
        let found = hold_to(usize::MAX).unwrap();
        #[cfg(any(windows, target_os = "linux"))]
        assert!(
            found.is_some_and(|(held, of)| held == of && of > 0),
            "{found:?}"
        );
        #[cfg(not(any(windows, target_os = "linux")))]
        assert_eq!(found, None);
    }

    #[cfg(windows)]
    const SHELL: (&str, &[&str], &str, &str) = (
        r"C:\Windows\System32\cmd.exe",
        &["/d", "/s", "/c"],
        "start /b ping -n 20 127.0.0.1 > nul & ping -n 20 127.0.0.1",
        "start /b ping -n 20 127.0.0.1 > nul & exit 4",
    );
    #[cfg(unix)]
    const SHELL: (&str, &[&str], &str, &str) = (
        "/bin/sh",
        &["-c"],
        "sleep 20 & sleep 20",
        "sleep 20 & exit 4",
    );

    const STOPPED_BY: Duration = Duration::from_secs(10);

    fn shell_args(line: &str) -> Vec<OsString> {
        SHELL
            .1
            .iter()
            .copied()
            .chain([line])
            .map(OsString::from)
            .collect()
    }

    fn shell(line: &str, limit: Duration) -> Finished {
        run(
            Path::new(SHELL.0),
            &shell_args(line),
            &[],
            &env::temp_dir(),
            limit,
            &[],
            None,
        )
        .unwrap()
    }

    #[cfg(windows)]
    const HOPELESS_LINE: &str = "echo no way through& ping -n 20 127.0.0.1 > nul";
    #[cfg(unix)]
    const HOPELESS_LINE: &str = "echo no way through; sleep 20";

    #[test]
    fn stops_a_program_once_it_says_it_never_will_finish() {
        let started = Instant::now();
        let finished = run(
            Path::new(SHELL.0),
            &shell_args(HOPELESS_LINE),
            &[],
            &env::temp_dir(),
            Duration::from_secs(15),
            &["no way through"],
            None,
        )
        .unwrap();
        assert_eq!(finished.code, None);
        assert!(String::from_utf8_lossy(&finished.output).contains("no way through"));
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    struct Trickle<'bytes>(&'bytes [u8]);

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let (Some(first), Some(slot)) = (self.0.first(), buf.first_mut()) else {
                return Ok(0);
            };
            *slot = *first;
            self.0 = self.0.get(1..).unwrap_or_default();
            Ok(1)
        }
    }

    #[test]
    fn words_split_across_reads_are_seen_and_the_output_kept_whole() {
        let written = b"Loading...unable to load trusted SSL root certificates\nConnecting";
        let seen = AtomicBool::new(false);
        let output = watch(
            Trickle(written),
            &["unable to load trusted SSL root certificates"],
            &seen,
        )
        .unwrap();
        assert_eq!(output, written);
        assert!(seen.load(Ordering::Relaxed));
        let unseen = AtomicBool::new(false);
        drop(watch(Trickle(written), &["never said"], &unseen).unwrap());
        assert!(!unseen.load(Ordering::Relaxed));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "a part of the test below, which runs it from a process with no console"]
    fn console_window_of_a_program_started_by_command() {
        let output = output(command("powershell.exe").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$type = [AppDomain]::CurrentDomain.DefineDynamicAssembly( \
                 [Reflection.AssemblyName]::new('Shown'), 'Run').DefineDynamicModule( \
                 'Shown').DefineType('Console', 'Public'); \
             $type.DefinePInvokeMethod('GetConsoleWindow', 'kernel32.dll', 'Public, Static', \
                 'Standard', [IntPtr], [Type[]] @(), 'Winapi', \
                 'Auto').SetImplementationFlags('PreserveSig'); \
             ($type.CreateType())::GetConsoleWindow()",
        ]))
        .unwrap();
        println!(
            "console window: {}\n{}",
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_program_started_without_a_console_opens_no_window() {
        let output = output(
            command(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "run::tests::console_window_of_a_program_started_by_command",
                    "--ignored",
                    "--nocapture",
                ])
                .creation_flags(DETACHED_PROCESS),
        )
        .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("console window: 0\n"), "{said}");
    }

    #[test]
    fn hears_both_streams_and_the_exit_code() {
        let finished = shell("echo out&& echo err 1>&2&& exit 3", Duration::from_secs(30));
        let output = String::from_utf8_lossy(&finished.output);
        assert_eq!(finished.code, Some(3_i32), "{output:?}");
        assert!(
            output.contains("out") && output.contains("err"),
            "{output:?}"
        );
    }

    #[test]
    fn stops_everything_it_started_once_its_time_is_up() {
        let started = Instant::now();
        let finished = shell(SHELL.2, Duration::from_secs(2));
        assert_eq!(finished.code, None);
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_stopped_at_its_limit_and_not_a_look_later() {
        // Loaded macOS runners oversleep a pause, so longer limits are left to
        // `a_limit_between_whole_pauses_is_not_run_past`.
        for limit in [Duration::ZERO, Duration::from_millis(1)] {
            let sooner = (0_i32..40_i32)
                .filter(|_| {
                    let started = Instant::now();
                    let finished = shell("sleep 10", limit);
                    assert_eq!(finished.code, None);
                    let took = started.elapsed();
                    assert!(took < Duration::from_secs(5), "took {took:?} at {limit:?}");
                    took < Duration::from_millis(50)
                })
                .count();
            assert!(
                sooner > 20,
                "{sooner} of 40 runs took under 50ms at {limit:?}"
            );
        }
    }

    fn looked<Answer>(
        limit: Duration,
        seen: &AtomicBool,
        mut answer: Answer,
    ) -> (io::Result<Option<i32>>, Vec<Duration>)
    where
        Answer: FnMut(usize) -> io::Result<Option<i32>>,
    {
        let mut pauses = Vec::new();
        let result = waited(limit, seen, None, |pause| {
            pauses.push(pause);
            answer(pauses.len())
        });
        (result, pauses)
    }

    #[test]
    fn a_program_that_has_ended_was_not_stopped_whatever_it_said_or_its_limit() {
        let seen = AtomicBool::new(true);
        let (result, pauses) = looked(Duration::ZERO, &seen, |_| Ok(Some(3_i32)));
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(pauses.len(), 1);
    }

    #[test]
    fn a_program_past_its_limit_is_looked_at_once_and_not_waited_for() {
        let seen = AtomicBool::new(false);
        let (result, pauses) = looked(Duration::ZERO, &seen, |looks| {
            if looks == 1 {
                Ok(None)
            } else {
                Err(io::Error::other("looked again"))
            }
        });
        assert_eq!(result.unwrap(), None);
        assert_eq!(pauses, [Duration::ZERO]);
    }

    #[test]
    fn a_program_that_says_it_never_will_finish_is_looked_at_no_more() {
        let seen = AtomicBool::new(false);
        let (result, pauses) = looked(Duration::MAX, &seen, |looks| {
            if looks == 2 {
                seen.store(true, Ordering::Relaxed);
            }
            if looks >= 4 {
                Err(io::Error::other("looked again"))
            } else {
                Ok(None)
            }
        });
        assert_eq!(result.unwrap(), None);
        assert_eq!(pauses.len(), 2);
    }

    #[test]
    fn a_limit_too_long_for_the_clock_never_passes() {
        let seen = AtomicBool::new(false);
        let (result, pauses) = looked(Duration::MAX, &seen, |looks| match looks {
            1..=3 => Ok(None),
            4 => Ok(Some(3_i32)),
            _ => Err(io::Error::other("looked again")),
        });
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(pauses, [POLL; 4]);
    }

    #[test]
    fn a_look_the_system_refuses_is_the_error_of_the_run() {
        let seen = AtomicBool::new(false);
        let (result, pauses) = looked(Duration::MAX, &seen, |looks| {
            if looks == 1 {
                Err(io::Error::other("refused"))
            } else {
                Ok(Some(3_i32))
            }
        });
        assert_eq!(result.unwrap_err().to_string(), "refused");
        assert_eq!(pauses.len(), 1);
    }

    #[test]
    fn a_limit_between_whole_pauses_is_not_run_past() {
        let limit = Duration::from_millis(120);
        let seen = AtomicBool::new(false);
        let mut pauses = Vec::new();
        let result = waited::<i32, _>(limit, &seen, None, |pause| {
            pauses.push(pause);
            if pauses.len() >= 10 {
                return Err(io::Error::other("looked past the limit"));
            }
            thread::sleep(pause);
            Ok(None)
        });
        assert_eq!(result.unwrap(), None);
        assert!(pauses.iter().all(|pause| *pause <= POLL), "{pauses:?}");
        assert!(pauses.iter().sum::<Duration>() <= limit, "{pauses:?}");
    }

    fn start_file() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("started");
        fs::write(&file, "an earlier run\n").unwrap();
        (folder, file)
    }

    #[test]
    fn a_program_that_has_not_started_is_stopped_at_the_start_up_limit_whatever_its_own() {
        let (_folder, file) = start_file();
        for limit in [Duration::from_hours(6), Duration::MAX] {
            let seen = AtomicBool::new(false);
            let startup = Startup::new(Duration::ZERO, &file);
            let mut pauses = Vec::new();
            let result = waited::<i32, _>(limit, &seen, Some(startup), |pause| {
                pauses.push(pause);
                if pauses.len() == 1 {
                    Ok(None)
                } else {
                    Err(io::Error::other("looked again"))
                }
            });
            assert_eq!(result.unwrap(), None, "{limit:?}");
            assert_eq!(pauses, [Duration::ZERO], "{limit:?}");
        }
    }

    #[test]
    fn a_program_that_has_started_is_held_to_its_own_limit_alone() {
        let (_folder, file) = start_file();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        fs::write(&file, "an earlier run\nthis run\n").unwrap();
        let mut pauses = Vec::new();
        let result = waited(Duration::MAX, &seen, Some(startup), |pause| {
            pauses.push(pause);
            match pauses.len() {
                1..=3 => Ok(None),
                4 => Ok(Some(3_i32)),
                _ => Err(io::Error::other("looked again")),
            }
        });
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(pauses, [Duration::ZERO, POLL, POLL, POLL]);
    }

    #[test]
    fn a_file_started_afresh_and_shorter_shows_the_start() {
        let (_folder, file) = start_file();
        let startup = Startup::new(Duration::ZERO, &file);
        assert!(!startup.begun());
        fs::write(&file, "new\n").unwrap();
        assert!(startup.begun());
        let missing = file.with_file_name("missing");
        let of_none = Startup::new(Duration::ZERO, &missing);
        assert!(!of_none.begun());
        fs::write(&missing, "new\n").unwrap();
        assert!(of_none.begun());
    }

    #[test]
    fn a_start_up_limit_too_long_for_the_clock_never_passes() {
        let (_folder, file) = start_file();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::MAX, &file);
        let mut pauses = Vec::new();
        let result = waited(Duration::MAX, &seen, Some(startup), |pause| {
            pauses.push(pause);
            match pauses.len() {
                1..=3 => Ok(None),
                4 => Ok(Some(3_i32)),
                _ => Err(io::Error::other("looked again")),
            }
        });
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(pauses, [POLL; 4]);
    }

    #[test]
    fn a_limit_nearer_than_the_start_up_limit_is_not_run_past() {
        let (_folder, file) = start_file();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::from_hours(1), &file);
        let mut pauses = Vec::new();
        let result = waited::<i32, _>(Duration::ZERO, &seen, Some(startup), |pause| {
            pauses.push(pause);
            if pauses.len() == 1 {
                Ok(None)
            } else {
                Err(io::Error::other("looked again"))
            }
        });
        assert_eq!(result.unwrap(), None);
        assert_eq!(pauses, [Duration::ZERO]);
    }

    #[test]
    fn a_program_that_starts_during_the_last_look_before_the_start_up_limit_runs_on() {
        let (_folder, file) = start_file();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut looks = 0_u32;
        let result = waited(Duration::MAX, &seen, Some(startup), |_| {
            looks += 1;
            match looks {
                1 => fs::write(&file, "this run\n").map(|()| None),
                2 => Ok(Some(3_i32)),
                _ => Err(io::Error::other("looked again")),
            }
        });
        assert_eq!(result.unwrap(), Some(3_i32));
    }

    #[test]
    fn a_wait_counts_its_limits_from_the_ready_file() {
        let (_folder, file) = start_file();
        let ready = file.with_file_name(READY);
        fs::write(&ready, "").unwrap();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut pauses = Vec::new();
        let result = waited::<i32, _>(Duration::ZERO, &seen, Some(startup), |pause| {
            pauses.push(pause);
            match pauses.len() {
                3 => fs::write(&ready, "ready\n").map(|()| None),
                1..=5 => Ok(None),
                _ => Err(io::Error::other("looked again")),
            }
        });
        assert_eq!(result.unwrap(), None);
        assert_eq!(pauses, [POLL, POLL, POLL, Duration::ZERO]);
    }

    #[test]
    fn a_program_that_ends_before_it_is_ready_is_not_waited_for() {
        let (_folder, file) = start_file();
        fs::write(file.with_file_name(READY), "").unwrap();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut looks = 0_u32;
        let result = waited(Duration::ZERO, &seen, Some(startup), |_| {
            looks += 1;
            if looks == 1 {
                Ok(Some(3_i32))
            } else {
                Err(io::Error::other("looked again"))
            }
        });
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(looks, 1);
    }

    #[test]
    fn a_program_that_has_not_started_is_given_its_start_up_limit_and_no_more() {
        let (_folder, file) = start_file();
        let limit = Duration::from_millis(200);
        let seen = AtomicBool::new(false);
        let startup = Startup::new(limit, &file);
        let mut pauses = Vec::new();
        let began = Instant::now();
        let result = waited::<i32, _>(Duration::MAX, &seen, Some(startup), |pause| {
            pauses.push(pause);
            thread::sleep(pause);
            if began.elapsed() > limit + Duration::from_secs(5) {
                return Err(io::Error::other(format!(
                    "still looking after {:?}, past its start-up limit of {limit:?}",
                    began.elapsed()
                )));
            }
            Ok(None)
        });
        assert_eq!(result.unwrap(), None);
        assert!(began.elapsed() >= limit, "{:?}", began.elapsed());
        assert!(pauses.iter().sum::<Duration>() <= limit, "{pauses:?}");
    }

    #[test]
    fn a_look_that_fails_before_the_ready_file_is_written_to_is_the_error_of_the_run() {
        let (_folder, file) = start_file();
        fs::write(file.with_file_name(READY), "").unwrap();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut looks = 0_u32;
        let result = waited(Duration::ZERO, &seen, Some(startup), |_| {
            looks += 1;
            if looks == 1 {
                Err(io::Error::other("refused"))
            } else {
                Ok(Some(3_i32))
            }
        });
        assert_eq!(result.unwrap_err().to_string(), "refused");
        assert_eq!(looks, 1);
    }

    #[test]
    fn a_ready_file_written_to_at_the_last_look_is_no_error() {
        let (_folder, file) = start_file();
        let ready = file.with_file_name(READY);
        fs::write(&ready, "").unwrap();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut looks = 0_u32;
        let result = waited(Duration::ZERO, &seen, Some(startup), |_| {
            looks += 1;
            match looks {
                1_200 => fs::write(&ready, "ready\n").map(|()| None),
                1_201 => Ok(Some(3_i32)),
                _ => Ok(None),
            }
        });
        assert_eq!(result.unwrap(), Some(3_i32));
        assert_eq!(looks, 1_201);
    }

    #[test]
    fn a_ready_file_never_written_to_is_an_error_that_names_it() {
        let (_folder, file) = start_file();
        let ready = file.with_file_name(READY);
        fs::write(&ready, "").unwrap();
        let seen = AtomicBool::new(false);
        let startup = Startup::new(Duration::ZERO, &file);
        let mut looks = 0_u32;
        let result = waited::<i32, _>(Duration::ZERO, &seen, Some(startup), |_| {
            looks += 1;
            if looks > 1_300 {
                Err(io::Error::other("looked on"))
            } else {
                Ok(None)
            }
        });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            error.to_string(),
            format!("{}: the stand-in wrote nothing to it", ready.display())
        );
        assert_eq!(looks, 1_200);
    }

    fn readying(rest: &str) -> String {
        if cfg!(windows) {
            format!("echo ready>> {READY}& {rest}")
        } else {
            format!("echo ready >> {READY}; {rest}")
        }
    }

    fn starting(rest: &str) -> String {
        if cfg!(windows) {
            format!("echo this run>> started& {}", readying(rest))
        } else {
            format!("echo this run >> started; {}", readying(rest))
        }
    }

    fn started_shell(line: &str) -> (Finished, Duration) {
        let (folder, file) = start_file();
        fs::write(file.with_file_name(READY), "").unwrap();
        let began = Instant::now();
        let finished = run(
            Path::new(SHELL.0),
            &shell_args(line),
            &[],
            folder.path(),
            Duration::from_secs(30),
            &[],
            Some(Startup::new(Duration::from_secs(2), &file)),
        )
        .unwrap();
        (finished, began.elapsed())
    }

    #[test]
    fn a_program_that_does_not_start_in_time_is_stopped() {
        let wait = if cfg!(windows) {
            "ping -n 20 127.0.0.1 > nul"
        } else {
            "sleep 20"
        };
        let (finished, took) = started_shell(&readying(wait));
        assert_eq!(finished.code, None);
        assert!(took < STOPPED_BY, "took {took:?}");
    }

    #[test]
    fn a_program_that_has_started_runs_on_past_the_start_up_limit() {
        let wait = if cfg!(windows) {
            "ping -n 5 127.0.0.1 > nul& exit 3"
        } else {
            "sleep 4; exit 3"
        };
        let (finished, took) = started_shell(&starting(wait));
        assert_eq!(finished.code, Some(3_i32), "after {took:?}");
        assert!(took > Duration::from_secs(3), "took {took:?}");
    }

    #[derive(Clone, Copy, Debug)]
    enum Look {
        Running,
        Ended,
        Refused,
    }

    #[test]
    fn every_order_of_looks_words_and_limit_gives_what_the_rule_says() {
        let steps = [Look::Running, Look::Ended, Look::Refused];
        let mut cases = 0_usize;
        let mut by_length: Vec<Vec<Vec<Look>>> = Vec::new();
        let mut scripts: Vec<Vec<Look>> = vec![Vec::new()];
        for _ in 0..4_u32 {
            scripts = scripts
                .iter()
                .flat_map(|script| {
                    steps.iter().map(|step| {
                        let mut longer = script.clone();
                        longer.push(*step);
                        longer
                    })
                })
                .collect();
            by_length.push(scripts.clone());
        }
        for same_length in &by_length {
            for script in same_length {
                for words in (0..=script.len()).map(|at| (at < script.len()).then_some(at)) {
                    for limit in [Duration::ZERO, Duration::MAX] {
                        cases += 1;
                        let seen = AtomicBool::new(false);
                        let (result, pauses) = looked(limit, &seen, |looks| {
                            let at = looks - 1;
                            if words == Some(at) {
                                seen.store(true, Ordering::Relaxed);
                            }
                            match script.get(at) {
                                Some(Look::Running) => Ok(None),
                                Some(Look::Ended) => Ok(Some(7_i32)),
                                Some(Look::Refused) => Err(io::Error::other("refused")),
                                None => Err(io::Error::other("past the script")),
                            }
                        });
                        let mut expected = Err("past the script".to_owned());
                        let mut looks = script.len() + 1;
                        for (at, step) in script.iter().enumerate() {
                            let stopped = limit.is_zero() || words.is_some_and(|set| set <= at);
                            match step {
                                Look::Running if !stopped => continue,
                                Look::Running => expected = Ok(None),
                                Look::Ended => expected = Ok(Some(7_i32)),
                                Look::Refused => expected = Err("refused".to_owned()),
                            }
                            looks = at + 1;
                            break;
                        }
                        let given = result.map_err(|error| error.to_string());
                        assert_eq!(given, expected, "{script:?} {words:?} {limit:?}");
                        assert_eq!(pauses.len(), looks, "{script:?} {words:?} {limit:?}");
                        let pause = if limit.is_zero() {
                            Duration::ZERO
                        } else {
                            POLL
                        };
                        assert!(pauses.iter().all(|each| *each == pause), "{pauses:?}");
                    }
                }
            }
        }
        assert_eq!(cases, 1092);
    }

    #[cfg(windows)]
    const READS_INPUT: &str = "findstr /r \"^\" > nul && exit 3 || exit 0";
    #[cfg(unix)]
    const READS_INPUT: &str = "test -z \"$(cat)\"";

    #[test]
    fn a_program_is_given_nothing_to_read() {
        let finished = shell(READS_INPUT, Duration::from_secs(20));
        assert_eq!(
            finished.code,
            Some(0_i32),
            "{}",
            String::from_utf8_lossy(&finished.output)
        );
    }

    #[test]
    fn stops_what_a_program_left_running_when_it_ends() {
        let started = Instant::now();
        let finished = shell(SHELL.3, Duration::from_secs(50));
        assert_eq!(finished.code, Some(4_i32));
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    #[cfg(windows)]
    const PROBE: &str =
        r#"if "%STEAMSHIP_PROBE%"=="yes" (if exist marker (exit 0) else (exit 5)) else (exit 5)"#;
    #[cfg(unix)]
    const PROBE: &str = r#"test "$STEAMSHIP_PROBE" = yes && test -f marker || exit 5"#;

    fn probe() -> [(OsString, OsString); 1] {
        [(OsString::from("STEAMSHIP_PROBE"), OsString::from("yes"))]
    }

    fn on_terminal(
        args: &[OsString],
        environment: &[(OsString, OsString)],
        directory: &Path,
        typed: &[u8],
    ) -> (Option<i32>, String) {
        let (terminal, output, mut input) =
            native::Terminal::start(Path::new(SHELL.0), args, environment, directory).unwrap();
        input.write_all(typed).unwrap();
        let written = to_the_end(output);
        drop(input);
        (
            terminal.wait().unwrap(),
            String::from_utf8_lossy(&written).into_owned(),
        )
    }

    fn to_the_end<Output>(mut output: Output) -> Vec<u8>
    where
        Output: Read + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let _reading = thread::spawn(move || {
            let mut written = Vec::new();
            let read = output.read_to_end(&mut written).map(|_| written);
            drop(sender.send(read));
        });
        receiver
            .recv_timeout(Duration::from_secs(30))
            .expect("the output never ended")
            .unwrap()
    }

    fn terminal_shell(environment: &[(OsString, OsString)], directory: &Path) -> Option<i32> {
        on_terminal(&shell_args(PROBE), environment, directory, b"").0
    }

    fn hidden_shell(environment: &[(OsString, OsString)], directory: &Path) -> Option<i32> {
        let limit = Duration::from_secs(30);
        run(
            Path::new(SHELL.0),
            &shell_args(PROBE),
            environment,
            directory,
            limit,
            &[],
            None,
        )
        .unwrap()
        .code
    }

    #[test]
    fn a_program_on_a_terminal_gets_its_environment_and_folder_and_is_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("marker"), "").unwrap();
        assert_eq!(terminal_shell(&probe(), folder.path()), Some(0_i32));
        assert_eq!(terminal_shell(&[], folder.path()), Some(5_i32));
        assert_eq!(terminal_shell(&probe(), &env::temp_dir()), Some(5_i32));
    }

    #[cfg(windows)]
    const READS_TYPED: &str =
        "set /p typed=password: & cmd /d /c if \"%typed%\"==\"hunter2\" (exit 0) else (exit 5)";
    #[cfg(unix)]
    const READS_TYPED: &str =
        "printf 'password: '; read -r typed; test \"$typed\" = hunter2 || exit 5";

    #[test]
    fn what_is_typed_reaches_a_program_on_a_terminal() {
        let args = shell_args(READS_TYPED);
        let (code, written) = on_terminal(&args, &[], &env::temp_dir(), b"hunter2\r");
        assert_eq!(code, Some(0_i32), "{written:?}");
        assert!(written.contains("password:"), "{written:?}");
        let (wrong, _) = on_terminal(&args, &[], &env::temp_dir(), b"hunter3\r");
        assert_eq!(wrong, Some(5_i32));
    }

    #[cfg(unix)]
    #[test]
    fn what_is_typed_on_a_terminal_is_not_echoed() {
        let (code, written) = on_terminal(
            &shell_args(READS_TYPED),
            &[],
            &env::temp_dir(),
            b"hunter2\r",
        );
        assert_eq!(code, Some(0_i32), "{written:?}");
        assert!(!written.contains("hunter2"), "{written:?}");
    }

    #[test]
    fn the_output_of_a_program_on_a_terminal_ends_when_it_does_whatever_it_left_running() {
        let started = Instant::now();
        let (code, _) = on_terminal(&shell_args(SHELL.3), &[], &env::temp_dir(), b"");
        assert_eq!(code, Some(4_i32));
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_program_on_a_terminal_dropped_unwaited_is_ended() {
        let (terminal, output, _input) = native::Terminal::start(
            Path::new(SHELL.0),
            &shell_args(SHELL.2),
            &[],
            &env::temp_dir(),
        )
        .unwrap();
        let started = Instant::now();
        drop(terminal);
        drop(to_the_end(output));
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_hidden_program_gets_its_environment_and_folder() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("marker"), "").unwrap();
        assert_eq!(hidden_shell(&probe(), folder.path()), Some(0_i32));
        assert_eq!(hidden_shell(&[], folder.path()), Some(5_i32));
        assert_eq!(hidden_shell(&probe(), &env::temp_dir()), Some(5_i32));
    }

    #[test]
    fn a_program_on_a_terminal_that_is_not_there_is_an_error() {
        let missing = env::temp_dir().join("steamship-no-such-program");
        let error = native::Terminal::start(&missing, &[], &[], &env::temp_dir()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        let missing = env::temp_dir().join("steamship-no-such-program");
        let limit = Duration::from_secs(5);
        let error = run(&missing, &[], &[], &env::temp_dir(), limit, &[], None).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
    #[cfg(windows)]
    const COUNTS: &str = concat!(
        "(for /l %i in (1,1,900) do @echo ",
        "a line long enough that all of them together are more than any pipe holds until it is read, ",
        "number %i)"
    );
    #[cfg(unix)]
    const COUNTS: &str = concat!(
        "i=0; while [ $i -lt 900 ]; do i=$((i+1)); echo ",
        "a line long enough that all of them together are more than any pipe holds until it is read, ",
        "number $i; done"
    );

    fn stoppable(line: &str, output: PipeWriter, errors: PipeWriter) -> Stoppable {
        Stoppable::start(
            Path::new(SHELL.0),
            &shell_args(line),
            &[],
            &env::temp_dir(),
            output,
            errors,
        )
        .unwrap()
    }

    fn reading(pipe: PipeReader) -> thread::JoinHandle<String> {
        thread::spawn(move || String::from_utf8_lossy(&to_the_end(pipe)).into_owned())
    }

    fn lines_down_one_pipe(line: &str) -> (Option<i32>, Vec<String>) {
        let (reader, writer) = io::pipe().unwrap();
        let mut program = stoppable(line, writer.try_clone().unwrap(), writer);
        let said = reading(reader);
        let code = program.wait(Duration::from_secs(60)).unwrap();
        let lines = said.join().unwrap();
        (
            code,
            lines.lines().map(|each| each.trim().to_owned()).collect(),
        )
    }

    #[test]
    fn a_stoppable_program_that_ends_by_itself_gives_its_exit_code_and_all_it_wrote() {
        let (code, lines) = lines_down_one_pipe(&format!("{COUNTS}{THEN}exit 3"));
        assert_eq!(code, Some(3_i32));
        assert_eq!(lines.len(), 900);
        assert!(lines.last().unwrap().ends_with("number 900"), "{lines:?}");
    }

    const IN_TURNS: &str = if cfg!(windows) {
        "echo one&& echo two 1>&2&& echo three"
    } else {
        "echo one; echo two 1>&2; echo three"
    };
    const THEN: &str = if cfg!(windows) { "&& " } else { "; " };

    #[test]
    fn both_streams_down_one_pipe_arrive_in_the_order_they_were_written() {
        let (code, lines) = lines_down_one_pipe(IN_TURNS);
        assert_eq!(code, Some(0_i32));
        assert_eq!(lines, ["one", "two", "three"]);
    }

    #[test]
    fn the_streams_of_a_stoppable_program_can_be_read_apart() {
        let (output, written) = io::pipe().unwrap();
        let (errors, complained) = io::pipe().unwrap();
        let mut program = stoppable(IN_TURNS, written, complained);
        let (said, warned) = (reading(output), reading(errors));
        assert_eq!(program.wait(Duration::from_secs(30)).unwrap(), Some(0_i32));
        let words = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(words(said.join().unwrap()), "one three");
        assert_eq!(words(warned.join().unwrap()), "two");
    }

    #[test]
    fn what_a_stoppable_program_left_running_ends_with_it() {
        let started = Instant::now();
        let (code, _) = lines_down_one_pipe(SHELL.3);
        assert_eq!(code, Some(4_i32));
        assert!(
            started.elapsed() < STOPPED_BY,
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn stopping_a_program_ends_everything_it_started() {
        let (reader, writer) = io::pipe().unwrap();
        let mut program = stoppable(SHELL.2, writer.try_clone().unwrap(), writer);
        let said = reading(reader);
        assert_eq!(program.wait(Duration::from_millis(500)).unwrap(), None);
        let asked = Instant::now();
        let code = program.stop().unwrap();
        let took = asked.elapsed();
        drop(said.join().unwrap());
        assert!(
            asked.elapsed() < Duration::from_secs(15),
            "{:?}",
            asked.elapsed()
        );
        #[cfg(unix)]
        {
            assert_eq!(code, Some(137_i32));
            assert!(took >= GRACE, "killed after {took:?}");
        }
        #[cfg(windows)]
        {
            assert_eq!(code, Some(1_i32));
            assert!(took < Duration::from_secs(5), "took {took:?}");
        }
    }
}
