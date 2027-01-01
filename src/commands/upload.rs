use std::collections::BTreeSet;
use std::env;
use std::fmt::Display;
use std::fs;
use std::io;
use std::iter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use steamship::account::Account;
use steamship::cli::{self, FAILED, LIMITED, REFUSED, UNFINISHED};
use steamship::install;
use steamship::manifest::Manifest;
use steamship::platform::Platform;
use steamship::project::{self, Project};
use steamship::redact::{self, Redactor};
use steamship::show::{self, Hint, Spinner};
use steamship::{
    branch, builds, calendar, check, ci, download, dump, green, keychain, ledger, redist, release,
    run, scripts, settings, steamcmd, upload, webapi,
};

use super::branch::try_branch;
use super::builds::try_builds;
use super::check::{
    Branch, apart, built, checked, compared, exports_apart, redistributables_shown, snapshot_sound,
};
use super::exit::{either, fail, first_failure, late};
use super::game::{
    content_root_given, game_as, game_script, script_given, script_named, shipped_from,
};
use super::key::{
    KeyFrom, answered, failed_word, key_at_hand, key_variable, offer_to_keep, web_api,
    why_unanswered,
};
use super::ready::{
    dump_in_actions, login_refusal, named, ready, restore, run_as, steamcmd_failed,
};
use super::released::{DEFAULT_RELEASED, app_info, default_unreleased, release_judged};
use super::settings::try_settings;

pub(crate) const BUILD_REFUSED: &str = "--refuse-build does not run this build command";

pub(crate) fn upload_in(request: &cli::Upload) -> ExitCode {
    let shipping = Shipping {
        version: request.version.as_deref(),
        preview: request.dry_run,
        account: named(request.account.as_deref()),
        json: request.json,
        demo: request.demo,
        green: green::Policy::from_flag(request.allow_ungreen),
        content_root: request.content_root.as_deref(),
        no_default: request.no_default,
        inside: request.inside,
        build_log: request.build_log.as_deref(),
        refuse_build: request.refuse_build,
    };
    if request.no_default && request.app.is_some() && !request.dry_run {
        return fail(
            &"--no-default uploads a game from its folder. Run steamship upload --no-default \
              there with no app, or add --dry-run",
            REFUSED,
        );
    }
    let default = request.default;
    let script = match request.app.as_deref() {
        Some(app) => match script_given(Some(app), false) {
            Ok(script) => Some(script),
            Err(code) => return code,
        },
        None => None,
    };
    let here = match request.inside.then(env::current_dir).transpose() {
        Ok(here) => here,
        Err(error) => return fail(&format!("the current folder: {error}"), FAILED),
    };
    match (script.as_deref(), shipping.version) {
        (Some(script), Some(version)) => {
            run_upload(&Upload {
                script,
                version,
                preview: shipping.preview,
                default,
                account: shipping.account,
                json: shipping.json,
                content_root: None,
                shipped: None,
                kept: None,
                inside: here.as_deref(),
            })
            .0
        }
        (Some(script), None) => fail(
            &format!(
                "{} needs a version. Give it with --version, or run steamship upload with no \
                 script in the game's folder. That takes the newest release CHANGES.md heads, or \
                 project.godot's version",
                script.display()
            ),
            REFUSED,
        ),
        (None, _) => either(try_game_upload(&shipping)),
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own on the command line"
)]
struct Shipping<'command> {
    version: Option<&'command str>,
    preview: bool,
    account: Option<&'command str>,
    json: bool,
    demo: bool,
    green: green::Policy,
    content_root: Option<&'command Path>,
    no_default: bool,
    inside: bool,
    build_log: Option<&'command Path>,
    refuse_build: bool,
}

fn try_game_upload(shipping: &Shipping<'_>) -> Result<ExitCode, ExitCode> {
    if shipping.json {
        show::divert();
    }
    let game = game_as(shipping.demo)?;
    if shipping.refuse_build && !game.build.is_empty() {
        let why = format!("{BUILD_REFUSED}: {}", game.build.join(" "));
        return Err(fail(&why, REFUSED));
    }
    let content_root = content_root_given(shipping.content_root, !game.build.is_empty())?;
    let content_root = content_root.as_deref();
    let release = shipping
        .version
        .map(ToOwned::to_owned)
        .or_else(|| game.version().ok());
    let pushed = shipped_from(&game, game.green.as_deref(), release.as_deref())?;
    let shipped = match &game.green {
        _ if shipping.preview => None,
        Some(branch) => Some(green_commit(&game.root, branch, shipping.green)?),
        None => Some(green::Shipped {
            commit: pushed.commit,
            green: false,
        }),
    };
    let version = version_shipped(&game, shipping.version)?;
    let script = game_script(&game, content_root)?;
    if let (Some(passed), Some(behind), false) =
        (game.green.as_deref(), &pushed.behind, shipping.preview)
    {
        nothing_newer_live(&game, &script, behind, (passed, &pushed.default))?;
    }
    apart(&game)?;
    exports_apart(&game, &script)?;
    snapshot_sound(&game, &script, true)?;
    let made_by_build = content_root.is_some_and(|root| !root.exists());
    let kept = shipping.no_default.then(|| Kept::of(&game, &script));
    let inside = shipping.inside.then_some(game.root.as_path());
    if let Some(root) = inside {
        let found = check::against_in(&game.script, None, content_root);
        if let Some(why) = outside(root, &game.script, content_root, &found) {
            return Err(fail(&why, REFUSED));
        }
    }
    built(&game, content_root, shipping.build_log)?;
    if made_by_build {
        exports_apart(&game, &script)?;
    }
    let app = script_named(&game);
    let snapshot = game.snapshot();
    let steps = [
        either(try_settings(&app, None, Some(&snapshot), shipping.account)),
        compared(&game, &app)?,
    ];
    let compared = first_failure(steps);
    if compared != ExitCode::SUCCESS {
        return Ok(compared);
    }
    let (uploaded, held_back) = run_upload(&Upload {
        script: &game.script,
        version: &version,
        preview: shipping.preview,
        // Valve sets a released app's default branch live only with its own approval:
        // https://partner.steamgames.com/doc/store/application/builds
        default: !shipping.preview && !game.released && !shipping.no_default,
        account: shipping.account,
        json: shipping.json,
        content_root,
        shipped: shipped.as_ref(),
        kept: kept.as_ref(),
        inside,
    });
    if uploaded != ExitCode::SUCCESS || shipping.preview {
        return Ok(uploaded);
    }
    if let Some(branch) = &script.set_live {
        show::failures_as_notes(&format!("could not describe {branch}: "));
        let description = game.description.as_deref().unwrap_or(&version);
        let described = game.description.is_some();
        let describe_with = |before: &str| describe_hint(before, script.app_id, branch, described);
        match held_back {
            Some(_) => describe_with(&format!("once it is made, describe {branch} with ")),
            None if try_branch(&app, branch, description) != Ok(ExitCode::SUCCESS) => {
                describe_with(&format!("describe {branch} with "));
                return Ok(ExitCode::SUCCESS);
            }
            None => {}
        }
    }
    show::failures_as_notes(&format!(
        "could not list the builds of app {}: ",
        script.app_id
    ));
    let _listed = try_builds(&app, 10, false);
    Ok(ExitCode::SUCCESS)
}

