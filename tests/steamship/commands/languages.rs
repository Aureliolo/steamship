//! `steamship languages`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::{
    CUT_OFF, CUT_OFF_SAID, DEMO_TYPED, failure, faked_with, pushed_game, saved_login, steamship,
    steamship_in, with_demo,
};

const QUIET: [(&str, &str); 1] = [("STEAMSHIP_NO_UPDATE_CHECK", "1")];

#[test]
fn every_locale_is_listed_with_steams_name_for_its_language() {
    let (as_json, listed, told) = steamship(&["languages", "--json"], None, &[]);
    assert_eq!(as_json, Some(0_i32), "{told}");
    let table: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&listed).unwrap();
    assert_eq!(table.len(), 34);
    for (locale, language) in [
        ("pt-BR", "brazilian"),
        ("zh-Hans", "schinese"),
        ("es-419", "latam"),
        ("ko", "koreana"),
    ] {
        assert_eq!(
            table.get(locale).and_then(|named| named.as_str()),
            Some(language)
        );
    }

    let (code, shown, why) = steamship(&["languages"], None, &[]);
    assert_eq!(code, Some(0_i32), "{why}");
    assert!(shown.contains("  pt-BR     brazilian\n"), "{shown}");
}

/// Steam's table as steamcmd printed it for app 480: each row is a language and its keys.
fn steam_with(table: Option<&[(&str, &[&str])]>) -> tempfile::TempDir {
    let mut rows = String::new();
    if let Some(table) = table {
        rows.push_str("\t\t\"supported_languages\"\n\t\t{\n");
        for (language, keys) in table {
            writeln!(rows, "\t\t\t\"{language}\"\n\t\t\t{{").unwrap();
            for key in *keys {
                writeln!(rows, "\t\t\t\t\"{key}\"\t\t\"true\"").unwrap();
            }
            rows.push_str("\t\t\t}\n");
        }
        rows.push_str("\t\t}\n");
    }
    let body = format!(
        "\t\"common\"\n\t{{\n\t\t\"name\"\t\t\"Spacewar\"\n\
         \t\t\"ReleaseState\"\t\t\"released\"\n{rows}\t}}\n"
    );
    let home = faked_with(&format!(
        "#!/bin/sh\n\
         echo 'Logging in using cached credentials.'\n\
         echo \"Logging in user 'build_bot' [U:1:1] to Steam Public...OK\"\n\
         echo 'AppID : 480, change number : 5/5, last change : Tue Sep 29 20:07:48 2026 '\n\
         cat <<'EOF'\n\"480\"\n{{\n{body}}}\nEOF\n\
         echo 'Unloading Steam API...OK'\n"
    ));
    saved_login(home.path());
    home
}

const TABLE: [(&str, &[&str]); 3] = [
    ("english", &["supported", "full_audio", "subtitles"]),
    ("french", &["supported"]),
    ("German", &["supported", "subtitles"]),
];

fn sheet(folder: &Path, text: &str) -> String {
    let path = folder.join("basic_info.json");
    fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn steams_table_is_printed_as_json_by_its_language_name_and_listed_in_words() {
    let home = steam_with(Some(&TABLE));
    let (code, json, told) = steamship(&["languages", "480", "--json"], Some(home.path()), &QUIET);
    assert_eq!(code, Some(0_i32), "{told}");
    let shown: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        shown,
        serde_json::json!({
            "english": {"interface": true, "full_audio": true, "subtitles": true},
            "french": {"interface": true, "full_audio": false, "subtitles": false},
            "german": {"interface": true, "full_audio": false, "subtitles": true},
        })
    );

    let (listed, said, why) = steamship(&["languages", "480"], Some(home.path()), &QUIET);
    assert_eq!(listed, Some(0_i32), "{why}");
    for line in [
        "  english   interface, full audio, subtitles\n",
        "  french    interface\n",
        "  german    interface, subtitles\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
}

#[test]
fn an_app_with_no_table_on_steam_is_refused_naming_when_steam_shows_it() {
    let home = steam_with(None);
    let folder = tempfile::tempdir().unwrap();
    let file = sheet(
        folder.path(),
        r#"{"languages": {"english": {"interface": true}}}"#,
    );
    for args in [
        vec!["languages", "480"],
        vec!["languages", "480", "--json"],
        vec!["languages", "480", "--check", &file],
    ] {
        let (code, stdout, stderr) = steamship(&args, Some(home.path()), &QUIET);
        assert_eq!(code, Some(2_i32), "{args:?}: {stdout}{stderr}");
        assert_eq!(
            failure(&stderr),
            "Steam shows app 480 no supported languages. It leaves the table out while \
             the app is unavailable, before its store page is made, and while Basic Info ticks no \
             language",
            "{args:?}"
        );
    }
}

#[test]
fn app_info_cut_off_fails_the_languages_saying_it_cannot_be_read() {
    let home = faked_with(CUT_OFF);
    saved_login(home.path());
    let (code, stdout, stderr) = steamship(&["languages", "1000"], Some(home.path()), &QUIET);
    assert_eq!(code, Some(1_i32), "{stdout}{stderr}");
    assert_eq!(
        failure(&stderr),
        format!("{CUT_OFF_SAID}. Run the command again")
    );
}

#[test]
fn a_check_names_each_column_that_differs_and_each_language_on_one_side() {
    let home = steam_with(Some(&[
        ("english", &["supported", "full_audio", "subtitles"]),
        ("french", &["supported"]),
        ("thai", &["supported", "subtitles"]),
        ("koreana", &["supported"]),
    ]));
    let folder = tempfile::tempdir().unwrap();
    let file = sheet(
        folder.path(),
        r#"{"languages": {
            "english": {"interface": true, "full_audio": true, "subtitles": false},
            "french": {"interface": true, "full_audio": true},
            "thai": {"subtitles": true},
            "spanish": {"interface": true}}}"#,
    );
    let (code, stdout, stderr) = steamship(
        &["languages", "480", "--check", &file],
        Some(home.path()),
        &QUIET,
    );
    assert_eq!(code, Some(2_i32), "{stdout}{stderr}");
    for line in [
        "english: subtitles is not ticked in the game's table and on Steam",
        "french: full audio is ticked in the game's table and not on Steam",
        "thai: interface is not ticked in the game's table and on Steam",
        "spanish: in the game's table, and not on Steam",
        "koreana: on Steam, and not in the game's table",
    ] {
        assert!(stderr.contains(line), "{line:?} in {stderr}");
    }
    assert!(
        stdout.contains(
            "tick the table in the store page's Basic Info form as basic_info.json gives it"
        ),
        "{stdout}"
    );

    let matching = sheet(
        folder.path(),
        r#"{"languages": {
            "english": {"interface": true, "full_audio": true, "subtitles": true},
            "french": {"interface": true},
            "thai": {"interface": true, "subtitles": true},
            "koreana": {"interface": true}}}"#,
    );
    let (same, said, why) = steamship(
        &["languages", "480", "--check", &matching],
        Some(home.path()),
        &QUIET,
    );
    assert_eq!(same, Some(0_i32), "{why}");
    assert!(
        said.contains("app 480's supported languages match the game's table, 4 languages"),
        "{said}"
    );
}

