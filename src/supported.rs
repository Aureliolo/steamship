//! Steam's supported-languages table: per language, whether the game has an interface, full audio and subtitles.

use std::collections::BTreeMap;

use serde_json::{Map, Value as Json, json};

use crate::vdf::{Block, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Row {
    pub interface: bool,
    pub full_audio: bool,
    pub subtitles: bool,
}

/// By Steam's name for the language, such as `brazilian`.
pub type Table = BTreeMap<String, Row>;

impl Row {
    const fn columns(self) -> [(&'static str, bool); 3] {
        [
            ("interface", self.interface),
            ("full audio", self.full_audio),
            ("subtitles", self.subtitles),
        ]
    }

    const fn ticked(self) -> bool {
        self.interface || self.full_audio || self.subtitles
    }
}

/// The table in an app's `app_info_print`, or None when Steam shows none.
///
/// `supported` is the interface and a key left out is false. A language with nothing ticked is no
/// row, as Steam leaves it out.
#[must_use]
pub fn from_info(info: &Block) -> Option<Table> {
    let block = info.block("common")?.block("supported_languages")?;
    let on = |row: &Block, key: &str| {
        row.text(key)
            .is_some_and(|text| text.eq_ignore_ascii_case("true") || text == "1")
    };
    Some(
        block
            .pairs
            .iter()
            .filter_map(|pair| {
                let Value::Block(row) = &pair.value else {
                    return None;
                };
                let row = Row {
                    interface: on(row, "supported"),
                    full_audio: on(row, "full_audio"),
                    subtitles: on(row, "subtitles"),
                };
                row.ticked().then(|| (pair.key.to_ascii_lowercase(), row))
            })
            .collect(),
    )
}

#[must_use]
pub fn json(table: &Table) -> Json {
    Json::Object(
        table
            .iter()
            .map(|(language, row)| {
                (
                    language.clone(),
                    json!({
                        "interface": row.interface,
                        "full_audio": row.full_audio,
                        "subtitles": row.subtitles,
                    }),
                )
            })
            .collect::<Map<String, Json>>(),
    )
}

/// The `languages` of a `basic_info.json`. A column left out is false.
///
/// # Errors
///
/// When it is not JSON, holds no `languages` object, or a row is not made of the three booleans.
pub fn read(text: &str) -> Result<Table, String> {
    let sheet: Json = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let Some(Json::Object(languages)) = sheet.get("languages") else {
        return Err("holds no \"languages\" object".to_owned());
    };
    let mut table = Table::new();
    for (language, given) in languages {
        let Json::Object(columns) = given else {
            return Err(format!(
                "\"languages\" holds {language}, which is not an object"
            ));
        };
        if let Some(other) = columns
            .keys()
            .find(|key| !matches!(key.as_str(), "interface" | "full_audio" | "subtitles"))
        {
            return Err(format!(
                "{language} holds \"{other}\", which is none of interface, full_audio and subtitles"
            ));
        }
        let column = |key: &str| match columns.get(key) {
            None => Ok(false),
            Some(Json::Bool(on)) => Ok(*on),
            Some(_) => Err(format!("{language}'s \"{key}\" is not true or false")),
        };
        let row = Row {
            interface: column("interface")?,
            full_audio: column("full_audio")?,
            subtitles: column("subtitles")?,
        };
        if row.ticked() {
            *table.entry(language.to_ascii_lowercase()).or_default() = row;
        }
    }
    Ok(table)
}

/// Every language whose row differs, or that is on one side only, named by column.
#[must_use]
pub fn differences(wanted: &Table, shown: &Table) -> Vec<String> {
    let mut found = Vec::new();
    for language in wanted
        .keys()
        .chain(shown.keys().filter(|each| !wanted.contains_key(*each)))
    {
        match (wanted.get(language), shown.get(language)) {
            (Some(game), Some(steam)) => {
                for ((column, ours), (_, theirs)) in game.columns().into_iter().zip(steam.columns())
                {
                    if ours != theirs {
                        let (here, there) = if ours {
                            ("ticked", "not on Steam")
                        } else {
                            ("not ticked", "on Steam")
                        };
                        found.push(format!(
                            "{language}: {column} is {here} in the game's table and {there}"
                        ));
                    }
                }
            }
            (Some(_), None) => {
                found.push(format!("{language}: in the game's table, and not on Steam"));
            }
            (None, _) => {
                found.push(format!("{language}: on Steam, and not in the game's table"));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vdf;

    fn info(languages: &str) -> Block {
        let all = vdf::parse(&format!(
            "\"480\"\n{{\n\t\"common\"\n\t{{\n\t\t\"supported_languages\"\n\t\t{{\n{languages}\t\t}}\n\t}}\n}}\n"
        ))
        .unwrap();
        all.block("480").unwrap().clone()
    }

    fn row(interface: bool, full_audio: bool, subtitles: bool) -> Row {
        Row {
            interface,
            full_audio,
            subtitles,
        }
    }

    #[test]
    fn a_key_steam_leaves_out_is_false_and_keys_read_in_any_case() {
        let shown = from_info(&info(
            "\t\t\t\"English\"\n\t\t\t{\n\t\t\t\t\"supported\"\t\t\"true\"\n\
             \t\t\t\t\"FULL_AUDIO\"\t\t\"true\"\n\t\t\t}\n\
             \t\t\t\"french\"\n\t\t\t{\n\t\t\t\t\"subtitles\"\t\t\"1\"\n\t\t\t}\n\
             \t\t\t\"german\"\n\t\t\t{\n\t\t\t\t\"supported\"\t\t\"false\"\n\t\t\t}\n\
             \t\t\t\"stray\"\t\t\"true\"\n",
        ))
        .unwrap();
        assert_eq!(
            shown,
            Table::from([
                ("english".to_owned(), row(true, true, false)),
                ("french".to_owned(), row(false, false, true)),
            ])
        );
    }

    #[test]
    fn an_app_without_a_table_shows_none() {
        let bare =
            vdf::parse("\"480\"\n{\n\t\"common\"\n\t{\n\t\t\"name\"\t\t\"Spacewar\"\n\t}\n}\n")
                .unwrap();
        assert_eq!(from_info(&bare), None);
        let none = vdf::parse("\"480\"\n{\n\t\"depots\"\n\t{\n\t}\n}\n").unwrap();
        assert_eq!(from_info(&none), None);
    }

    #[test]
    fn a_table_prints_as_json_by_steams_language_name() {
        let table = Table::from([("koreana".to_owned(), row(true, false, true))]);
        assert_eq!(
            json(&table).to_string(),
            r#"{"koreana":{"full_audio":false,"interface":true,"subtitles":true}}"#
        );
    }

    #[test]
    fn a_basic_info_file_gives_its_table_and_drops_unticked_rows() {
        let text = r#"{"x": 1, "languages": {"English": {"interface": true, "subtitles": true},
            "french": {"interface": false}}}"#;
        assert_eq!(
            read(text).unwrap(),
            Table::from([("english".to_owned(), row(true, false, true))])
        );
    }

    #[test]
    fn a_basic_info_file_that_is_no_table_is_refused_saying_why() {
        for (text, why) in [
            ("[", "EOF while parsing"),
            ("{}", "holds no \"languages\" object"),
            (
                r#"{"languages": {"french": true}}"#,
                "\"languages\" holds french, which is not an object",
            ),
            (
                r#"{"languages": {"french": {"audio": true}}}"#,
                "french holds \"audio\", which is none of interface, full_audio and subtitles",
            ),
            (
                r#"{"languages": {"french": {"interface": "yes"}}}"#,
                "french's \"interface\" is not true or false",
            ),
            (
                r#"{"languages": {"french": {"subtitles": 1}}}"#,
                "french's \"subtitles\" is not true or false",
            ),
            (
                r#"{"languages": {"french": {"full_audio": null}}}"#,
                "french's \"full_audio\" is not true or false",
            ),
        ] {
            let said = read(text).unwrap_err();
            assert!(said.contains(why), "{text}: {said}");
        }
    }

    #[test]
    fn each_column_that_differs_and_each_language_on_one_side_is_named() {
        let game = Table::from([
            ("english".to_owned(), row(true, true, false)),
            ("french".to_owned(), row(true, false, true)),
            ("german".to_owned(), row(true, false, false)),
            ("same".to_owned(), row(true, true, true)),
        ]);
        let steam = Table::from([
            ("english".to_owned(), row(true, false, false)),
            ("french".to_owned(), row(false, false, false)),
            ("same".to_owned(), row(true, true, true)),
            ("thai".to_owned(), row(true, false, false)),
        ]);
        assert_eq!(
            differences(&game, &steam),
            [
                "english: full audio is ticked in the game's table and not on Steam",
                "french: interface is ticked in the game's table and not on Steam",
                "french: subtitles is ticked in the game's table and not on Steam",
                "german: in the game's table, and not on Steam",
                "thai: on Steam, and not in the game's table",
            ]
        );
        assert_eq!(
            differences(&steam, &game).first().map(String::as_str),
            Some("english: full audio is not ticked in the game's table and on Steam")
        );
        assert_eq!(differences(&game, &game), Vec::<String>::new());
    }
}