fn describe_hint(before: &str, app: u32, branch: &str, from_file: bool) {
    let source = if from_file {
        "the description in steamship.toml"
    } else {
        "the version uploaded"
    };
    show::hint(Hint {
        before,
        command: &format!(
            "steamship branch {app} {} --description <text>",
            branch::typed(branch)
        ),
        after: &format!(", where <text> is {source}"),
    });
}

pub(crate) fn version_shipped(game: &Project, given: Option<&str>) -> Result<String, ExitCode> {
    let version = match given {
        Some(version) => version.to_owned(),
        None => game.version().map_err(|why| fail(&why, REFUSED))?,
    };
    upload::shippable(&version).map_err(|error| fail(&error, REFUSED))?;
    show::field("version", &version);
    Ok(version)
}

fn needs_redistributable(found: &check::Report) -> Result<bool, ExitCode> {
    let needs = redist::judged(found, None);
    if !needs.refused.is_empty() {
        redistributables_shown(&needs, true)?;
    }
    Ok(!needs.unchecked.is_empty())
}

fn ticked_on_steam(
    found: &check::Report,
    (held, home, manifest): (&install::Held, &Path, &Manifest),
    account: &Account,
    packed: Option<&ci::Login>,
) -> Result<(), ExitCode> {
    let app = found.app_id.unwrap_or_default();
    let asked = app_info(
        home,
        account,
        app,
        packed,
        "asking which redistributables the app ticks",
    );
    if asked.is_err() {
        hide_in_logs(home, account, app);
        install::verify(held, manifest).map_err(|error| steamcmd_failed(&error))?;
    }
    let (console, spinner) = asked?;
    match settings::from_console(&console, app) {
        Ok(shown) => {
            spinner.done("shown");
            redistributables_shown(&redist::judged(found, Some(&shown)), false)
        }
        Err(why) => {
            spinner.failed("none shown");
            Err(fail(&why.and_again(), FAILED))
        }
    }
}

struct Upload<'command> {
    script: &'command Path,
    version: &'command str,
    preview: bool,
    default: bool,
    account: Option<&'command str>,
    json: bool,
    content_root: Option<&'command Path>,
    shipped: Option<&'command green::Shipped>,
    kept: Option<&'command Kept>,
    inside: Option<&'command Path>,
}

