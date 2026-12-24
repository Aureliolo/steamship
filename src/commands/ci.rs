use std::io::{self, IsTerminal as _};
use std::path::{self, Path, PathBuf};
use std::process::{self, ExitCode};
use std::time::SystemTime;

use steamship::cli::{FAILED, LOGIN, REFUSED};
use steamship::platform::Platform;
use steamship::show::{self, Hint, Spinner};
use steamship::typing::{self, Echo};
use steamship::{ci, conversation, run, scripts, webapi};

use super::check::checked;
use super::exit::fail;
use super::ready::{account_shown, home, verdict};
use super::status::check_saved_login;

pub(crate) struct Setup<'command> {
    pub app: Option<&'command str>,
    pub repo: Option<&'command str>,
    pub account: Option<&'command str>,
    pub secret: &'command str,
    pub output: Option<&'command Path>,
}

pub(crate) fn try_ci(setup: &Setup<'_>) -> Result<ExitCode, ExitCode> {
    show::banner_on_terminal();
    show::title("ci");
    if !ci::secret_name(setup.secret) {
        return Err(fail(
            &format!(
                "{} cannot name a GitHub secret: letters, digits and underscores, not starting \
                 with a digit or GITHUB_",
                setup.secret
            ),
            REFUSED,
        ));
    }
    let root = repository_root(Path::new("."));
    let script = ci_script(setup.app, root.as_deref())?;
    drop(checked(&script, true, None)?);
    show::field("content", "not checked (each upload checks it)");
    let repository = match setup.output {
        Some(_) => None,
        None => Some(ci_repository(setup.repo, &script)?),
    };
    let account = account_shown(setup.account)?;
    let home = home()?;
    let packed = ci::Login::saved(&home, Platform::THIS, account.clone()).map_err(|error| {
        if matches!(error, ci::Error::NotSaved { .. }) {
            let login = Hint {
                before: "log in here first with ",
                command: "steamship login",
                after: "",
            };
            show::failure("not logged in", "", Some(login));
            ExitCode::from(LOGIN)
        } else {
            fail(&error, FAILED)
        }
    })?;
    let (judged, redactor) = check_saved_login(&account, None)?;
    if judged != conversation::Login::Taken {
        return Ok(verdict(judged, &redactor, None));
    }
    let today = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let packed = packed.packed(&ci::day(today));
    let again = "When the login expires, run steamship login and steamship ci again";
    match (setup.output, repository) {
        (Some(output), _) => {
            ci::write_private(output, packed.as_bytes())
                .map_err(|error| fail(&format!("{}: {error}", output.display()), FAILED))?;
            show::done("secret", &format!("written to {}", output.display()));
            show::success(
                "ready for CI",
                &format!(
                    "give your CI the file's contents as {}, then delete the file. {again}",
                    ci::VARIABLE
                ),
            );
        }
        (None, Some(repository)) => {
            let uploads = ci::uploads(root.as_deref(), &script, env!("CARGO_PKG_VERSION"))
                .map_err(|why| fail(&why, REFUSED))?;
            fits_a_secret(&packed)?;
            set_secret(&repository, setup.secret, &packed)?;
            show_step(root.as_deref(), &script, &uploads, setup.secret, again);
        }
        (None, None) => {}
    }
    Ok(ExitCode::SUCCESS)
}

fn show_step(root: Option<&Path>, script: &Path, uploads: &ci::Uploads, secret: &str, again: &str) {
    let relative = root
        .and_then(|root| {
            path::absolute(script)
                .ok()?
                .strip_prefix(root)
                .ok()
                .map(Path::to_path_buf)
        })
        .unwrap_or_else(|| script.to_path_buf());
    let (pinned, release) = pinned_action();
    if let ci::Uploads::Unfit(why) = uploads {
        show::note(&format!(
            "the step below uploads the script alone, without the game's checks: {why}"
        ));
    }
    let keyed = matches!(
        uploads,
        ci::Uploads::Game {
            web_api_key: true,
            ..
        }
    );
    let key = if keyed {
        format!(
            "Set the publisher Web API key as the secret {} too. ",
            webapi::KEY
        )
    } else {
        String::new()
    };
    show::success(
        "ready for CI",
        &format!("add this step after the one that builds the content. {key}{again}"),
    );
    show::verbatim(&ci::step(
        &relative.to_string_lossy().replace('\\', "/"),
        uploads,
        &pinned,
        &release,
        secret,
    ));
}

fn repository_root(folder: &Path) -> Option<PathBuf> {
    let output = run::output(
        run::command("git")
            .args(["rev-parse", "--show-toplevel"])
            .current_dir(folder),
    )
    .ok()
    .filter(|output| output.status.success())?;
    let root = String::from_utf8(output.stdout).ok()?;
    Some(Path::new(root.trim()).components().collect())
}