#[test]
fn a_file_that_is_no_table_is_refused_before_steam_is_asked() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("none.json");
    let empty = sheet(folder.path(), "{}");
    for (file, why) in [
        (empty.as_str(), "holds no \"languages\" object"),
        (missing.to_str().unwrap(), "cannot find the file"),
    ] {
        let (code, stdout, stderr) =
            steamship(&["languages", "480", "--check", file], None, &QUIET);
        assert_eq!(code, Some(2_i32), "{stdout}{stderr}");
        assert!(
            stderr.contains(file) && (stderr.contains(why) || stderr.contains("os error 2")),
            "{stderr}"
        );
    }
}

#[test]
fn a_game_s_check_compares_steam_with_what_text_writes() {
    let (_temp, root) = pushed_game(None);
    let steam = root.join("steam");
    let script = steam.join("app_build.vdf");
    let built = fs::read_to_string(&script)
        .unwrap()
        .replace("1000050", "480");
    fs::write(&script, built).unwrap();
    let home = steam_with(Some(&[
        ("english", &["supported"]),
        ("german", &["supported", "subtitles"]),
    ]));
    let check = ["languages", "--check"];

    let run = || steamship_in(&root, &check, Some(home.path()), &QUIET);
    let (missing, _, absent) = run();
    assert_eq!(missing, Some(2_i32), "{absent}");
    assert!(
        absent.contains(
            "there is no store_english.json beside the build scripts, so the game's table is \
             not known"
        ),
        "{absent}"
    );

    fs::write(
        steam.join("store_english.json"),
        r#"{"subtitles": ["de"], "blocks": []}"#,
    )
    .unwrap();
    let (code, matched, trouble) = run();
    assert_eq!(code, Some(0_i32), "{trouble}");
    assert!(
        matched.contains("match the game's table, 2 languages"),
        "{matched}"
    );

    fs::write(
        steam.join("store_english.json"),
        r#"{"subtitles": ["de"], "full_audio": ["fr"], "blocks": []}"#,
    )
    .unwrap();
    let (refused, _, refusal) = run();
    assert_eq!(refused, Some(2_i32), "{refusal}");
    assert!(
        refusal.contains("\"full_audio\" names french, which the game has no interface in"),
        "{refusal}"
    );

    fs::write(
        steam.join("store_english.json"),
        r#"{"full_audio": ["en"], "blocks": []}"#,
    )
    .unwrap();
    let (drifted, _, drift) = run();
    assert_eq!(drifted, Some(2_i32), "{drift}");
    assert!(
        drift.contains("english: full audio is ticked in the game's table and not on Steam")
            && drift.contains("german: subtitles is not ticked in the game's table and on Steam"),
        "{drift}"
    );
}

#[test]
fn a_demo_s_check_reads_its_own_store_text_or_else_the_full_game_s() {
    let (_temp, root) = pushed_game(None);
    with_demo(&root, "../../export/", DEMO_TYPED);
    let script = root.join("steam").join("demo").join("app_build.vdf");
    let built = fs::read_to_string(&script)
        .unwrap()
        .replace("1000070", "480");
    fs::write(&script, built).unwrap();
    fs::write(
        root.join("steam").join("store_english.json"),
        r#"{"subtitles": ["de"], "blocks": []}"#,
    )
    .unwrap();
    let home = steam_with(Some(&[
        ("english", &["supported"]),
        ("german", &["supported", "subtitles"]),
    ]));

    let (code, matched, trouble) = steamship_in(
        &root,
        &["languages", "--demo", "--check"],
        Some(home.path()),
        &QUIET,
    );
    assert_eq!(code, Some(0_i32), "{trouble}");
    assert!(
        matched.contains("match the game's table, 2 languages"),
        "{matched}"
    );
    assert!(!trouble.contains("no English"), "{trouble}");

    fs::write(
        root.join("steam").join("demo").join("store_english.json"),
        r#"{"blocks": []}"#,
    )
    .unwrap();
    let (own, _, drift) = steamship_in(
        &root,
        &["languages", "--demo", "--check"],
        Some(home.path()),
        &QUIET,
    );
    assert_eq!(own, Some(2_i32), "{drift}");
    assert!(
        drift.contains("german: subtitles is not ticked in the game's table and on Steam"),
        "{drift}"
    );
}