struct Kept {
    scripts: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Kept {
    fn of(game: &Project, script: &scripts::AppScript) -> Self {
        Self {
            scripts: iter::once(&game.script)
                .chain(script.depots.iter().map(|depot| &depot.path))
                .map(|path| (path.clone(), fs::read(path).ok()))
                .collect(),
        }
    }

    fn refusal(&self) -> Option<String> {
        let (path, _) = self
            .scripts
            .iter()
            .find(|(path, before)| fs::read(path).ok() != *before)?;
        Some(format!(
            "{} was rewritten by the build, so nothing goes up. Have the build write to the \
             content folder alone, and upload again",
            path.display()
        ))
    }
}

fn outside(
    root: &Path,
    script: &Path,
    content_root: Option<&Path>,
    found: &check::Report,
) -> Option<String> {
    let depots = scripts::load_in(script, content_root)
        .ok()
        .into_iter()
        .flat_map(|app| app.depots);
    let mut paths: Vec<PathBuf> = depots
        .flat_map(|depot| {
            let mapped = depot.mappings.iter().filter_map(|mapping| {
                let local = scripts::native(&mapping.local_path);
                Some(depot.content_root.join(Path::new(&local).parent()?))
            });
            let mut held: Vec<PathBuf> = mapped.collect();
            held.extend([depot.path, depot.content_root]);
            held
        })
        .chain(found.depots.iter().flat_map(|depot| depot.files.clone()))
        .filter(|path| path.exists())
        .collect();
    let root_given = root;
    let root = fs::canonicalize(root);
    let mut seen = BTreeSet::new();
    while let Some(path) = paths.pop() {
        let Some(real) = fs::canonicalize(&path)
            .ok()
            .filter(|real| root.as_ref().is_ok_and(|root| real.starts_with(root)))
        else {
            return Some(format!(
                "{} is outside {}, and --inside uploads only what is inside it. \
                 Move it in, or upload without --inside",
                path.display(),
                root_given.display()
            ));
        };
        if seen.insert(real) {
            let inner = fs::read_dir(&path).into_iter().flatten().flatten();
            paths.extend(inner.map(|entry| entry.path()));
        }
    }
    None
}

struct Ways {
    starting: String,
    continuing: String,
}

impl Ways {
    fn round(passed: &str, default: &str) -> Self {
        let rest = format!("pload once your tests have moved {passed} to origin's {default} tip");
        Self {
            starting: format!("U{rest}"),
            continuing: format!("u{rest}"),
        }
    }
}

const EVERY_BUILD: u32 = 100_000;

pub(crate) fn nothing_newer_live(
    game: &Project,
    script: &scripts::AppScript,
    behind: &project::Behind,
    (passed, default): (&str, &str),
) -> Result<(), ExitCode> {
    let ways = Ways::round(passed, default);
    let targets: Vec<&str> = script
        .set_live
        .as_deref()
        .into_iter()
        .chain((!game.released).then_some("default"))
        .collect();
    let Some(api) = key_at_hand()? else {
        let place = match behind {
            project::Behind::GreenTip => format!("the tip of origin's {passed}"),
            project::Behind::Tagged(tag) => format!("origin's tag {tag}"),
        };
        return Err(fail(
            &format!(
                "the commit is {place}, behind its {default}, and needs a \
                 Web API key to see which builds are live. Set STEAMSHIP_WEB_API_KEY, run \
                 steamship login --web-api-key-only, or {}",
                ways.continuing
            ),
            REFUSED,
        ));
    };
    let spinner = Spinner::start("live", "asking Steam which builds are live", false);
    let branches = match api.branches(script.app_id) {
        Ok(branches) => branches,
        // Steam lists no branch while nothing is live on default, and another may still hold a
        // newer build.
        Err(error) if why_unanswered(&api, script.app_id, &error).is_some() => {
            spinner.failed("no branches listed");
            return Err(fail(
                &format!(
                    "Steam lists no branches while nothing is live on the default branch, so \
                     the live builds cannot be compared. {}",
                    ways.starting
                ),
                REFUSED,
            ));
        }
        Err(error) => return Err(unasked(spinner, &error, &ways)),
    };
    let shown: Vec<&str> = targets
        .iter()
        .map(|target| branch::shown_name(target))
        .collect();
    if targets
        .iter()
        .all(|target| upload::live_build(&branches, &[], target).is_none())
    {
        spinner.skipped(&format!("nothing live on {}", show::listed(&shown, " or ")));
        return Ok(());
    }
    match api.builds(script.app_id, EVERY_BUILD) {
        Ok(builds) => in_history(game, &targets, (&branches, &builds), spinner, &ways),
        Err(error) => Err(unasked(spinner, &error, &ways)),
    }
}

fn unasked(spinner: Spinner, error: &webapi::Error, ways: &Ways) -> ExitCode {
    spinner.failed(&failed_word(error));
    let passing = match error {
        webapi::Error::Status(status, _) => *status == 429 || *status >= 500,
        webapi::Error::Unreachable(_) | webapi::Error::Unreadable(_) => true,
        webapi::Error::NotAKey | webapi::Error::Refused | webapi::Error::Failed { .. } => false,
    };
    let next = if passing {
        format!("Try again, or {}", ways.continuing)
    } else {
        ways.starting.clone()
    };
    fail(
        &format!(
            "Steam did not say which builds are live: {}. {next}",
            answered(error).trim_end_matches('.')
        ),
        FAILED,
    )
}

fn in_history(
    game: &Project,
    targets: &[&str],
    (branches, builds): (&[webapi::Branch], &[webapi::Build]),
    spinner: Spinner,
    ways: &Ways,
) -> Result<(), ExitCode> {
    let mut compared = Vec::new();
    for target in targets {
        let Some((build_id, description)) = upload::live_build(branches, builds, target) else {
            continue;
        };
        let on = branch::shown_name(target);
        let live = format!("BuildID {build_id}, live on {on},");
        let why = match description.map(upload::version_and_commit) {
            None => {
                format!("{live} is not among the builds Steam lists, so it cannot be compared")
            }
            Some(None) => {
                format!("{live} has a description that names no commit, so it cannot be compared")
            }
            Some(Some((_, commit))) => match green::in_history(&game.root, commit) {
                Ok(true) => {
                    compared.push(on);
                    continue;
                }
                Ok(false) => {
                    format!("{live} was made from {commit}, which is not in this commit's history")
                }
                Err(why) => {
                    spinner.failed(&format!("{on}'s build not compared"));
                    return Err(fail(
                        &format!(
                            "{live} could not be compared: {}. Try again, or {}",
                            why.trim_end_matches('.'),
                            ways.continuing
                        ),
                        FAILED,
                    ));
                }
            },
        };
        spinner.failed(&format!("refused for {on}'s build"));
        let released = if *target == "default" && !game.released {
            ". If the game is out on Steam, commit released = true in steamship.toml and upload \
             once your tests have passed it, as a released game's uploads leave the default \
             branch alone"
        } else {
            ""
        };
        return Err(fail(
            &format!("{why}. {}{released}", ways.starting),
            REFUSED,
        ));
    }
    let (noun, verb) = if compared.len() == 1 {
        ("build", "comes")
    } else {
        ("builds", "come")
    };
    spinner.done(&format!(
        "the {noun} live on {} {verb} from this commit's history",
        show::listed(&compared, " and ")
    ));
    Ok(())
}

pub(crate) fn green_commit(
    root: &Path,
    branch: &str,
    policy: green::Policy,
) -> Result<green::Shipped, ExitCode> {
    let spinner = Spinner::start(
        "green",
        &format!("asking origin whether the commit is on {branch}"),
        false,
    );
    match green::require(root, branch, policy) {
        Ok(shipped) => {
            spinner.done(&if shipped.green {
                format!("{}, on origin's {branch}", project::short(&shipped.commit))
            } else {
                format!(
                    "{}, not on origin's {branch}, uploaded as --allow-ungreen asks",
                    project::short(&shipped.commit)
                )
            });
            Ok(shipped)
        }
        Err(why) => {
            spinner.failed(&format!("the commit is not on origin's {branch}"));
            Err(fail(&why, REFUSED))
        }
    }
}

fn run_upload(upload: &Upload<'_>) -> (ExitCode, Option<String>) {
    match try_upload(upload) {
        Ok(uploaded) => uploaded,
        Err(code) => (code, None),
    }
}

fn record_live(
    home: &Path,
    prepared: &upload::Prepared,
    (outcome, live): (&upload::Outcome, Live),
    shipped: Option<&green::Shipped>,
) {
    let (upload::Outcome::Built { build_id: built }, Some(shipped)) = (outcome, shipped) else {
        return;
    };
    let build_id = *built;
    let branches = prepared
        .set_live
        .iter()
        .filter(|_| live.branch)
        .map(String::as_str)
        .chain(live.default.then_some("default"));
    for on in branches {
        let kept = ledger::record(
            home,
            ledger::Entry {
                app: prepared.app_id,
                branch: on.to_owned(),
                build_id,
                commit: shipped.commit.clone(),
                green: shipped.green,
                rollback: false,
            },
        );
        if let Err(why) = kept {
            show::note(&format!(
                "BuildID {build_id} on {on} was not recorded, so rollback cannot return to it: {why}"
            ));
        }
    }
}

fn built_refusal(request: &Upload<'_>, found: &check::Report) -> Option<String> {
    request.kept.and_then(Kept::refusal).or_else(|| {
        let root = request.inside?;
        outside(root, request.script, request.content_root, found)
    })
}

fn prepared_copy(
    request: &Upload<'_>,
    home: &Path,
    description: &str,
    branch: Branch,
) -> Result<upload::Prepared, ExitCode> {
    let mut prepared = upload::prepare_in(
        home,
        request.script,
        description,
        request.preview,
        request.content_root,
    )
    .map_err(|error| fail(&error, FAILED))?;
    // steamcmd uploads everything before Steam refuses to commit a build to a branch the app
    // cannot have yet, so the build goes up set live nowhere by steamcmd.
    if branch == Branch::Unbranched && !request.preview {
        prepared
            .hold_back_set_live()
            .map_err(|error| fail(&error, FAILED))?;
    }
    Ok(prepared)
}

fn try_upload(request: &Upload<'_>) -> Result<(ExitCode, Option<String>), ExitCode> {
    if request.json {
        show::divert();
    }
    let (title, doing, again) = wording(request.preview);
    show::title(title);
    let (packed, account) = run_as(request.account)?;
    let (found, branch) = checked(request.script, false, request.content_root)?;
    let needing = needs_redistributable(&found)?;
    let (description, from_git) = described(request.script, request.version)?;
    let (held, home, manifest) = ready()?;
    restore(packed.as_ref(), &home)?;
    let prepared = prepared_copy(request, &home, &description, branch)?;
    if let Some(why) = built_refusal(request, &found) {
        return Err(fail(&why, REFUSED));
    }
    if needing {
        ticked_on_steam(&found, (&held, &home, &manifest), &account, packed.as_ref())?;
    }
    let (default, in_run) = default_key(
        request.default,
        (&held, &home, &manifest),
        (&account, prepared.app_id, packed.as_ref()),
    )
    .inspect_err(|_| hide_in_logs(&home, &account, prepared.app_id))?;
    let saved = prepared.output.join("steamcmd.log");
    let steam = Steam {
        account: &account,
        prepared: &prepared,
        home: &home,
        saved: &saved,
        preview: request.preview,
        info_of: in_run.then_some(prepared.app_id),
    };
    let steamcmd_logs = steamcmd::state_folder(&home, Platform::THIS).join("logs");
    let marks = dump::Marks::take(&steamcmd_logs);
    let Ran {
        outcome,
        spinner,
        took,
        redactor,
        before,
        info,
        log,
        written,
        dropped,
        ..
    } = match build_retrying(&steam, (doing, again)) {
        Ok(ran) => ran,
        Err(halt) => {
            if request.json {
                print_halted(&halt, &prepared, &description);
            }
            return Err(halt.code);
        }
    };
    let (default, spinner) = shown_unreleased(
        default,
        &outcome,
        info.as_deref().map(|info| (info, redactor.is_some())),
        (prepared.app_id, spinner, doing),
    );
    let outcome = found_on_steam(outcome, &prepared, &description, from_git);
    let reporting = Reporting {
        spinner,
        took: &took,
        prepared: &prepared,
        log: &log,
        shown: redactor.is_some(),
        redactor: redactor.as_ref().unwrap_or(&before),
        answers: redactor.as_ref(),
        packed: packed.as_ref(),
        default: default.as_ref().map(|(api, _)| api),
        no_default: request.kept.is_some(),
    };
    let reported = report(&outcome, reporting);
    if !from_git && !request.preview {
        say_how_listed(&outcome, dropped, prepared.app_id, &description);
    }
    record_live(&home, &prepared, (&outcome, reported.live), request.shipped);
    if let Some((api, from)) = default {
        offer_to_keep(&home, &api, from);
    }
    if matches!(
        outcome,
        upload::Outcome::Failed(_) | upload::Outcome::BuiltThenFailed { .. }
    ) && let Some(redactor) = &redactor
    {
        let added = marks.added(&steamcmd_logs);
        dump_failed(written.then_some(saved), &prepared, &added, redactor);
    }
    let after = checked_after(&held, &manifest, &outcome, &prepared);
    if request.json {
        let shown = (&reported, redactor.as_ref().unwrap_or(&before));
        let ended = (&outcome, (reported.code, &after));
        print_ended(ended, shown, (&prepared, &description));
    }
    after.map_err(|(stopped, _)| stopped)?;
    Ok((reported.code, prepared.held_back))
}

fn described(script: &Path, version: &str) -> Result<(String, bool), ExitCode> {
    let commit = upload::commit(script).map_err(|error| fail(&error, REFUSED))?;
    let from_git = commit.is_some();
    let description = upload::description(version, &commit.unwrap_or_else(now))
        .map_err(|error| fail(&error, REFUSED))?;
    show::field("build", &description);
    if !from_git {
        show::note(
            "no Git repository holds the scripts, so the build is described by its version and \
             the time in UTC",
        );
    }
    Ok((description, from_git))
}

fn now() -> String {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    calendar::timestamp(since.as_secs())
}

fn say_how_listed(outcome: &upload::Outcome, dropped: bool, app: u32, description: &str) {
    let upload::Outcome::Failed(reasons) = outcome else {
        return;
    };
    let refused = reasons
        .iter()
        .any(|reason| reason.starts_with("Failed to commit build"));
    if dropped || refused {
        show::note(&format!(
            "if this run's build reached Steam, steamship builds {app} lists it as \
             \"{description}\""
        ));
    }
}

type Checked = Result<(), (ExitCode, String)>;

fn print_halted(halt: &Halt, prepared: &upload::Prepared, description: &str) {
    if let Some(earlier) = &halt.earlier {
        let error = error_of(halt.code, "", Some(&halt.failure), None);
        let line = summary(earlier, Live::default(), prepared, description, error);
        print_line(&line);
    }
}

fn print_ended(
    ended: (&upload::Outcome, (ExitCode, &Checked)),
    (reported, shown): (&Reported, &Redactor),
    (prepared, description): (&upload::Prepared, &str),
) {
    let (outcome, (code, after)) = ended;
    let (exit, later) = match after {
        Ok(()) => (code, None),
        Err((stopped, why)) => (*stopped, Some(redacted(shown, why))),
    };
    let holds = format!(
        "Steam holds a build of app {0}, so a second upload would make another. List it with \
         steamship builds {0}",
        prepared.app_id
    );
    let error = error_of(exit, &holds, reported.failure.as_ref(), later.as_deref());
    print_line(&summary(
        outcome,
        reported.live,
        prepared,
        description,
        error,
    ));
}

pub(crate) fn print_line(line: &serde_json::Value) {
    show::plain(&format!("{line}\n"));
}

pub(crate) struct Failure {
    code: &'static str,
    message: String,
}

impl Failure {
    pub(crate) const fn new(code: &'static str, message: String) -> Self {
        Self { code, message }
    }