fn ci_script(named: Option<&str>, root: Option<&Path>) -> Result<PathBuf, ExitCode> {
    let wanted = named.and_then(|word| word.parse::<u32>().ok());
    if let Some(script) = named.filter(|_| wanted.is_none()) {
        show::field("script", script);
        return Ok(PathBuf::from(script));
    }
    let root = root.ok_or_else(|| {
        fail(
            &"this folder is in no Git repository. Run steamship ci in the game's, or give \
              the script or its app ID as the first word",
            REFUSED,
        )
    })?;
    let mut found = ci::app_scripts(root)
        .map_err(|error| fail(&format!("{}: {error}", root.display()), FAILED))?;
    if let Some(app) = wanted {
        found.retain(|script| scripts::app_named(script) == Some(app));
    }
    let shown = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    match found.as_slice() {
        [] => Err(fail(
            &format!(
                "no app build script in {}{}. Give the script or its app ID as the first word",
                root.display(),
                wanted.map_or_else(String::new, |app| format!(" names app {app}"))
            ),
            REFUSED,
        )),
        [only] => {
            show::field("script", &format!("{}, found", shown(only)));
            Ok(only.clone())
        }
        several if io::stdin().is_terminal() => {
            for (number, script) in several.iter().enumerate() {
                show::field(&number.saturating_add(1).to_string(), &shown(script));
            }
            let picked = typing::ask("script", Echo::Typed)
                .map_err(|error| fail(&format!("the script: {error}"), FAILED))?;
            picked
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|number| several.get(number.checked_sub(1)?))
                .cloned()
                .ok_or_else(|| {
                    fail(
                        &"no such script. Type the number of one in the list",
                        REFUSED,
                    )
                })
        }
        several => {
            let listed: Vec<String> = several.iter().map(|script| shown(script)).collect();
            Err(fail(
                &format!(
                    "several app build scripts, {}. Give the script or its app ID as the first word",
                    listed.join(", ")
                ),
                REFUSED,
            ))
        }
    }
}

fn ci_repository(named: Option<&str>, script: &Path) -> Result<String, ExitCode> {
    if let Some(named) = named {
        let repository =
            ci::github_repository(&format!("https://github.com/{named}")).ok_or_else(|| {
                fail(
                    &format!("{named} is not a repository's owner/name"),
                    REFUSED,
                )
            })?;
        show::field("repo", &format!("{repository}, as named"));
        return Ok(repository);
    }
    let folder = script
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let origin = run::output(
        run::command("git")
            .args(["remote", "get-url", "origin"])
            .current_dir(folder),
    )
    .ok()
    .filter(|output| output.status.success())
    .and_then(|output| String::from_utf8(output.stdout).ok());
    let repository = origin
        .as_deref()
        .and_then(ci::github_repository)
        .ok_or_else(|| {
            fail(
                &"the script's repository has no GitHub origin. Name one with --repo owner/name, \
                  or write the login to a file with --output",
                REFUSED,
            )
        })?;
    show::field("repo", &format!("{repository}, from origin"));
    Ok(repository)
}

fn fits_a_secret(packed: &str) -> Result<(), ExitCode> {
    if packed.len() <= ci::SECRET_LIMIT {
        return Ok(());
    }
    let output = Hint {
        before: "write it to a file for another CI with ",
        command: "steamship ci --output login.txt",
        after: "",
    };
    show::failure(
        "the packed login is too large for a GitHub secret",
        &format!(
            "{} KB, where a secret holds {} KB",
            packed.len().div_ceil(1024),
            ci::SECRET_LIMIT.div_ceil(1024)
        ),
        Some(output),
    );
    Err(ExitCode::from(FAILED))
}

fn set_secret(repository: &str, secret: &str, packed: &str) -> Result<(), ExitCode> {
    let spinner = Spinner::start(
        "secret",
        &format!("setting {secret} on {repository}"),
        false,
    );
    let started = run::spawn(
        run::command("gh")
            .args(["secret", "set", secret, "--repo", repository])
            .stdin(process::Stdio::piped())
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::piped()),
    );
    let mut child = match started {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            spinner.failed("gh is not installed");
            let install = Hint {
                before: "install it from ",
                command: "https://cli.github.com",
                after: ", or write the login to a file with --output",
            };
            show::failure(
                "gh, the GitHub command line, is needed to set the secret",
                "",
                Some(install),
            );
            return Err(ExitCode::from(FAILED));
        }
        Err(error) => {
            spinner.failed("gh could not start");
            return Err(fail(&format!("gh: {error}"), FAILED));
        }
    };
    let written = child.stdin.take().map_or(Ok(()), |mut input| {
        io::Write::write_all(&mut input, packed.as_bytes())
    });
    let finished = child.wait_with_output();
    match (written, finished) {
        (Ok(()), Ok(output)) if output.status.success() => {
            spinner.done(&format!("{secret} set on {repository}"));
            Ok(())
        }
        (_, Ok(output)) => {
            spinner.failed("not set");
            let said = String::from_utf8_lossy(&output.stderr);
            let login = Hint {
                before: "if gh is not logged in, run ",
                command: "gh auth login",
                after: "",
            };
            show::failure("gh could not set the secret", said.trim(), Some(login));
            Err(ExitCode::from(FAILED))
        }
        (_, Err(error)) => {
            spinner.failed("not set");
            Err(fail(&format!("gh: {error}"), FAILED))
        }
    }
}

fn pinned_action() -> (String, String) {
    let release = format!("v{}", env!("CARGO_PKG_VERSION"));
    let commit = run::output(run::command("gh").args([
        "api",
        &format!("repos/Aureliolo/steamship/commits/{release}"),
        "--jq",
        ".sha",
    ]))
    .ok()
    .filter(|output| output.status.success())
    .and_then(|output| String::from_utf8(output.stdout).ok())
    .map(|sha| sha.trim().to_owned())
    .filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()));
    match commit {
        Some(commit) => (commit, release),
        None => (release.clone(), release),
    }
}
