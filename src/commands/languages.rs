//! `steamship languages`: the locales a catalogue may be named by, and an app's supported-languages table.

use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use steamship::account::Account;
use steamship::cli::{self, FAILED, REFUSED};
use steamship::project::Project;
use steamship::show;
use steamship::supported::{self, Table};
use steamship::{ci, install, po, release, text};

use super::exit::{fail, refusals};
use super::game::{app_named, game_for};
use super::ready::{named, ready, restore, run_as, steamcmd_failed};
use super::released::app_info;
use super::text::{text_catalogued, text_english};

pub(crate) fn languages_in(request: &cli::Languages) -> ExitCode {
    if request.app.is_none() && !request.check && !request.demo {
        return run_languages(request.json);
    }
    match try_languages(request) {
        Ok(code) | Err(code) => code,
    }
}

fn run_languages(json: bool) -> ExitCode {
    let languages = po::languages();
    if json {
        let table: serde_json::Map<String, serde_json::Value> = languages
            .iter()
            .map(|(locale, language)| ((*locale).to_owned(), (*language).into()))
            .collect();
        show::plain(&format!("{}\n", serde_json::Value::Object(table)));
    } else {
        show::title("languages");
        let rows: Vec<(String, String)> = languages
            .iter()
            .map(|(locale, language)| ((*locale).to_owned(), (*language).to_owned()))
            .collect();
        show::fields(&rows);
    }
    ExitCode::SUCCESS
}

fn try_languages(request: &cli::Languages) -> Result<ExitCode, ExitCode> {
    if request.json {
        show::divert();
    }
    show::title("languages");
    let own = request.check && request.file.is_none();
    let (app, game) = game_for(request.app.as_deref(), own, request.demo)?;
    let app_id = app_named(&app)?;
    let wanted = if request.check {
        Some(wanted_table(request.file.as_deref(), game.as_ref())?)
    } else {
        None
    };
    let (packed, account) = run_as(named(request.account.as_deref()))?;
    let shown = asked_languages(&account, app_id, packed.as_ref())?;
    let Some(wanted) = wanted else {
        if request.json {
            show::plain(&format!("{}\n", supported::json(&shown)));
        } else {
            let rows: Vec<(String, String)> = shown
                .iter()
                .map(|(language, row)| {
                    let ticked: Vec<&str> = [
                        (row.interface, "interface"),
                        (row.full_audio, "full audio"),
                        (row.subtitles, "subtitles"),
                    ]
                    .into_iter()
                    .filter_map(|(on, column)| on.then_some(column))
                    .collect();
                    (language.clone(), ticked.join(", "))
                })
                .collect();
            show::fields(&rows);
        }
        return Ok(ExitCode::SUCCESS);
    };
    let drift = supported::differences(&wanted, &shown);
    if drift.is_empty() {
        show::success(
            &format!(
                "app {app_id}'s supported languages match the game's table, {}",
                show::counted(shown.len(), "language")
            ),
            "",
        );
        return Ok(ExitCode::SUCCESS);
    }
    for difference in &drift {
        show::failure(difference, "", None);
    }
    show::aside(&format!(
        "tick the table in the store page's Basic Info form as {} gives it, or change the \
         game's files if the change on Steam was meant",
        text::BASIC_INFO
    ));
    Ok(ExitCode::from(REFUSED))
}

fn wanted_table(file: Option<&Path>, game: Option<&Project>) -> Result<Table, ExitCode> {
    if let Some(path) = file {
        let refused = |why: &dyn Display| fail(&format!("{}: {why}", path.display()), REFUSED);
        let given = fs::read_to_string(path).map_err(|error| refused(&error))?;
        let table = supported::read(&given).map_err(|why| refused(&why))?;
        show::field("file", &path.display().to_string());
        return Ok(table);
    }
    let game = game.ok_or_else(|| fail(&"no game to read the table from", REFUSED))?;
    // A demo's build scripts sit apart from the store text it shares with the full game.
    let full = game.full.as_deref().and_then(Path::parent);
    let folder = match full {
        Some(full) if !game.scripts().join(text::STORE).is_file() => full,
        _ => game.scripts(),
    };
    let english = text_english(game, folder)?;
    let Some(store) = english.store else {
        return Err(fail(
            &format!(
                "there is no {} beside the build scripts, so the game's table is not known",
                text::STORE
            ),
            REFUSED,
        ));
    };
    let catalogued = text_catalogued(game)?;
    text::table(&store, &catalogued).map_err(|wrong| refusals(&wrong))
}

fn asked_languages(
    account: &Account,
    app: u32,
    packed: Option<&ci::Login>,
) -> Result<Table, ExitCode> {
    let (held, home, manifest) = ready()?;
    restore(packed, &home)?;
    let asked = app_info(
        &home,
        account,
        app,
        packed,
        "asking for the supported languages",
    );
    install::verify(&held, &manifest).map_err(|error| steamcmd_failed(&error))?;
    let (console, spinner) = asked?;
    let info = match release::info_from_console(&console, app, "app info") {
        Ok(info) => info,
        Err(why) => {
            spinner.failed("not shown");
            return Err(fail(&why.and_again(), FAILED));
        }
    };
    if let Some(table) = supported::from_info(&info) {
        spinner.done(&show::counted(table.len(), "language"));
        Ok(table)
    } else {
        spinner.failed("no table");
        Err(fail(
            &format!(
                "Steam shows app {app} no supported languages. It leaves the table out while \
                 the app is unavailable, before its store page is made, and while Basic Info ticks no \
                 language"
            ),
            REFUSED,
        ))
    }
}