    pub(crate) fn of_reasons(code: &'static str, reasons: &[String], log: &str) -> Self {
        let message = if reasons.is_empty() {
            log.strip_prefix("log  ").unwrap_or(log).to_owned()
        } else {
            reasons.join("\n")
        };
        Self { code, message }
    }

    pub(crate) fn json(&self) -> serde_json::Value {
        builds::failure_json(self.code, &self.message)
    }
}

pub(crate) fn login_failure(code: ExitCode, message: String) -> Failure {
    let word = if code == ExitCode::from(LIMITED) {
        "login-limited"
    } else {
        "not-logged-in"
    };
    Failure::new(word, message)
}

pub(crate) fn said(headline: &str, reason: &str) -> String {
    if reason.is_empty() {
        headline.to_owned()
    } else {
        format!("{headline}: {reason}")
    }
}

pub(crate) fn not_run(error: &dyn Display, redactor: Option<&Redactor>) -> (ExitCode, Failure) {
    let code = fail(error, FAILED);
    let message = error.to_string();
    let message = redactor.map_or_else(|| message.clone(), |redactor| redacted(redactor, &message));
    (
        code,
        Failure {
            code: "steamcmd-not-run",
            message,
        },
    )
}

pub(crate) fn error_of(
    exit: ExitCode,
    held: &str,
    first: Option<&Failure>,
    later: Option<&str>,
) -> Option<serde_json::Value> {
    if exit == ExitCode::SUCCESS {
        return None;
    }
    if exit == ExitCode::from(UNFINISHED) {
        let message = [Some(held), first.map(|first| first.message.as_str()), later]
            .into_iter()
            .flatten()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        return Some(builds::failure_json("unfinished", &message));
    }
    Some(match (first, later) {
        (Some(first), _) => first.json(),
        (None, later) => builds::failure_json("steamcmd-install", later.unwrap_or_default()),
    })
}

const fn wording(preview: bool) -> (&'static str, &'static str, &'static str) {
    if preview {
        (
            "upload, dry run",
            "computing the build",
            "computing the build again",
        )
    } else {
        ("upload", "uploading", "uploading again")
    }
}

fn checked_after(
    held: &install::Held,
    manifest: &Manifest,
    outcome: &upload::Outcome,
    prepared: &upload::Prepared,
) -> Checked {
    let Err(error) = install::verify(held, manifest) else {
        return Ok(());
    };
    let kept = outcome.kept_on_steam(prepared.set_live.as_deref());
    let failed = late(steamcmd_failed(&error), kept);
    if kept {
        let app = prepared.app_id;
        show::note(&format!(
            "Steam holds a build of app {app}, so a second upload would make another"
        ));
        show::hint(Hint {
            before: "list it with ",
            command: &format!("steamship builds {app}"),
            after: "",
        });
    }
    Err((failed, error.to_string()))
}

fn default_key(
    asked: bool,
    (held, home, manifest): (&install::Held, &Path, &Manifest),
    (account, app, packed): (&Account, u32, Option<&ci::Login>),
) -> Result<(Option<(webapi::Api, KeyFrom)>, bool), ExitCode> {
    if !asked {
        return Ok((None, false));
    }
    if key_variable().is_some() || keychain::has(home).unwrap_or(false) {
        return Ok((Some(web_api(home)?), true));
    }
    let shown = default_unreleased(home, account, app, packed);
    if shown.is_err() {
        install::verify(held, manifest).map_err(|error| steamcmd_failed(&error))?;
    }
    Ok(match shown? {
        Ok(()) => (Some(web_api(home)?), false),
        Err(why) => {
            show::note(&format!(
                "{why}. The build goes up without being set live on default"
            ));
            (None, false)
        }
    })
}

fn shown_unreleased<Key>(
    default: Option<Key>,
    outcome: &upload::Outcome,
    info: Option<(&str, bool)>,
    (app, spinner, doing): (u32, Spinner, &str),
) -> (Option<Key>, Spinner) {
    let Some((info, may_show)) = info else {
        return (default, spinner);
    };
    let Some(key) = default else {
        return (None, spinner);
    };
    let (upload::Outcome::Built { build_id } | upload::Outcome::BuiltThenFailed { build_id, .. }) =
        outcome
    else {
        return (None, spinner);
    };
    let (judged, said) = match release::info_from_console(info, app, "app info") {
        Ok(shown) => {
            let (judged, said) = release_judged(release::state(&shown), app, DEFAULT_RELEASED);
            (
                judged.map_err(|why| {
                    format!("{why}. The build goes up without being set live on default")
                }),
                said,
            )
        }
        Err(why) => (
            Err(format!(
                "{}. The build goes up without being set live on default. While the app is \
                 unreleased, steamship promote {app} --build {build_id} --branch default does that",
                if may_show {
                    why.to_string()
                } else {
                    "steamcmd's app info could not be read".to_owned()
                }
            )),
            "not shown".to_owned(),
        ),
    };
    let said = if may_show {
        said
    } else {
        said.split_once(" (")
            .map_or(said.as_str(), |(head, _)| head)
            .to_owned()
    };
    let spinner = spinner.around(
        || match &judged {
            Ok(()) => show::done("steam", &said),
            Err(why) => {
                show::failed("steam", &said);
                show::note(why);
            }
        },
        doing,
        true,
    );
    (judged.is_ok().then_some(key), spinner)
}

fn dump_failed(
    saved: Option<PathBuf>,
    prepared: &upload::Prepared,
    added: &[(String, Vec<u8>)],
    redactor: &Redactor,
) {
    let mut files: Vec<(String, PathBuf)> = saved
        .map(|saved| ("steamcmd's console".to_owned(), saved))
        .into_iter()
        .collect();
    files.push((format!("app_build_{}.log", prepared.app_id), prepared.log()));
    files.extend(depot_logs(&prepared.output));
    dump_in_actions(&files, &[], added, redactor);
}

struct Steam<'upload> {
    account: &'upload Account,
    prepared: &'upload upload::Prepared,
    home: &'upload Path,
    saved: &'upload Path,
    preview: bool,
    info_of: Option<u32>,
}

struct Ran {
    outcome: upload::Outcome,
    retry: Option<upload::Retry>,
    spinner: Spinner,
    took: String,
    redactor: Option<Redactor>,
    before: Redactor,
    info: Option<String>,
    log: String,
    written: bool,
    dropped: bool,
}

struct Halt {
    code: ExitCode,
    failure: Failure,
    earlier: Option<upload::Outcome>,
}

fn build_retrying(steam: &Steam<'_>, (doing, again): (&str, &str)) -> Result<Ran, Halt> {
    let mut ran = build(steam, doing, steam.info_of).map_err(|(code, failure)| Halt {
        code,
        failure,
        earlier: None,
    })?;
    let info = ran.info.take();
    let mut tries = upload::Tries::default();
    let mut dropped = false;
    while let Some(retry) = ran.retry.take() {
        dropped |= matches!(
            retry,
            upload::Retry::NoConnection | upload::Retry::Disconnected
        );
        let next = tries.next(&retry);
        match retry {
            upload::Retry::Unserved(unserved) => {
                let depot = unserved.depot;
                let upload::Next::Wait(patience) = next else {
                    upload::still_unserved(&mut ran.outcome, depot);
                    break;
                };
                ran.spinner.failed(&format!(
                    "Steam's CDN does not serve depot {depot}'s last manifest yet"
                ));
                let waiting = Spinner::start(
                    "cdn",
                    &format!("waiting for depot {depot}'s last manifest"),
                    true,
                );
                let served = download::served(&unserved.url, patience);
                tries.spent(waiting.elapsed());
                let waited = show::took(waiting.elapsed());
                match served {
                    download::Served::Yes => waiting.done(&format!("served after {waited}")),
                    // The CDN answers 401 for a request code it does not take, as one that has
                    // expired, and steamcmd's next run is given a new one.
                    download::Served::Otherwise(status) => {
                        waiting.done(&format!(
                            "answered {status} after {waited} and is asked again"
                        ));
                    }
                    download::Served::No => {
                        ran.spinner = waiting;
                        ran.took = waited;
                        upload::still_unserved(&mut ran.outcome, depot);
                        break;
                    }
                }
            }
            lost @ (upload::Retry::NoConnection
            | upload::Retry::Disconnected
            | upload::Retry::NoClientConfig) => {
                if next == upload::Next::GiveUp {
                    break;
                }
                let what = match lost {
                    upload::Retry::Disconnected => "Steam disconnected steamcmd",
                    upload::Retry::NoClientConfig => "Steam sent steamcmd no client config",
                    upload::Retry::NoConnection | upload::Retry::Unserved(_) => {
                        "no connection to Steam's build server"
                    }
                };
                ran.spinner.failed(&format!("{what} after {}", ran.took));
            }
        }
        let earlier = ran.outcome;
        ran = build(steam, again, None).map_err(|(code, failure)| Halt {
            code,
            failure,
            earlier: Some(earlier),
        })?;
    }
    ran.info = info;
    ran.dropped = dropped;
    Ok(ran)
}

fn build(steam: &Steam<'_>, doing: &str, info_of: Option<u32>) -> Result<Ran, (ExitCode, Failure)> {
    upload::clear_log(steam.prepared).map_err(|error| not_run(&error, None))?;
    let removed = match fs::remove_file(steam.saved) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Some(error),
        Err(_) | Ok(()) => None,
    };
    let name = steam.account.name();
    let before = Redactor::for_home(steam.home)
        .map_err(|error| not_run(&error, None))?
        .and_name(name);
    let spinner = Spinner::start("steam", doing, true);
    let finished = steamcmd::upload(steam.account, &steam.prepared.script, info_of).run(steam.home);
    let took = show::took(spinner.elapsed());
    let finished = match finished {
        Ok(finished) => finished,
        Err(error) => {
            spinner.failed(&format!("could not start after {took}"));
            return Err(not_run(&error, Some(&before)));
        }
    };
    // steamcmd may renew its token as it runs, so what is shown or saved of the run is redacted
    // with the secrets from after it too. Without them nothing of its output is shown or kept.
    let after = Redactor::for_home(steam.home);
    let log = fs::read(steam.prepared.log()).ok();
    let mut console = String::from_utf8_lossy(&finished.output).into_owned();
    let info = info_of.map(|app| {
        release::info_at(&console, app).map_or_default(|at| console.drain(at).collect::<String>())
    });
    let log = log.as_deref().map(String::from_utf8_lossy);
    let outcome = upload::judge(
        steam.prepared.app_id,
        finished.code,
        &console,
        log.as_deref(),
        steam.preview,
    );
    let retry = if matches!(outcome, upload::Outcome::Failed(_)) && run::told().is_none() {
        upload::retry(&console, log.as_deref())
    } else {
        None
    };
    let (redactor, written, line) = match after {
        Ok(after) => {
            let redactor = before.clone().and(after);
            let saved = fs::write(steam.saved, redactor.redact(&finished.output));
            let (written, mut line) = console_line(steam, saved.err(), removed);
            if let Err(error) = redactor.redact_logs(&steam.prepared.output) {
                line = format!("{line}. {}", logs_unredacted(&error));
            }
            (Some(redactor), written, line)
        }
        Err(error) => {
            let removed_logs = redact::remove_logs(&steam.prepared.output);
            (None, false, logs_removed(steam, &error, removed_logs.err()))
        }
    };
    Ok(Ran {
        outcome,
        retry,
        spinner,
        took,
        redactor,
        before,
        info,
        log: line,
        written,
        dropped: false,
    })
}

fn logs_unredacted(error: &io::Error) -> String {
    format!(
        "These logs may still hold the token or the account's name: {error}. Check them before \
         you share them"
    )
}

fn hide_in_logs(home: &Path, account: &Account, app: u32) {
    let output = home.join(upload::APPS).join(app.to_string()).join("output");
    let done = Redactor::for_home(home).map_or_else(
        |_| redact::remove_logs(&output),
        |redactor| redactor.and_name(account.name()).redact_logs(&output),
    );
    if let Err(error) = done {
        show::note(&logs_unredacted(&error));
    }
}

fn console_line(
    steam: &Steam<'_>,
    failed: Option<io::Error>,
    removed: Option<io::Error>,
) -> (bool, String) {
    let own = steam.prepared.log();
    let Some(error) = failed else {
        let line = format!(
            "log  {}, and steamcmd's own log in {}",
            steam.saved.display(),
            own.display()
        );
        return (true, line);
    };
    let line = format!(
        "log  steamcmd's own log is in {}. Its console could not be written to {}: {error}{}",
        own.display(),
        steam.saved.display(),
        earlier_kept(removed)
    );
    (false, line)
}

pub(crate) fn earlier_kept(removed: Option<io::Error>) -> String {
    removed.map_or_else(String::new, |why| {
        format!(". The earlier console could not be removed: {why}")
    })
}

pub(crate) fn login_unread(error: &io::Error) -> String {
    format!(
        "log  none kept, since steamcmd's login could not be read again to hide its secrets: \
         {error}"
    )
}

fn logs_removed(steam: &Steam<'_>, error: &io::Error, removed: Option<io::Error>) -> String {
    let output = steam.prepared.output.display();
    let kept = login_unread(error);
    removed.map_or_else(
        || format!("{kept}. The logs in {output} were removed"),
        |why| format!("{kept}. {why}. Remove the logs in {output}"),
    )
}

fn confirmed_live(app: u32, branch: &str, build_id: u64, answers: Option<&Redactor>) -> bool {
    const APART: Duration = Duration::from_secs(2);
    let Ok(Some(api)) = key_at_hand() else {
        return true;
    };
    let spinner = Spinner::start("branch", "asking Steam what is live", false);
    let seen = upload::live_asked(APART, || {
        api.branches(app)
            .map(|branches| upload::live_now(&branches, branch, build_id))
    });
    match seen {
        Ok(upload::Live::Confirmed) => {
            spinner.done(&format!("{branch}: BuildID {build_id}, as Steam shows it"));
            true
        }
        Ok(upload::Live::Other(other)) => {
            spinner.failed(&format!("{branch}: BuildID {other}, as Steam shows it"));
            false
        }
        Ok(upload::Live::Missing) => {
            spinner.failed(&format!("{branch}: no such branch on Steam"));
            false
        }
        Err(error) => {
            spinner.failed("not confirmed");
            show::aside(&steams_words(&error, answers));
            true
        }
    }
}

fn found_on_steam(
    outcome: upload::Outcome,
    prepared: &upload::Prepared,
    description: &str,
    from_git: bool,
) -> upload::Outcome {
    let upload::Outcome::Failed(reasons) = &outcome else {
        return outcome;
    };
    if upload::commit_refused(reasons, prepared.set_live.as_deref()).is_none() {
        return outcome;
    }
    let Ok(Some(api)) = key_at_hand() else {
        return outcome;
    };
    let found = api.builds(prepared.app_id, 10).ok().and_then(|builds| {
        if from_git {
            upload::uploaded_as(&builds, description)
        } else {
            upload::only_uploaded_as(&builds, description)
        }
    });
    let Some(build_id) = found else {
        return outcome;
    };
    upload::Outcome::BuiltThenFailed {
        build_id,
        reasons: reasons.clone(),
    }
}

struct Reporting<'upload> {
    spinner: Spinner,
    took: &'upload str,
    prepared: &'upload upload::Prepared,
    log: &'upload str,
    shown: bool,
    redactor: &'upload Redactor,
    answers: Option<&'upload Redactor>,
    packed: Option<&'upload ci::Login>,
    default: Option<&'upload webapi::Api>,
    no_default: bool,
}

#[derive(Clone, Copy, Default)]
struct Live {
    branch: bool,
    default: bool,
}

struct Reported {
    code: ExitCode,
    live: Live,
    failure: Option<Failure>,
}

impl Reported {
    fn unfinished(live: Live, headline: &str, reason: &str) -> Self {
        Self {
            code: ExitCode::from(UNFINISHED),
            live,
            failure: Some(Failure {
                code: "unfinished",
                message: said(headline, reason),
            }),
        }
    }
}

fn promote_hint(app: u32, build_id: u64, branch: &str) {
    let typed = branch::typed(branch);
    let named = if typed == branch {
        String::new()
    } else {
        format!(", where {typed} is {branch}")
    };
    show::hint(Hint {
        before: "set it live with ",
        command: &format!("steamship promote {app} --build {build_id} --branch {typed}"),
        after: &named,
    });
}

fn report(outcome: &upload::Outcome, reporting: Reporting<'_>) -> Reported {
    let Reporting {
        spinner,
        took,
        prepared,
        log: logs,
        shown,
        redactor,
        answers,
        packed,
        default,
        no_default,
    } = reporting;
    let app = prepared.app_id;
    let (code, failure) = match outcome {
        upload::Outcome::Built { build_id } => {
            spinner.done(&format!("uploaded in {took}"));
            hand_on(*build_id);
            let live = prepared.held_back.as_ref().map_or_else(
                || {
                    set_live(
                        app,
                        *build_id,
                        prepared.set_live.as_deref(),
                        default,
                        logs,
                        answers,
                    )
                },
                |branch| {
                    first_on_default(app, *build_id, branch, (default, no_default), logs, answers)
                },
            );
            return live;
        }
        upload::Outcome::Previewed => {
            spinner.done(&format!("dry run finished in {took}"));
            show::success("nothing was uploaded, as asked", logs);
            (ExitCode::SUCCESS, None)
        }
        upload::Outcome::NotLoggedIn(line) => {
            spinner.failed(&format!("refused after {took}"));
            let (code, message) = login_refusal(line, redactor, packed);
            (code, Some(login_failure(code, message)))
        }
        upload::Outcome::BuiltThenFailed { build_id, reasons } => {
            spinner.failed(&format!("failed after {took}"));
            let headline = format!("app {app}: built as BuildID {build_id}, then steamcmd failed");
            show::failure(&headline, "", None);
            let mut lines = vec![headline];
            for reason in reasons.iter().filter(|_| shown) {
                let reason = redacted(redactor, reason);
                show::failure(&reason, "", None);
                lines.push(reason);
            }
            if let Some(why) = upload::commit_refused(reasons, prepared.set_live.as_deref()) {
                show::note(&why);
            }
            let branches = prepared
                .set_live
                .iter()
                .map(String::as_str)
                .chain(default.map(|_| "default"));
            for branch in branches {
                promote_hint(app, *build_id, branch);
            }
            show::note(logs);
            hand_on(*build_id);
            let failure = Failure::new("unfinished", lines.join("\n"));
            (ExitCode::from(UNFINISHED), Some(failure))
        }
        upload::Outcome::Failed(reasons) => {
            spinner.failed(&format!("failed after {took}"));
            let lines: Vec<String> = reasons
                .iter()
                .filter(|_| shown)
                .map(|reason| redacted(redactor, reason))
                .collect();
            for line in &lines {
                show::failure(line, "", None);
            }
            let (code, failure) = refused(reasons, &lines, (prepared, no_default), logs);
            (code, Some(failure))
        }
    };
    Reported {
        code,
        live: Live::default(),
        failure,
    }
}

fn refused(
    reasons: &[String],
    lines: &[String],
    (prepared, no_default): (&upload::Prepared, bool),
    logs: &str,
) -> (ExitCode, Failure) {
    let kept = upload::commit_refused(reasons, prepared.set_live.as_deref());
    if let Some(why) = &kept {
        show::note(upload::NOT_LIVE);
        show::note(why);
        show::hint(Hint {
            before: "see the app's branches with ",
            command: &format!("steamship builds {}", prepared.app_id),
            after: "",
        });
        if !no_default {
            show::hint(Hint {
                before: "on a new app, set it live on the default branch first with ",
                command: &format!(
                    "steamship promote {} --build <BuildID> --branch default",
                    prepared.app_id
                ),
                after: ", which needs a Web API key",
            });
        }
    }
    show::note(logs);
    let (code, word) = if kept.is_some() {
        (UNFINISHED, "unfinished")
    } else {
        (FAILED, "steamcmd-failed")
    };
    (ExitCode::from(code), Failure::of_reasons(word, lines, logs))
}

fn steams_words(error: &webapi::Error, answers: Option<&Redactor>) -> String {
    error.said_with(&|steam| redact::answer(answers, steam))
}

pub(crate) fn redacted(redactor: &Redactor, text: &str) -> String {
    String::from_utf8_lossy(&redactor.redact_secrets(text.as_bytes())).into_owned()
}

fn set_live(
    app: u32,
    build_id: u64,
    branch: Option<&str>,
    default: Option<&webapi::Api>,
    logs: &str,
    answers: Option<&Redactor>,
) -> Reported {
    if let Some(branch) = branch
        && !confirmed_live(app, branch, build_id, answers)
    {
        let headline = format!(
            "app {app}: BuildID {build_id} uploaded, but Steam does not show it live on {branch}"
        );
        show::failure(
            &headline,
            "",
            Some(Hint {
                before: "set it live with ",
                command: &format!(
                    "steamship promote {app} --build {build_id} --branch {}",
                    branch::typed(branch)
                ),
                after: "",
            }),
        );
        show::note(logs);
        return Reported::unfinished(Live::default(), &headline, "");
    }
    let mut live = Live {
        branch: branch.is_some(),
        default: false,
    };
    if let Some(api) = default {
        if let Err(why) = live_on_default(api, app, build_id, branch, answers) {
            show::note(logs);
            return Reported::unfinished(live, &why, "");
        }
        live.default = true;
    }
    let set = match (branch, live.default) {
        (Some(branch), true) => format!(", set live on {branch} and default"),
        (Some(branch), false) => format!(", set live on {branch}"),
        (None, true) => ", set live on default".to_owned(),
        (None, false) => String::new(),
    };
    show::success(&format!("app {app}: BuildID {build_id}{set}"), logs);
    Reported {
        code: ExitCode::SUCCESS,
        live,
        failure: None,
    }
}

fn first_on_default(
    app: u32,
    build_id: u64,
    branch: &str,
    (default, no_default): (Option<&webapi::Api>, bool),
    logs: &str,
    answers: Option<&Redactor>,
) -> Reported {
    let make = format!(
        "make {branch} in Steamworks under SteamPipe, Builds, and set the build live there with "
    );
    let promote = format!(
        "steamship promote {app} --build {build_id} --branch {}",
        branch::typed(branch)
    );
    let Some(api) = default else {
        let headline = format!("app {app}: BuildID {build_id} uploaded, but set live nowhere");
        let reason = format!(
            "app {app} has no branch but default until a build is live there, so steamcmd was \
             not asked to set it live on {branch}"
        );
        let on_default = format!("steamship promote {app} --build {build_id} --branch default");
        show::failure(
            &headline,
            &reason,
            (!no_default).then_some(Hint {
                before: "set it live on default with ",
                command: &on_default,
                after: "",
            }),
        );
        show::hint(Hint {
            before: &make,
            command: &promote,
            after: "",
        });
        show::note(logs);
        return Reported::unfinished(Live::default(), &headline, &reason);
    };
    let reported = set_live(app, build_id, None, Some(api), logs, answers);
    if reported.live.default {
        show::note(&format!(
            "not set live on {branch}: Steam gives app {app} no branch but default until a build \
             is live there"
        ));
        show::hint(Hint {
            before: &make,
            command: &promote,
            after: "",
        });
    }
    reported
}

fn live_on_default(
    api: &webapi::Api,
    app: u32,
    build_id: u64,
    branch: Option<&str>,
    answers: Option<&Redactor>,
) -> Result<(), String> {
    let spinner = Spinner::start("default", "setting it live", false);
    let Err(error) = api.set_live(app, build_id, branch::DEFAULT_KEY) else {
        spinner.done("set live");
        return Ok(());
    };
    spinner.failed("not set live");
    let also = branch.map_or_else(String::new, |branch| format!(" and live on {branch}"));
    let headline = format!(
        "app {app}: BuildID {build_id} uploaded{also}, but Steam did not set it live on default"
    );
    let reason = steams_words(&error, answers);
    show::failure(
        &headline,
        &reason,
        Some(Hint {
            before: "set it live with ",
            command: &format!("steamship promote {app} --build {build_id} --branch default"),
            after: "",
        }),
    );
    Err(said(&headline, &reason))
}

fn summary(
    outcome: &upload::Outcome,
    live: Live,
    prepared: &upload::Prepared,
    description: &str,
    error: Option<serde_json::Value>,
) -> serde_json::Value {
    let branch = prepared.set_live.as_ref().or(prepared.held_back.as_ref());
    let build_id = match outcome {
        upload::Outcome::Built { build_id } | upload::Outcome::BuiltThenFailed { build_id, .. } => {
            Some(*build_id)
        }
        upload::Outcome::Previewed
        | upload::Outcome::NotLoggedIn(_)
        | upload::Outcome::Failed(_) => None,
    };
    let label = if *outcome == upload::Outcome::Previewed {
        Some("dry-run")
    } else {
        outcome
            .kept_on_steam(prepared.set_live.as_deref())
            .then_some("uploaded")
    };
    let mut printed = serde_json::json!({
        "outcome": label,
        "app": prepared.app_id,
        "build_id": build_id,
        "branch": branch,
        "live": live.branch,
        "default": live.default,
        "description": description,
    });
    if let (Some(error), Some(fields)) = (error, printed.as_object_mut()) {
        drop(fields.insert("error".to_owned(), error));
    }
    printed
}

fn depot_logs(output: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(output)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let log = Path::new(&name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("log"));
            (name.starts_with("depot_build_") && log).then(|| (name, entry.path()))
        })
        .collect();
    found.sort();
    found
}

fn hand_on(build_id: u64) {
    output("build-id", build_id, "the BuildID");
}

pub(crate) fn output(name: &str, value: u64, what: &str) {
    let Some(outputs) = env::var_os("GITHUB_OUTPUT").filter(|path| !path.is_empty()) else {
        return;
    };
    let written = fs::OpenOptions::new()
        .append(true)
        .open(&outputs)
        .and_then(|mut file| {
            io::Write::write_all(&mut file, format!("{name}={value}\n").as_bytes())
        });
    if let Err(error) = written {
        show::note(&format!(
            "{what} could not be handed to the workflow: {error}"
        ));
    }
}
