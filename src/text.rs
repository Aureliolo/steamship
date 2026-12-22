use std::iter;

use serde_json::{Map, Value as Json};

use crate::achievements::{self, Catalogued, Listed};
use crate::editor;
use crate::po;
use crate::presence;
use crate::show;
use crate::supported::{self, Table};
use crate::vdf::{self, Block, Pair, Value};

pub const STORE: &str = "store_english.json";
pub const WORKSHOP: &str = "workshop_english.json";
pub const PRESENCE: &str = "presence_english.json";
pub const PRESENCE_ENGLISH: &str = "rich_presence_english.vdf";
pub const DISCLOSURE: &str = "ai_disclosure.json";
pub const BASIC_INFO: &str = "basic_info.json";
pub const SCREENSHOTS: &str = "screenshots.json";
pub const STORE_FOLDER: &str = "store";
pub const WORKSHOP_FOLDER: &str = "workshop";
pub const NEWS_FOLDER: &str = "news";
pub const NEWS_ENGLISH: &str = "_english.json";
pub const NEWS_WRITTEN: &str = ".csv";

const STORE_CONTEXT: &str = "store page";
const REQUIREMENT: &str = "app[content][sysreqs][";
const ALT_TEXT: &str = "app[assets][extra][";
const RECOMMENDED: &str = "rec";
const WORKSHOP_CONTEXT: &str = "steam workshop";
const PRESENCE_CONTEXT: &str = "rich presence";
const NEWS_CONTEXT: &str = "steam news";
const SHORT_MOST: usize = 300;
const WORKSHOP_DESCRIPTION_MOST: usize = 200;
const NEWS_TITLE_MOST: usize = 80;
const NEWS_SUBTITLE_MOST: usize = 120;
const NEWS_SUMMARY_MOST: usize = 180;

const STORE_NOTE: &str = "On the game's Steam store page. Plain prose, no markup.";
const FIELD_NOTE: &str = "A line of the game's Steam store page outside its description, such \
                          as a system requirement. Plain text, every product and model name kept \
                          as written.";
const DISCLOSURE_NOTE: &str = "The game's statement on its Steam store page of how AI was used \
                               in making it, shown under About This Game. Plain prose, no \
                               markup, and the same plain claim in every language.";
const SCREENSHOT_NOTE: &str = "Alt text for a screenshot on the game's Steam store page, read \
                               aloud by screen readers. Plain prose.";
const IMAGE_NOTE: &str = "Alt text for a picture in the About This Game of the game's Steam \
                          store page, read aloud by screen readers. Plain prose.";
const WORKSHOP_NOTE: &str = "On the game's Steam Workshop page, beside its picture: the title a \
                             short headline, the description one or two lines. Plain prose, no \
                             markup.";
const PRESENCE_NOTE: &str = "What Steam shows the player's friends. Keep every {field}, which \
                             Steam fills with a value, and every {#Token_{field}} whole, which \
                             Steam fills with that token's own line.";
const NEWS_TITLE_NOTE: &str = "The title of a news post about the game on Steam, a short \
                               headline. Plain text.";
const NEWS_SUBTITLE_NOTE: &str = "The subtitle of a news post about the game on Steam, under \
                                  its title. Plain text.";
const NEWS_SUMMARY_NOTE: &str = "The summary of a news post about the game on Steam, shown \
                                 where the post is listed. Plain text.";
const NEWS_NOTE: &str = "A heading, paragraph or list item of a news post about the game on \
                         Steam. Prose, with any [markup] in square brackets kept as it is.";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct English {
    pub store: Option<Store>,
    pub workshop: Option<Workshop>,
    pub presence: Option<Presence>,
    pub news: Vec<Post>,
    pub achievements: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub item: String,
    pub disclosure: String,
    pub blocks: Vec<Part>,
    pub screenshots: Vec<String>,
    pub extras: Vec<String>,
    pub full_audio: Vec<String>,
    pub subtitles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Short(String),
    Heading(String),
    Paragraph(String),
    Item(String),
    Image { name: String, alt: Option<String> },
    Field { name: String, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workshop {
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub name: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub summary: Option<String>,
    pub body: Vec<Part>,
}

impl Post {
    fn headlines(&self) -> Vec<(&'static str, &str, usize)> {
        [
            ("title", Some(&self.title), NEWS_TITLE_MOST),
            ("subtitle", self.subtitle.as_ref(), NEWS_SUBTITLE_MOST),
            ("summary", self.summary.as_ref(), NEWS_SUMMARY_MOST),
        ]
        .into_iter()
        .filter_map(|(name, text, most)| Some((name, text?.as_str(), most)))
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    pub language: String,
    pub platform: String,
    pub tier: String,
    pub field: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    pub tokens: Vec<Token>,
    pub writes_english: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub name: String,
    pub english: String,
    pub context: String,
    pub id: String,
}

/// # Errors
/// When it is not a valid store page.
pub fn store(text: &str) -> Result<Store, String> {
    let page = object(text, "an object holding \"itemid\" and \"blocks\"")?;
    if let Some(other) = page.keys().find(|key| {
        !matches!(
            key.as_str(),
            "itemid"
                | "disclosure"
                | "screenshots"
                | "extras"
                | "blocks"
                | "full_audio"
                | "subtitles"
        )
    }) {
        return Err(format!(
            "\"{other}\" is none of itemid, disclosure, screenshots, extras, blocks, full_audio and \
             subtitles"
        ));
    }
    let item = match page.get("itemid") {
        None | Some(Json::Null) => String::new(),
        Some(Json::String(item)) => item.clone(),
        Some(Json::Number(item)) => item.to_string(),
        Some(_) => return Err("\"itemid\" is neither a number nor a text".to_owned()),
    };
    let disclosure = match page.get("disclosure") {
        None | Some(Json::Null) => String::new(),
        Some(Json::String(disclosure)) => disclosure.clone(),
        Some(_) => return Err("\"disclosure\" is not a text".to_owned()),
    };
    let listed = match page.get("blocks") {
        None => &Vec::new(),
        Some(Json::Array(blocks)) => blocks,
        Some(_) => return Err("\"blocks\" is not a list".to_owned()),
    };
    let mut blocks = Vec::with_capacity(listed.len());
    for (index, given) in listed.iter().enumerate() {
        blocks.push(block(given, index.saturating_add(1))?);
    }
    let extras = texts(page.get("extras"), "extras", "image name")?;
    if let Some(twice) = extras
        .iter()
        .enumerate()
        .find_map(|(index, name)| extras.get(..index)?.contains(name).then_some(name))
    {
        return Err(format!("\"extras\" names {twice} twice"));
    }
    in_steams_order(&blocks, &extras)?;
    Ok(Store {
        item,
        disclosure,
        blocks,
        screenshots: texts(page.get("screenshots"), "screenshots", "alt text")?,
        extras,
        full_audio: locales(page.get("full_audio"), "full_audio")?,
        subtitles: locales(page.get("subtitles"), "subtitles")?,
    })
}

fn locales(given: Option<&Json>, key: &str) -> Result<Vec<String>, String> {
    texts(given, key, "locale")?
        .into_iter()
        .map(|locale| {
            po::steam_language(&locale)
                .map(str::to_owned)
                .ok_or_else(|| {
                    format!(
                        "\"{key}\" names {locale}, a locale steamship does not know. \
                     `steamship languages` lists them"
                    )
                })
        })
        .collect()
}

/// # Errors
/// When a language has full audio or subtitles and no interface.
pub fn table(store: &Store, translations: &[Catalogued]) -> Result<Table, Vec<String>> {
    let mut table = Table::new();
    for language in iter::once("english").chain(translations.iter().map(|each| each.language)) {
        table.entry(language.to_owned()).or_default().interface = true;
    }
    let mut wrong = Vec::new();
    for (key, listed) in [
        ("full_audio", &store.full_audio),
        ("subtitles", &store.subtitles),
    ] {
        for language in listed {
            match table.get_mut(language) {
                Some(row) if key == "full_audio" => row.full_audio = true,
                Some(row) => row.subtitles = true,
                None => wrong.push(format!(
                    "{STORE}: \"{key}\" names {language}, which the game has no interface in. \
                     Add its catalogue, or take it out of \"{key}\""
                )),
            }
        }
    }
    if wrong.is_empty() {
        Ok(table)
    } else {
        Err(wrong)
    }
}

fn block(given: &Json, number: usize) -> Result<Part, String> {
    let field = |name: &str| match given.get(name).and_then(Json::as_str) {
        Some("") => Err(format!("block {number}'s \"{name}\" is empty")),
        Some(text) => Ok(text.to_owned()),
        None => Err(format!("block {number} has no \"{name}\" text")),
    };
    let (part, takes): (Part, &[&str]) = match given.get("kind").and_then(Json::as_str) {
        Some("short") => (Part::Short(field("text")?), &["text"]),
        Some("heading") => (Part::Heading(field("text")?), &["text"]),
        Some("paragraph") => (Part::Paragraph(field("text")?), &["text"]),
        Some("item") => (Part::Item(field("text")?), &["text"]),
        Some("image") => {
            let alt = match given.get("alt") {
                None | Some(Json::Null) => None,
                Some(Json::String(alt)) if alt.is_empty() => {
                    return Err(format!(
                        "block {number}'s \"alt\" is empty. Leave it out of an image with none"
                    ));
                }
                Some(Json::String(alt)) => Some(alt.clone()),
                Some(_) => return Err(format!("block {number}'s \"alt\" is not a text")),
            };
            if given.get("clip").is_some_and(|clip| !clip.is_boolean()) {
                return Err(format!(
                    "block {number}'s \"clip\" is neither true nor false"
                ));
            }
            (
                Part::Image {
                    name: field("image")?,
                    alt,
                },
                &["image", "alt", "clip"],
            )
        }
        Some("field") => (
            Part::Field {
                name: field("field")?,
                text: field("text")?,
            },
            &["field", "text"],
        ),
        Some(kind) => {
            return Err(format!(
                "block {number} is a \"{kind}\", which is none of short, heading, paragraph, \
                 item, image and field"
            ));
        }
        None => return Err(format!("block {number} has no \"kind\"")),
    };
    if let Some(other) = given.as_object().and_then(|holds| {
        holds
            .keys()
            .find(|key| *key != "kind" && !takes.contains(&key.as_str()))
    }) {
        return Err(format!(
            "block {number} holds \"{other}\", which a block of kind {} does not take: it takes {}",
            given.get("kind").and_then(Json::as_str).unwrap_or_default(),
            show::listed(takes, " and ")
        ));
    }
    Ok(part)
}

fn in_steams_order(blocks: &[Part], extras: &[String]) -> Result<(), String> {
    let mut described: Vec<&str> = Vec::new();
    for (index, part) in blocks.iter().enumerate() {
        let Part::Image { name, alt } = part else {
            continue;
        };
        let number = index.saturating_add(1);
        if alt.is_some() {
            if extras.is_empty() {
                return Err(format!(
                    "block {number} gives \"alt\", but \"extras\" does not list the About's \
                     images in the store's order, by which Steam numbers their alt text"
                ));
            }
            if described.contains(&name.as_str()) {
                return Err(format!(
                    "block {number} gives {name} alt text a second time. Give it once"
                ));
            }
            described.push(name);
        }
        if !extras.is_empty() && !extras.contains(name) {
            return Err(format!(
                "block {number} shows {name}, which \"extras\" does not list"
            ));
        }
    }
    Ok(())
}

fn texts(given: Option<&Json>, key: &str, what: &str) -> Result<Vec<String>, String> {
    let listed = match given {
        None | Some(Json::Null) => return Ok(Vec::new()),
        Some(Json::Array(listed)) => listed,
        Some(_) => return Err(format!("\"{key}\" is not a list of texts")),
    };
    let mut texts = Vec::with_capacity(listed.len());
    for (index, text) in listed.iter().enumerate() {
        let number = index.saturating_add(1);
        match text.as_str() {
            Some("") => return Err(format!("\"{key}\" {number}, its {what}, is empty")),
            Some(text) => texts.push(text.to_owned()),
            None => return Err(format!("\"{key}\" {number}, its {what}, is not a text")),
        }
    }
    Ok(texts)
}

/// # Errors
/// When it is not a valid Workshop page.
pub fn workshop(text: &str) -> Result<Workshop, String> {
    let page = object(text, "an object holding \"title\" and \"description\"")?;
    if let Some(other) = page
        .keys()
        .find(|key| !matches!(key.as_str(), "title" | "description"))
    {
        return Err(format!(
            "\"{other}\" is no field of the Workshop page, which has a title and a description"
        ));
    }
    let field = |name: &str| match page.get(name).and_then(Json::as_str) {
        Some("") => Err(format!("\"{name}\" is empty")),
        Some(given) => Ok(given.to_owned()),
        None => Err(format!("there is no \"{name}\" text")),
    };
    Ok(Workshop {
        title: field("title")?,
        description: field("description")?,
    })
}

/// # Errors
/// When it is not a valid news post.
pub fn post(name: &str, text: &str) -> Result<Post, String> {
    let page = object(text, "an object holding \"title\" and \"body\"")?;
    if let Some(other) = page
        .keys()
        .find(|key| !matches!(key.as_str(), "title" | "subtitle" | "summary" | "body"))
    {
        return Err(format!(
            "\"{other}\" is none of title, subtitle, summary and body"
        ));
    }
    let optional = |key: &str| match page.get(key) {
        None => Ok(None),
        Some(Json::String(given)) if !given.is_empty() => Ok(Some(given.clone())),
        Some(_) => Err(format!(
            "\"{key}\" is empty or not a text. Leave it out of a post with none"
        )),
    };
    let Some(title) = optional("title")? else {
        return Err("there is no \"title\" text".to_owned());
    };
    let Some(Json::Array(listed)) = page.get("body") else {
        return Err("there is no \"body\" list".to_owned());
    };
    let mut body = Vec::with_capacity(listed.len());
    for (index, given) in listed.iter().enumerate() {
        let number = index.saturating_add(1);
        let part = block(given, number)?;
        if !matches!(part, Part::Heading(_) | Part::Paragraph(_) | Part::Item(_)) {
            return Err(format!(
                "block {number} is none of heading, paragraph and item, which a post's body takes"
            ));
        }
        body.push(part);
    }
    if body.is_empty() {
        return Err("\"body\" is empty".to_owned());
    }
    let post = Post {
        name: name.to_owned(),
        title,
        subtitle: optional("subtitle")?,
        summary: optional("summary")?,
        body,
    };
    for (key, given, most) in post.headlines() {
        let count = given.chars().count();
        if count > most {
            return Err(format!(
                "\"{key}\" is {count} characters, past the {most} Steam's event editor takes. \
                 Shorten it"
            ));
        }
    }
    Ok(post)
}

/// # Errors
/// When it is not a valid rich presence object.
pub fn presence(text: &str, records: &[Json]) -> Result<Presence, String> {
    let lines = object(text, "an object of tokens and their English")?;
    let mut tokens = Vec::with_capacity(lines.len());
    let mut made = Vec::new();
    for (name, line) in &lines {
        token_named(name)?;
        match line {
            Json::String(english) => {
                presence::fillable(line_of(name, english)?)
                    .map_err(|why| format!("{name}: {why}"))?;
                tokens.push(Token {
                    name: name.clone(),
                    english: english.clone(),
                    context: PRESENCE_CONTEXT.to_owned(),
                    id: braced(english),
                });
            }
            Json::Object(family) => {
                let kind = family
                    .get("records")
                    .and_then(Json::as_str)
                    .filter(|kind| !kind.is_empty() && family.len() == 1 && name.ends_with('_'))
                    .ok_or_else(|| {
                        format!(
                            "{name} is neither a line nor, ending in _, {{\"records\": a record \
                             type}}"
                        )
                    })?;
                made.extend(named_records(records, kind).map(|(id, english)| Token {
                    name: format!("{name}{}", id.split_once(':').map_or(id, |(_, own)| own)),
                    english: english.to_owned(),
                    context: format!("{kind}.name"),
                    id: id.to_owned(),
                }));
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) => {
                return Err(format!("{name} is neither a line nor a type of record"));
            }
        }
    }
    for token in &made {
        if tokens.iter().any(|given| given.name == token.name) {
            return Err(format!(
                "{} is given a line, and a {} record makes it too",
                token.name,
                token.context.trim_end_matches(".name")
            ));
        }
    }
    tokens.extend(made);
    tokens.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(Presence {
        tokens,
        writes_english: true,
    })
}

/// # Errors
/// When it is not a valid rich presence file.
pub fn presence_english(text: &str) -> Result<Presence, String> {
    let read = presence::read(text)?;
    if read.language != "english" {
        return Err(format!("is in {}, not english", read.language));
    }
    for (name, english) in &read.tokens {
        token_named(name)?;
        let _line = line_of(name, english)?;
    }
    Ok(Presence {
        tokens: read
            .tokens
            .into_iter()
            .map(|(name, english)| Token {
                id: braced(&english),
                name,
                english,
                context: PRESENCE_CONTEXT.to_owned(),
            })
            .collect(),
        writes_english: false,
    })
}

fn token_named(name: &str) -> Result<(), String> {
    let Some(word) = name.strip_prefix('#') else {
        return Err(format!("{name} does not start with #"));
    };
    if word.is_empty()
        || !word
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    {
        return Err(format!(
            "{name} is no token Steam can name: after its #, letters, digits and _ only"
        ));
    }
    Ok(())
}

fn line_of<'line>(name: &str, english: &'line str) -> Result<&'line str, String> {
    if english.is_empty() {
        Err(format!("{name} has no English. Give it its line"))
    } else {
        Ok(english)
    }
}

fn named_records<'records>(
    records: &'records [Json],
    kind: &'records str,
) -> impl Iterator<Item = (&'records str, &'records str)> {
    records.iter().filter_map(move |record| {
        if record.get("type").and_then(Json::as_str) != Some(kind) {
            return None;
        }
        let id = record.get("id").and_then(Json::as_str)?;
        let name = record
            .get("name")
            .and_then(Json::as_str)
            .filter(|name| !name.is_empty())?;
        Some((id, name))
    })
}

fn object(text: &str, what: &str) -> Result<Map<String, Json>, String> {
    match serde_json::from_str(text) {
        Ok(Json::Object(object)) => Ok(object),
        Ok(_) => Err(format!("is not {what}")),
        Err(error) => Err(format!("is not JSON: {error}")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub context: String,
    pub english: String,
    pub note: String,
    pub most: Option<usize>,
}

/// # Errors
/// When an English text is past Steam's room.
pub fn entries(english: &English) -> Result<Vec<Entry>, Vec<String>> {
    let mut said: Vec<Entry> = Vec::new();
    let mut add = |context: &str, id: &str, note: &str, most: Option<usize>| {
        if let Some(given) = said
            .iter_mut()
            .find(|entry| entry.context == context && entry.english == id)
        {
            given.most = given.most.into_iter().chain(most).min();
            if !given.note.lines().any(|line| line == note) {
                given.note.push('\n');
                given.note.push_str(note);
            }
        } else {
            said.push(Entry {
                context: context.to_owned(),
                english: id.to_owned(),
                note: note.to_owned(),
                most,
            });
        }
    };
    if let Some(store) = &english.store {
        for part in &store.blocks {
            match part {
                Part::Short(text) => add(STORE_CONTEXT, text, STORE_NOTE, Some(SHORT_MOST)),
                Part::Heading(text) | Part::Paragraph(text) | Part::Item(text) => {
                    add(STORE_CONTEXT, text, STORE_NOTE, None);
                }
                Part::Image { alt: Some(alt), .. } => add(STORE_CONTEXT, alt, IMAGE_NOTE, None),
                Part::Image { alt: None, .. } => {}
                Part::Field { text, .. } => add(STORE_CONTEXT, text, FIELD_NOTE, None),
            }
        }
        if !store.disclosure.is_empty() {
            add(STORE_CONTEXT, &store.disclosure, DISCLOSURE_NOTE, None);
        }
        for alt in &store.screenshots {
            add(STORE_CONTEXT, alt, SCREENSHOT_NOTE, None);
        }
    }
    if let Some(page) = &english.workshop {
        add(WORKSHOP_CONTEXT, &page.title, WORKSHOP_NOTE, None);
        add(
            WORKSHOP_CONTEXT,
            &page.description,
            WORKSHOP_NOTE,
            Some(WORKSHOP_DESCRIPTION_MOST),
        );
    }
    if let Some(told) = &english.presence {
        for token in told
            .tokens
            .iter()
            .filter(|token| token.context == PRESENCE_CONTEXT)
        {
            add(PRESENCE_CONTEXT, &token.id, PRESENCE_NOTE, None);
        }
    }
    for post in &english.news {
        for (name, text, most) in post.headlines() {
            let note = match name {
                "title" => NEWS_TITLE_NOTE,
                "subtitle" => NEWS_SUBTITLE_NOTE,
                _ => NEWS_SUMMARY_NOTE,
            };
            add(NEWS_CONTEXT, text, note, Some(most));
        }
        for part in &post.body {
            if let Part::Heading(text) | Part::Paragraph(text) | Part::Item(text) = part {
                add(NEWS_CONTEXT, text, NEWS_NOTE, None);
            }
        }
    }
    for entry in &english.achievements {
        add(&entry.context, &entry.english, &entry.note, entry.most);
    }
    let mut past: Vec<String> = english
        .store
        .iter()
        .flat_map(|store| store.screenshots.iter().enumerate())
        .flat_map(|(index, alt)| escaped(STORE, "english", index.saturating_add(1), alt))
        .collect();
    past.extend(said.iter().filter_map(|entry| {
        let most = entry.most?;
        let file = if entry.context == WORKSHOP_CONTEXT {
            WORKSHOP
        } else {
            STORE
        };
        past_room(file, "english", &entry.english, most)
    }));
    if !past.is_empty() {
        return Err(past);
    }
    said.sort_by(|one, other| (&one.context, &one.english).cmp(&(&other.context, &other.english)));
    Ok(said)
}

#[must_use]
pub fn achievement_entries(listed: &Listed) -> Vec<Entry> {
    let entry = |english: &str, note: String| Entry {
        context: achievements::CONTEXT.to_owned(),
        english: english.to_owned(),
        note,
        most: None,
    };
    let mut entries = Vec::new();
    for wanted in listed
        .achievements
        .iter()
        .filter(|wanted| wanted.id.is_none())
    {
        let api_name = &wanted.api_name;
        if wanted.name_context.is_none() {
            entries.push(entry(
                &wanted.name,
                format!("The name of the game's Steam achievement {api_name}. Plain text."),
            ));
        }
        if !wanted.description.is_empty() && wanted.description_context.is_none() {
            entries.push(entry(
                &wanted.description,
                format!(
                    "What the player does to earn the game's Steam achievement {api_name}, shown \
                     under its name. Plain text."
                ),
            ));
        }
    }
    for set in listed
        .sets
        .iter()
        .filter(|set| set.id.is_none() && set.name_context.is_none())
    {
        entries.push(entry(
            &set.name,
            format!(
                "The name of set {} of the game's Steam achievements. Plain text.",
                set.setid
            ),
        ));
    }
    entries
}

#[must_use]
pub fn template(entries: &[Entry]) -> String {
    let mut lines = vec![
        "# The Steam text of a game, for its translation template, by steamship: the store page \
         under \"store page\","
            .to_owned(),
        "# the Workshop page under \"steam workshop\", rich presence under \"rich presence\", news"
            .to_owned(),
        "# posts under \"steam news\" and the achievements under \"steam achievements\"."
            .to_owned(),
        "msgid \"\"".to_owned(),
        "msgstr \"\"".to_owned(),
        "\"Content-Type: text/plain; charset=UTF-8\\n\"".to_owned(),
        String::new(),
    ];
    for entry in entries {
        lines.extend(entry.note.lines().map(|line| format!("#. {line}")));
        if let Some(most) = entry.most {
            lines.push(format!("#, max-length:{most}"));
        }
        lines.push(format!("msgctxt {}", quoted(&entry.context)));
        lines.push(format!("msgid {}", quoted(&entry.english)));
        lines.push("msgstr \"\"".to_owned());
        lines.push(String::new());
    }
    lines.join("\n")
}

fn quoted(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

fn past_rooms(files: &[(String, String)], translations: &[Catalogued]) -> Vec<String> {
    files
        .iter()
        .filter_map(|(name, written)| {
            let (folder, file) = name.split_once('/')?;
            let language = file.strip_suffix(".json")?;
            let (field, english, most) = match folder {
                STORE_FOLDER => ("app[content][short_description]", STORE, SHORT_MOST),
                WORKSHOP_FOLDER => ("description", WORKSHOP, WORKSHOP_DESCRIPTION_MOST),
                _ => return None,
            };
            let shown: Json = serde_json::from_str(written).ok()?;
            let from = translations
                .iter()
                .find(|catalogued| catalogued.language == language)
                .map_or(english, |catalogued| &catalogued.file);
            past_room(from, language, shown.get(field)?.as_str()?, most)
        })
        .collect()
}

fn past_room(file: &str, language: &str, text: &str, most: usize) -> Option<String> {
    let count = text.chars().count();
    (count > most).then(|| {
        format!(
            "{file}: {text:?} is {count} characters in {language}, past the {most} Steam shows. \
             Shorten it"
        )
    })
}

fn escaped(file: &str, language: &str, number: usize, alt: &str) -> Vec<String> {
    let mut why = Vec::new();
    let said = format!("{file}: screenshot {number}'s alt text in {language}, {alt:?},");
    if alt.contains('&') {
        why.push(format!(
            "{said} holds \"&\". Steamworks' Edit Accessibility Text panel keeps it as \"&amp;\", \
             and a screen reader reads that out. Write the word for \"and\" in {language} instead"
        ));
    }
    if alt.contains('"') {
        why.push(format!(
            "{said} holds a straight double quote. Steamworks' Edit Accessibility Text panel keeps \
             it as \"&quot;\", and a screen reader reads that out. Use {language}'s own quotation \
             marks instead, such as \u{201c} \u{201d} or \u{ab} \u{bb}"
        ));
    }
    why
}

/// # Errors
/// When a text is untranslated or fuzzy, or a presence file does not read back.
pub fn written(
    english: &English,
    translations: &[Catalogued],
) -> Result<Vec<(String, String)>, Vec<String>> {
    written_leaving(english, translations, false).map(|(files, _)| files)
}

/// # Errors
/// As [`written`], less the texts left in English.
pub fn written_leaving(
    english: &English,
    translations: &[Catalogued],
    in_english: bool,
) -> Result<(Files, Vec<String>), Vec<String>> {
    let mut files = Vec::new();
    let mut gaps = Gaps {
        in_english,
        left: Vec::new(),
        wrong: Vec::new(),
    };
    let table = gaps.table(english, translations);
    let mut languages: Vec<Option<&Catalogued>> = vec![None];
    languages.extend(translations.iter().map(Some));
    let mut disclosed = Vec::new();
    let mut recommended = Vec::new();
    let mut screenshots = Vec::new();
    let mut escapes = Vec::new();
    for each in languages {
        let language = each.map_or("english", |catalogued| catalogued.language);
        let file = each.map_or(STORE, |catalogued| catalogued.file.as_str());
        let mut said = |context: &str, id: &str| gaps.said(each, context, id);
        let mut shown =
            |context: &str, id: &str| said(context, id).unwrap_or_else(|| id.to_owned());
        if let Some(store) = &english.store {
            if !store.disclosure.is_empty() {
                disclosed.push((language, shown(STORE_CONTEXT, &store.disclosure)));
            }
            for (index, alt) in store.screenshots.iter().enumerate() {
                let number = index.saturating_add(1);
                let alt = shown(STORE_CONTEXT, alt);
                escapes.extend(escaped(file, language, number, &alt));
                screenshots.push((format!("{language} {number}"), alt));
            }
            if !store.item.is_empty() {
                let (typed, fields): (Vec<_>, Vec<_>) = store_fields(store, &mut shown)
                    .into_iter()
                    .partition(|(name, _)| {
                        requirement(name).is_some_and(|(_, tier, _)| tier == RECOMMENDED)
                    });
                recommended.extend(
                    typed
                        .into_iter()
                        .map(|(name, text)| (format!("{name}[{language}]"), text)),
                );
                let mut pairs = vec![("itemid", store.item.as_str()), ("language", language)];
                pairs.extend(
                    fields
                        .iter()
                        .map(|(name, text)| (name.as_str(), text.as_str())),
                );
                files.push((
                    format!("{STORE_FOLDER}/{language}.json"),
                    json_object(&pairs),
                ));
            }
        }
        if let Some(page) = &english.workshop {
            let title = shown(WORKSHOP_CONTEXT, &page.title);
            let description = shown(WORKSHOP_CONTEXT, &page.description);
            files.push((
                format!("{WORKSHOP_FOLDER}/{language}.json"),
                json_object(&[
                    ("language", language),
                    ("title", &title),
                    ("description", &description),
                ]),
            ));
        }
        if let Some(told) = &english.presence
            && (each.is_some() || told.writes_english)
        {
            let tokens: Vec<(String, String)> = told
                .tokens
                .iter()
                .map(|token| {
                    let line = match each {
                        None => token.english.clone(),
                        Some(_) => said(&token.context, &token.id)
                            .map_or_else(|| token.english.clone(), |line| steam_fields(&line)),
                    };
                    (token.name.clone(), line)
                })
                .collect();
            let name = format!("rich_presence_{language}.vdf");
            match presence_file(language, tokens) {
                Ok(text) => files.push((name, text)),
                Err(why) => gaps
                    .wrong
                    .push(format!("{name} would not be read back: {why}")),
            }
        }
    }
    sheet(&mut files, DISCLOSURE, &disclosed);
    basic_info(&mut files, &recommended, table.as_ref());
    sheet(&mut files, SCREENSHOTS, &screenshots);
    files.extend(post_files(english, translations, &mut gaps));
    gaps.wrong.extend(escapes);
    gaps.wrong.extend(past_rooms(&files, translations));
    if gaps.wrong.is_empty() {
        files.sort();
        Ok((files, gaps.left))
    } else {
        Err(gaps.wrong)
    }
}

pub type Files = Vec<(String, String)>;

struct Gaps {
    in_english: bool,
    left: Vec<String>,
    wrong: Vec<String>,
}

impl Gaps {
    fn table(&mut self, english: &English, translations: &[Catalogued]) -> Option<Table> {
        let store = english.store.as_ref()?;
        table(store, translations)
            .map_err(|why| self.wrong.extend(why))
            .ok()
    }

    fn shown(&mut self, each: Option<&Catalogued>, context: &str, id: &str) -> String {
        self.said(each, context, id)
            .unwrap_or_else(|| id.to_owned())
    }

    fn said(&mut self, each: Option<&Catalogued>, context: &str, id: &str) -> Option<String> {
        let Some(catalogued) = each else {
            return Some(id.to_owned());
        };
        match translated(catalogued, context, id) {
            Ok(translation) => Some(translation),
            Err(_) if self.in_english => {
                self.left.push(catalogued.file.clone());
                None
            }
            Err(why) => {
                self.wrong.push(why);
                Some(String::new())
            }
        }
    }
}

/// # Errors
/// When a requirement is untranslated or fuzzy.
pub fn requirements(
    store: &Store,
    translations: &[Catalogued],
) -> Result<Vec<Requirement>, Vec<String>> {
    let mut found = Vec::new();
    let mut wrong = Vec::new();
    let mut languages: Vec<Option<&Catalogued>> = vec![None];
    languages.extend(translations.iter().map(Some));
    for each in languages {
        let language = each.map_or("english", |catalogued| catalogued.language);
        for part in &store.blocks {
            let Part::Field { name, text } = part else {
                continue;
            };
            let Some((platform, tier, field)) = requirement(name) else {
                continue;
            };
            let text = match each {
                None => text.clone(),
                Some(catalogued) => match translated(catalogued, STORE_CONTEXT, text) {
                    Ok(translation) => translation,
                    Err(why) => {
                        wrong.push(why);
                        continue;
                    }
                },
            };
            found.push(Requirement {
                language: language.to_owned(),
                platform: platform.to_owned(),
                tier: tier.to_owned(),
                field: field.to_owned(),
                text,
            });
        }
    }
    if wrong.is_empty() {
        Ok(found)
    } else {
        Err(wrong)
    }
}

fn requirement(name: &str) -> Option<(&str, &str, &str)> {
    let inner = name.strip_prefix(REQUIREMENT)?.strip_suffix(']')?;
    let mut parts = inner.splitn(3, "][");
    Some((parts.next()?, parts.next()?, parts.next()?))
}

fn translated(catalogued: &Catalogued, context: &str, id: &str) -> Result<String, String> {
    let file = &catalogued.file;
    match catalogued.catalogue.find(context, id) {
        Some(entry) if entry.fuzzy => Err(format!(
            "{file}: \"{id}\", under msgctxt \"{context}\", is marked fuzzy"
        )),
        Some(entry) if !entry.text.is_empty() => Ok(entry.text.clone()),
        _ => Err(format!(
            "{file} does not translate \"{id}\", under msgctxt \"{context}\""
        )),
    }
}

fn store_fields(
    store: &Store,
    said: &mut impl FnMut(&str, &str) -> String,
) -> Vec<(String, String)> {
    let mut short = String::new();
    let mut about: Vec<String> = Vec::new();
    let mut fields = Vec::new();
    let mut listing = false;
    let described: Vec<(String, String)> = store
        .extras
        .iter()
        .enumerate()
        .map(|(place, listed)| {
            let alt = store.blocks.iter().find_map(|part| {
                if let Part::Image {
                    name,
                    alt: Some(alt),
                } = part
                    && name == listed
                {
                    Some(alt)
                } else {
                    None
                }
            });
            (
                format!("{ALT_TEXT}{place}][alt_text]"),
                alt.map_or_else(String::new, |alt| said(STORE_CONTEXT, alt)),
            )
        })
        .collect();
    for part in &store.blocks {
        let line = match part {
            Part::Short(english) => {
                short = said(STORE_CONTEXT, english);
                continue;
            }
            Part::Field { name, text } => {
                fields.push((name.clone(), said(STORE_CONTEXT, text)));
                continue;
            }
            Part::Heading(english) => format!("[h2]{}[/h2]", said(STORE_CONTEXT, english)),
            Part::Paragraph(english) => format!("[p]{}[/p]", said(STORE_CONTEXT, english)),
            Part::Item(english) => format!("[*]{}", said(STORE_CONTEXT, english)),
            Part::Image { name, .. } => format!("[img]{{STEAM_APP_IMAGE}}/extras/{name}[/img]"),
        };
        if matches!(part, Part::Item(_)) != listing {
            about.push(if listing { "[/list]" } else { "[list]" }.to_owned());
            listing = !listing;
        }
        about.push(line);
    }
    if listing {
        about.push("[/list]".to_owned());
    }
    // The store's editor keeps its text with Windows line ends, and hands it back so.
    let mut out = vec![
        ("app[content][short_description]".to_owned(), short),
        ("app[content][about]".to_owned(), about.join("\r\n")),
    ];
    out.extend(described);
    out.extend(fields);
    out
}

fn post_files(english: &English, translations: &[Catalogued], gaps: &mut Gaps) -> Files {
    let mut files = Vec::new();
    for post in &english.news {
        let headlines = post.headlines();
        let names = headlines.iter().map(|(name, ..)| *name);
        let mut table = editor::row(iter::once("language").chain(names).chain(["body"]));
        for each in iter::once(None).chain(translations.iter().map(Some)) {
            let language = each.map_or("english", |catalogued| catalogued.language);
            let mut fields = vec![language.to_owned()];
            for (_, text, most) in &headlines {
                let said = gaps.shown(each, NEWS_CONTEXT, text);
                if let Some(catalogued) = each {
                    gaps.wrong
                        .extend(past_room(&catalogued.file, language, &said, *most));
                }
                fields.push(said);
            }
            fields.push(post_body(&post.body, |text| {
                gaps.shown(each, NEWS_CONTEXT, text)
            }));
            table.push_str(&editor::row(fields.iter().map(String::as_str)));
        }
        files.push((format!("{NEWS_FOLDER}/{}{NEWS_WRITTEN}", post.name), table));
    }
    files
}

fn post_body(parts: &[Part], mut shown: impl FnMut(&str) -> String) -> String {
    let mut body = String::new();
    let mut listing = false;
    for part in parts {
        let (open, english, close) = match part {
            Part::Heading(english) => ("[h2]", english, "[/h2]"),
            Part::Paragraph(english) => ("[p]", english, "[/p]"),
            Part::Item(english) => ("[*][p]", english, "[/p][/*]"),
            Part::Short(_) | Part::Image { .. } | Part::Field { .. } => continue,
        };
        let item = matches!(part, Part::Item(_));
        if item != listing {
            body.push_str(if item { "[list]" } else { "[/list]" });
            listing = item;
        }
        body.push_str(open);
        body.push_str(&shown(english));
        body.push_str(close);
    }
    if listing {
        body.push_str("[/list]");
    }
    body
}

fn presence_file(language: &str, tokens: Vec<(String, String)>) -> Result<String, String> {
    let text = |key: &str, value: String| Pair {
        key: key.to_owned(),
        value: Value::Text(value),
    };
    let block = |key: &str, pairs: Vec<Pair>| Pair {
        key: key.to_owned(),
        value: Value::Block(Block { pairs }),
    };
    let lang = block(
        "lang",
        vec![
            text("Language", language.to_owned()),
            block(
                "Tokens",
                tokens
                    .into_iter()
                    .map(|(token, line)| text(&token, line))
                    .collect(),
            ),
        ],
    );
    let written = vdf::write(&Block { pairs: vec![lang] }).map_err(|error| error.to_string())?;
    presence::read(&written).map(|_| written)
}

fn sheet(files: &mut Vec<(String, String)>, name: &str, pairs: &[(impl AsRef<str>, String)]) {
    if pairs.is_empty() {
        return;
    }
    let pairs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(key, text)| (key.as_ref(), text.as_str()))
        .collect();
    files.push((name.to_owned(), json_object(&pairs)));
}

fn basic_info(
    files: &mut Vec<(String, String)>,
    recommended: &[(String, String)],
    table: Option<&Table>,
) {
    let quoted = |text: &str| Json::String(text.to_owned()).to_string();
    let mut lines: Vec<String> = recommended
        .iter()
        .map(|(name, text)| format!("  {}: {}", quoted(name), quoted(text)))
        .collect();
    if let Some(table) = table {
        let pretty = format!("{:#}", supported::json(table));
        lines.push(format!("  \"languages\": {}", pretty.replace('\n', "\n  ")));
    }
    if !lines.is_empty() {
        files.push((
            BASIC_INFO.to_owned(),
            format!("{{\n{}\n}}\n", lines.join(",\n")),
        ));
    }
}

fn json_object(pairs: &[(&str, &str)]) -> String {
    let quoted = |text: &str| Json::String(text.to_owned()).to_string();
    let lines: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("  {}: {}", quoted(key), quoted(value)))
        .collect();
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

fn braced(line: &str) -> String {
    rewrapped(line, '%', '%', '{', '}')
}

fn steam_fields(line: &str) -> String {
    rewrapped(line, '{', '}', '%', '%')
}

fn rewrapped(line: &str, open: char, close: char, into: char, out: char) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(open) {
        let (before, from) = rest.split_at(start);
        result.push_str(before);
        let after = from.get(open.len_utf8()..).unwrap_or_default();
        let word = after
            .find(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_'))
            .map_or(after, |end| after.get(..end).unwrap_or_default());
        let tail = after.get(word.len()..).unwrap_or_default();
        if !word.is_empty() && tail.starts_with(close) {
            result.push(into);
            result.push_str(word);
            result.push(out);
            rest = tail.get(close.len_utf8()..).unwrap_or_default();
        } else {
            result.push(open);
            rest = after;
        }
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supported::Row;

    const STORE_PAGE: &str = r#"{
  "itemid": 1000090,
  "disclosure": "Made with AI assistance for coding.",
  "blocks": [
    { "kind": "short", "text": "A duel of melodies." },
    { "kind": "paragraph", "text": "Lay a note." },
    { "kind": "heading", "text": "Score the figure" },
    { "kind": "image", "image": "about_score" },
    { "kind": "item", "text": "Strings" },
    { "kind": "item", "text": "Bells" },
    { "kind": "field", "field": "app[content][legal]", "text": "All rights reserved." },
    { "kind": "paragraph", "text": "Then the next." }
  ]
}"#;

    const GERMAN: &str = r#"msgid ""
msgstr "Language: de\n"

msgctxt "store page"
msgid "A duel of melodies."
msgstr "Das Duell der Melodien."

msgctxt "store page"
msgid "Lay a note."
msgstr "Leg eine Note."

msgctxt "store page"
msgid "Score the figure"
msgstr "Werte die Figur"

msgctxt "store page"
msgid "Strings"
msgstr "Saiten"

msgctxt "store page"
msgid "Bells"
msgstr "Glocken"

msgctxt "store page"
msgid "All rights reserved."
msgstr "Rechte vorbehalten."

msgctxt "store page"
msgid "Then the next."
msgstr "Dann die letzte."

msgctxt "store page"
msgid "The board, set for a duel."
msgstr "Das Brett, bereit zum Duell."

msgctxt "store page"
msgid "A duel at dusk."
msgstr "Das Duell am Abend."

msgctxt "store page"
msgid "The bells ring."
msgstr "Die Glocken klingen."

msgctxt "store page"
msgid "Made with AI assistance for coding."
msgstr "Mit KI-Hilfe beim Programmieren gemacht."

msgctxt "steam workshop"
msgid "Mods for your mill"
msgstr "Mods in deinem Kessel"

msgctxt "steam workshop"
msgid "Made by other players."
msgstr "Von anderen Spielern gemacht."

msgctxt "rich presence"
msgid "Choosing a bishop"
msgstr "Sucht einen Magier aus"

msgctxt "rich presence"
msgid "{#Bishop_{bishop}}, duelling"
msgstr "{#Bishop_{bishop}}, im Duell"

msgctxt "rich presence"
msgid "A bishop"
msgstr "Der Magier"

msgctxt "bishop.name"
msgid "base:alder"
msgstr "Die Erlenhexe"
"#;

    fn german(text: &str) -> Catalogued {
        Catalogued {
            file: "de.po".to_owned(),
            language: "german",
            catalogue: po::read(text).unwrap(),
        }
    }

    fn file<'files>(files: &'files [(String, String)], name: &str) -> &'files str {
        &files.iter().find(|(written, _)| written == name).unwrap().1
    }

    fn records() -> Vec<Json> {
        serde_json::from_str(
            r#"[
                {"type": "bishop", "id": "base:alder", "name": "The Alder Witch"},
                {"type": "bishop", "id": "base:nameless"},
                {"type": "bishop", "id": "base:blank", "name": ""},
                {"type": "bishop", "name": "No ID"},
                {"type": "note", "id": "base:c", "name": "C"}
            ]"#,
        )
        .unwrap()
    }

    const PRESENCE_SOURCE: &str = r##"{
  "#Status_Race": "{#Bishop_%bishop%}, duelling",
  "#Status_Brooding": "Choosing a bishop",
  "#Bishop_other": "A bishop",
  "#Bishop_": {"records": "bishop"}
}"##;

    #[test]
    fn the_store_page_is_written_as_steamworks_uploads_it_in_every_language() {
        let english = English {
            store: Some(store(STORE_PAGE).unwrap()),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        assert_eq!(
            files
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            [
                "ai_disclosure.json",
                "basic_info.json",
                "store/english.json",
                "store/german.json"
            ]
        );
        assert_eq!(
            file(&files, "store/german.json"),
            "{\n  \"itemid\": \"1000090\",\n  \"language\": \"german\",\n  \
             \"app[content][short_description]\": \"Das Duell der Melodien.\",\n  \
             \"app[content][about]\": \"[p]Leg eine Note.[/p]\\r\\n[h2]Werte die Figur[/h2]\\r\\n\
             [img]{STEAM_APP_IMAGE}/extras/about_score[/img]\\r\\n[list]\\r\\n[*]Saiten\\r\\n\
             [*]Glocken\\r\\n[/list]\\r\\n[p]Dann die letzte.[/p]\",\n  \
             \"app[content][legal]\": \"Rechte vorbehalten.\"\n}\n"
        );
        assert!(
            file(&files, "store/english.json").contains("\"[p]Lay a note.[/p]\\r\\n"),
            "{files:?}"
        );
        assert_eq!(
            file(&files, "ai_disclosure.json"),
            "{\n  \"english\": \"Made with AI assistance for coding.\",\n  \
             \"german\": \"Mit KI-Hilfe beim Programmieren gemacht.\"\n}\n"
        );
    }

    #[test]
    fn recommended_requirements_leave_the_upload_for_the_basic_info_sheet_and_minimum_ones_stay() {
        let page = STORE_PAGE.replace(
            r#"{ "kind": "paragraph", "text": "Then the next." }"#,
            r#"{ "kind": "field", "field": "app[content][sysreqs][linux][min][osversion]",
                 "text": "Strings" },
               { "kind": "field", "field": "app[content][sysreqs][linux][rec][graphics]",
                 "text": "Bells" }"#,
        );
        let store = store(&page).unwrap();
        let english = English {
            store: Some(store.clone()),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        let upload = file(&files, "store/german.json");
        assert!(
            upload.contains("\"app[content][sysreqs][linux][min][osversion]\": \"Saiten\"")
                && !upload.contains("[rec]"),
            "{upload}"
        );
        assert_eq!(
            file(&files, BASIC_INFO),
            "{\n  \"app[content][sysreqs][linux][rec][graphics][english]\": \"Bells\",\n  \
             \"app[content][sysreqs][linux][rec][graphics][german]\": \"Glocken\",\n  \
             \"languages\": {\n    \"english\": {\n      \"full_audio\": false,\n      \
             \"interface\": true,\n      \"subtitles\": false\n    },\n    \"german\": {\n      \
             \"full_audio\": false,\n      \"interface\": true,\n      \"subtitles\": false\n    }\n  \
             }\n}\n"
        );
        let found = requirements(&store, &[german(GERMAN)]).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|each| {
                    format!(
                        "{} {} {} {} {}",
                        each.language, each.platform, each.tier, each.field, each.text
                    )
                })
                .collect::<Vec<_>>(),
            [
                "english linux min osversion Strings",
                "english linux rec graphics Bells",
                "german linux min osversion Saiten",
                "german linux rec graphics Glocken"
            ]
        );
        assert_eq!(
            requirements(&store, &[german(&GERMAN.replace("Glocken", ""))]),
            Err(vec![
                "de.po does not translate \"Bells\", under msgctxt \"store page\"".to_owned()
            ])
        );
    }

    #[test]
    fn an_about_image_s_alt_text_goes_up_under_its_place_in_the_store_s_list_not_the_about_s() {
        let page = STORE_PAGE
            .replace(
                r#"{ "kind": "item", "text": "Strings" },"#,
                r#"{ "kind": "image", "image": "about_board", "alt": "The board, set for a duel." },
               { "kind": "item", "text": "Strings" },"#,
            )
            .replacen(
                '{',
                r#"{ "extras": ["about_board", "about_unused", "about_score"],"#,
                1,
            );
        let english = English {
            store: Some(store(&page).unwrap()),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        let upload = file(&files, "store/german.json");
        assert!(
            upload.contains(
                "[/img]\\r\\n[list]\\r\\n[*]Saiten\\r\\n[*]Glocken\\r\\n[/list]\\r\\n\
                 [p]Dann die letzte.[/p]\",\n  \
                 \"app[assets][extra][0][alt_text]\": \"Das Brett, bereit zum Duell.\",\n  \
                 \"app[assets][extra][1][alt_text]\": \"\",\n  \
                 \"app[assets][extra][2][alt_text]\": \"\",\n  \
                 \"app[content][legal]\""
            ),
            "{upload}"
        );
        assert!(
            upload.contains(
                "extras/about_score[/img]\\r\\n[img]{STEAM_APP_IMAGE}/extras/about_board[/img]"
            ),
            "the About shows the board second, the store lists it first: {upload}"
        );
        assert!(
            file(&files, "store/english.json")
                .contains("\"app[assets][extra][0][alt_text]\": \"The board, set for a duel.\""),
            "{files:?}"
        );
        assert_eq!(
            written(
                &english,
                &[german(&GERMAN.replace("Das Brett, bereit zum Duell.", ""))]
            ),
            Err(vec![
                "de.po does not translate \"The board, set for a duel.\", under msgctxt \
                 \"store page\""
                    .to_owned()
            ])
        );
    }

    #[test]
    fn an_about_image_marked_as_a_clip_or_not_writes_what_an_unmarked_one_does() {
        let marked = |clip: &str| {
            STORE_PAGE.replace(
                r#""image": "about_score""#,
                &format!(r#""image": "about_score", "clip": {clip}"#),
            )
        };
        assert_ne!(marked("true"), STORE_PAGE, "the page marks its image");
        let unmarked = written(
            &English {
                store: Some(store(STORE_PAGE).unwrap()),
                ..English::default()
            },
            &[german(GERMAN)],
        );
        for clip in ["true", "false"] {
            let english = English {
                store: Some(store(&marked(clip)).unwrap()),
                ..English::default()
            };
            assert_eq!(
                written(&english, &[german(GERMAN)]),
                unmarked,
                "clip {clip}"
            );
        }
    }

    #[test]
    fn screenshots_alt_text_is_written_to_a_sheet_of_its_own_in_every_language() {
        let page = STORE_PAGE.replacen(
            '{',
            r#"{ "screenshots": ["A duel at dusk.", "The bells ring."],"#,
            1,
        );
        let english = English {
            store: Some(store(&page).unwrap()),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        assert_eq!(
            file(&files, SCREENSHOTS),
            "{\n  \"english 1\": \"A duel at dusk.\",\n  \"english 2\": \"The bells ring.\",\n  \
             \"german 1\": \"Das Duell am Abend.\",\n  \"german 2\": \"Die Glocken klingen.\"\n}\n"
        );
        assert!(
            !file(&files, "store/german.json").contains("Abend"),
            "{files:?}"
        );
    }

    #[test]
    fn a_screenshots_alt_text_holding_what_steamworks_escapes_is_refused_in_any_language() {
        let page = STORE_PAGE.replacen(
            '{',
            r#"{ "screenshots": ["A duel at dusk.", "The bells ring."],"#,
            1,
        );
        let english = English {
            store: Some(store(&page).unwrap()),
            ..English::default()
        };
        let translated = GERMAN.replace("Die Glocken klingen.", "Glocken & \\\"Abend\\\"");
        let said = "de.po: screenshot 2's alt text in german, \"Glocken & \\\"Abend\\\"\",";
        assert_eq!(
            written(&english, &[german(&translated)]),
            Err(vec![
                format!(
                    "{said} holds \"&\". Steamworks' Edit Accessibility Text panel keeps it as \
                     \"&amp;\", and a screen reader reads that out. Write the word for \"and\" in \
                     german instead"
                ),
                format!(
                    "{said} holds a straight double quote. Steamworks' Edit Accessibility Text \
                     panel keeps it as \"&quot;\", and a screen reader reads that out. Use german's \
                     own quotation marks instead, such as \u{201c} \u{201d} or \u{ab} \u{bb}"
                ),
            ])
        );

        let in_english = STORE_PAGE.replacen('{', r#"{ "screenshots": ["Duel & dusk."],"#, 1);
        let written_in_english = English {
            store: Some(store(&in_english).unwrap()),
            ..English::default()
        };
        let refused = format!(
            "{STORE}: screenshot 1's alt text in english, \"Duel & dusk.\", holds \"&\". \
             Steamworks' Edit Accessibility Text panel keeps it as \"&amp;\", and a screen reader \
             reads that out. Write the word for \"and\" in english instead"
        );
        assert_eq!(
            written(&written_in_english, &[]),
            Err(vec![refused.clone()])
        );
        assert_eq!(entries(&written_in_english), Err(vec![refused]));
    }

    #[test]
    fn only_a_field_named_as_a_system_requirement_with_a_platform_tier_and_part_is_one() {
        assert_eq!(
            requirement("app[content][sysreqs][mac][rec][memory][amount]"),
            Some(("mac", "rec", "memory][amount"))
        );
        for other in [
            "app[content][legal]",
            "app[content][sysreqs][windows][min]",
            "app[content][sysreqs][windows][min][osversion",
            "sysreqs[windows][min][osversion]",
        ] {
            assert_eq!(requirement(other), None, "{other}");
        }
    }

    #[test]
    fn a_store_page_naming_no_item_writes_no_upload_but_its_disclosure() {
        let page = STORE_PAGE.replace("\"itemid\": 1000090,", "");
        let english = English {
            store: Some(store(&page).unwrap()),
            ..English::default()
        };
        let files = written(&english, &[]).unwrap();
        assert_eq!(
            files
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["ai_disclosure.json", "basic_info.json"]
        );
        let without = STORE_PAGE.replace(
            "  \"disclosure\": \"Made with AI assistance for coding.\",\n",
            "",
        );
        assert_eq!(store(&without).unwrap().disclosure, "");
        assert_eq!(store("{\"itemid\": \"12\"}").unwrap().item, "12");
    }

    #[test]
    fn the_languages_table_ticks_the_interface_audio_and_subtitles_the_game_names() {
        let page = STORE_PAGE.replacen(
            '{',
            r#"{ "full_audio": ["en", "pt_br"], "subtitles": ["de", "EN"],"#,
            1,
        );
        let english = English {
            store: Some(store(&page).unwrap()),
            ..English::default()
        };
        assert_eq!(
            table(english.store.as_ref().unwrap(), &[german(GERMAN)]),
            Err(vec![
                "store_english.json: \"full_audio\" names brazilian, which the game has no \
                 interface in. Add its catalogue, or take it out of \"full_audio\""
                    .to_owned()
            ])
        );
        assert_eq!(
            written(&english, &[german(GERMAN)]).map(|_| ()),
            Err(vec![
                "store_english.json: \"full_audio\" names brazilian, which the game has no \
                 interface in. Add its catalogue, or take it out of \"full_audio\""
                    .to_owned()
            ])
        );
        let page = page.replace("\"pt_br\"", "\"DE\"");
        let store = store(&page).unwrap();
        let shown = table(&store, &[german(GERMAN)]).unwrap();
        assert_eq!(
            shown.get("english"),
            Some(&Row {
                interface: true,
                full_audio: true,
                subtitles: true
            })
        );
        assert_eq!(
            shown.get("german"),
            Some(&Row {
                interface: true,
                full_audio: true,
                subtitles: true
            })
        );
        let ticked = English {
            store: Some(store),
            ..English::default()
        };
        let files = written(&ticked, &[german(GERMAN)]).unwrap();
        assert!(
            file(&files, BASIC_INFO).contains(
                "\"german\": {\n      \"full_audio\": true,\n      \"interface\": true,\n      \
                 \"subtitles\": true\n    }"
            ),
            "{files:?}"
        );
    }

    #[test]
    fn a_full_audio_or_subtitles_list_steam_cannot_take_is_refused_naming_its_key() {
        for (page, why) in [
            (
                "{\"full_audio\": \"en\"}",
                "\"full_audio\" is not a list of texts",
            ),
            (
                "{\"subtitles\": [\"de\", 1]}",
                "\"subtitles\" 2, its locale, is not a text",
            ),
            (
                "{\"full_audio\": [\"\"]}",
                "\"full_audio\" 1, its locale, is empty",
            ),
            (
                "{\"full_audio\": [\"xx\"]}",
                "\"full_audio\" names xx, a locale steamship does not know. \
                 `steamship languages` lists them",
            ),
            (
                "{\"subtitles\": [\"en\", \"klingon\"]}",
                "\"subtitles\" names klingon, a locale steamship does not know. \
                 `steamship languages` lists them",
            ),
            (
                "{\"extras\": [\"a\"], \"blocks\": [\
                 {\"kind\": \"image\", \"image\": \"a\", \"alt\": \"A.\"}, \
                 {\"kind\": \"image\", \"image\": \"a\", \"alt\": \"B.\"}]}",
                "block 2 gives a alt text a second time. Give it once",
            ),
            (
                "{\"itemid\": 1, \"title\": \"A\"}",
                "\"title\" is none of itemid, disclosure, screenshots, extras, blocks, full_audio and \
                 subtitles",
            ),
            (
                "{\"blocks\": [{\"kind\": \"short\", \"text\": \"A.\", \"alt\": \"B.\"}]}",
                "block 1 holds \"alt\", which a block of kind short does not take: it takes text",
            ),
            (
                "{\"blocks\": [{\"kind\": \"image\", \"image\": \"a\", \"width\": 1}]}",
                "block 1 holds \"width\", which a block of kind image does not take: it takes \
                 image, alt and clip",
            ),
            (
                "{\"screenshots\": \"A.\"}",
                "\"screenshots\" is not a list of texts",
            ),
            (
                "{\"screenshots\": [\"A.\", \"\"]}",
                "\"screenshots\" 2, its alt text, is empty",
            ),
            (
                "{\"extras\": [null]}",
                "\"extras\" 1, its image name, is not a text",
            ),
        ] {
            assert_eq!(store(page), Err(why.to_owned()), "{page}");
        }
    }

    #[test]
    fn a_store_page_steam_cannot_take_is_refused_naming_what_is_wrong() {
        for (page, why) in [
            ("[]", "is not an object holding \"itemid\" and \"blocks\""),
            (
                "{\"itemid\": true}",
                "\"itemid\" is neither a number nor a text",
            ),
            ("{\"disclosure\": 1}", "\"disclosure\" is not a text"),
            ("{\"blocks\": {}}", "\"blocks\" is not a list"),
            ("{\"blocks\": [{}]}", "block 1 has no \"kind\""),
            (
                "{\"blocks\": [{\"kind\": \"short\", \"text\": \"A\"}, {\"kind\": \"quote\"}]}",
                "block 2 is a \"quote\", which is none of short, heading, paragraph, item, \
                 image and field",
            ),
            (
                "{\"blocks\": [{\"kind\": \"image\", \"file\": \"a.png\"}]}",
                "block 1 has no \"image\" text",
            ),
            (
                "{\"blocks\": [{\"kind\": \"field\", \"text\": \"a\"}]}",
                "block 1 has no \"field\" text",
            ),
            (
                "{\"blocks\": [{\"kind\": \"image\", \"image\": \"a\", \"alt\": \"\"}]}",
                "block 1's \"alt\" is empty. Leave it out of an image with none",
            ),
            (
                "{\"blocks\": [{\"kind\": \"image\", \"image\": \"a\", \"alt\": 1}]}",
                "block 1's \"alt\" is not a text",
            ),
            (
                "{\"blocks\": [{\"kind\": \"short\", \"text\": \"S.\"}, \
                 {\"kind\": \"image\", \"image\": \"a\", \"alt\": \"A.\"}]}",
                "block 2 gives \"alt\", but \"extras\" does not list the About's images in the \
                 store's order, by which Steam numbers their alt text",
            ),
            (
                "{\"extras\": [\"a\"], \"blocks\": [\
                 {\"kind\": \"image\", \"image\": \"a\", \"alt\": \"A.\"}, \
                 {\"kind\": \"image\", \"image\": \"b\"}]}",
                "block 2 shows b, which \"extras\" does not list",
            ),
            ("{\"extras\": [\"a\", \"a\"]}", "\"extras\" names a twice"),
        ] {
            assert_eq!(store(page), Err(why.to_owned()), "{page}");
        }
        assert!(store("{").unwrap_err().starts_with("is not JSON: "));
        assert!(
            store(
                "{\"extras\": [\"a\"], \"blocks\": [\
                 {\"kind\": \"image\", \"image\": \"a\", \"alt\": \"A.\"}, \
                 {\"kind\": \"image\", \"image\": \"a\"}]}"
            )
            .is_ok(),
            "an image shown twice, its alt text given once"
        );
    }

    #[test]
    fn only_an_image_block_takes_a_clip_and_only_as_true_or_false() {
        for (page, why) in [
            (
                "{\"blocks\": [{\"kind\": \"image\", \"image\": \"a\", \"clip\": \"yes\"}]}",
                "block 1's \"clip\" is neither true nor false",
            ),
            (
                "{\"blocks\": [{\"kind\": \"image\", \"image\": \"a\", \"clip\": null}]}",
                "block 1's \"clip\" is neither true nor false",
            ),
            (
                "{\"blocks\": [{\"kind\": \"short\", \"text\": \"A.\", \"clip\": true}]}",
                "block 1 holds \"clip\", which a block of kind short does not take: it takes text",
            ),
            (
                "{\"blocks\": [{\"kind\": \"field\", \"field\": \"a\", \"text\": \"A.\", \
                 \"clip\": true}]}",
                "block 1 holds \"clip\", which a block of kind field does not take: it takes \
                 field and text",
            ),
        ] {
            assert_eq!(store(page), Err(why.to_owned()), "{page}");
        }
    }

    #[test]
    fn the_workshop_page_is_written_in_every_language() {
        let english = English {
            workshop: Some(
                workshop(
                    r#"{"title": "Mods for your mill", "description": "Made by other players."}"#,
                )
                .unwrap(),
            ),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        assert_eq!(
            file(&files, "workshop/german.json"),
            "{\n  \"language\": \"german\",\n  \"title\": \"Mods in deinem Kessel\",\n  \
             \"description\": \"Von anderen Spielern gemacht.\"\n}\n"
        );
        assert!(file(&files, "workshop/english.json").contains("\"Mods for your mill\""));
        assert_eq!(
            workshop(r#"{"title": "a", "description": "b", "tags": "c"}"#),
            Err(
                "\"tags\" is no field of the Workshop page, which has a title and a description"
                    .to_owned()
            )
        );
        assert_eq!(
            workshop(r#"{"title": "a"}"#),
            Err("there is no \"description\" text".to_owned())
        );
    }

    #[test]
    fn rich_presence_is_written_with_steam_s_fields_and_a_token_for_each_named_record() {
        let english = English {
            presence: Some(presence(PRESENCE_SOURCE, &records()).unwrap()),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        assert_eq!(
            file(&files, "rich_presence_german.vdf"),
            "\"lang\"\n{\n\t\"Language\"\t\t\"german\"\n\t\"Tokens\"\n\t{\n\
             \t\t\"#Bishop_alder\"\t\t\"Die Erlenhexe\"\n\
             \t\t\"#Bishop_other\"\t\t\"Der Magier\"\n\
             \t\t\"#Status_Brooding\"\t\t\"Sucht einen Magier aus\"\n\
             \t\t\"#Status_Race\"\t\t\"{#Bishop_%bishop%}, im Duell\"\n\t}\n}\n"
        );
        assert!(
            file(&files, "rich_presence_english.vdf")
                .contains("\t\t\"#Bishop_alder\"\t\t\"The Alder Witch\"\n"),
            "{files:?}"
        );
    }

    #[test]
    fn zero_width_spaces_in_a_catalogue_reach_no_file() {
        let english = English {
            store: Some(
                store(r#"{"itemid": 1000090, "blocks": [{"kind": "short", "text": "A mill."}]}"#)
                    .unwrap(),
            ),
            workshop: Some(Workshop {
                title: "Harbours".to_owned(),
                description: "Made by players.".to_owned(),
            }),
            presence: Some(presence(PRESENCE_SOURCE, &records()).unwrap()),
            news: Vec::new(),
            achievements: Vec::new(),
        };
        let strings = format!(
            "{GERMAN}msgctxt \"store page\"\nmsgid \"A mill.\"\nmsgstr \"Eine M\u{fc}hle.\"\n\n\
             msgctxt \"steam workshop\"\nmsgid \"Harbours\"\nmsgstr \"H\u{e4}fen\"\n\n\
             msgctxt \"steam workshop\"\nmsgid \"Made by players.\"\nmsgstr \"Gemacht.\"\n"
        );
        let hinted = strings
            .replace("msgstr \"", "msgstr \"\u{200b}")
            .replace("msgstr \"\u{200b}\"", "msgstr \"\"");
        let plain = written(&english, &[german(&strings)]).unwrap();
        let files = written(&english, &[german(&hinted)]).unwrap();
        assert_eq!(files, plain);
        assert!(files.len() >= 4, "{files:?}");
        assert!(files.iter().all(|(_, text)| !text.contains('\u{200b}')));
    }

    #[test]
    fn a_translation_that_breaks_a_field_is_refused_naming_its_file() {
        let english = English {
            presence: Some(presence(PRESENCE_SOURCE, &records()).unwrap()),
            ..English::default()
        };
        let broken = GERMAN.replace(
            "msgstr \"{#Bishop_{bishop}}, im Duell\"",
            "msgstr \"{#Bishop_{bishop}, im Duell\"",
        );
        assert_eq!(
            written(&english, &[german(&broken)]),
            Err(vec![
                "rich_presence_german.vdf would not be read back: #Status_Race: \
                 \"{#Bishop_%bishop%, im Duell\" holds a reference Steam cannot fill. Write \
                 {#Token} or {#Token_%field%}"
                    .to_owned()
            ])
        );
    }

    #[test]
    fn rich_presence_kept_by_hand_in_english_is_translated_and_left_as_it_is() {
        let english = English {
            presence: Some(
                presence_english(
                    "\"lang\"\n{\n\t\"Language\"\t\"english\"\n\t\"Tokens\"\n\t{\n\
                     \t\t\"#Status_Brooding\"\t\"Choosing a bishop\"\n\t}\n}\n",
                )
                .unwrap(),
            ),
            ..English::default()
        };
        let files = written(&english, &[german(GERMAN)]).unwrap();
        assert_eq!(
            files
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["rich_presence_german.vdf"]
        );
        assert_eq!(
            presence_english("\"lang\" { \"Language\" \"german\" \"Tokens\" { \"#a\" \"b\" } }"),
            Err("is in german, not english".to_owned())
        );
    }

    #[test]
    fn rich_presence_steam_cannot_take_is_refused_naming_what_is_wrong() {
        for (source, why) in [
            ("[]", "is not an object of tokens and their English"),
            (r#"{"menu": "At the menu"}"#, "menu does not start with #"),
            (
                r##"{"#menu": 1}"##,
                "#menu is neither a line nor a type of record",
            ),
            (
                r##"{"#Bishop": {"records": "bishop"}}"##,
                "#Bishop is neither a line nor, ending in _, {\"records\": a record type}",
            ),
            (
                r##"{"#Bishop_": {"records": "bishop", "field": "title"}}"##,
                "#Bishop_ is neither a line nor, ending in _, {\"records\": a record type}",
            ),
            (
                r##"{"#Bishop_alder": "Alder", "#Bishop_": {"records": "bishop"}}"##,
                "#Bishop_alder is given a line, and a bishop record makes it too",
            ),
            (
                r##"{"#Status Day": "Day"}"##,
                "#Status Day is no token Steam can name: after its #, letters, digits and _ only",
            ),
            (
                r##"{"#": "Day"}"##,
                "# is no token Steam can name: after its #, letters, digits and _ only",
            ),
            (
                r##"{"#Status_Day": ""}"##,
                "#Status_Day has no English. Give it its line",
            ),
            (
                r##"{"#Bishop_": {"records": ""}}"##,
                "#Bishop_ is neither a line nor, ending in _, {\"records\": a record type}",
            ),
            (
                r##"{"#Status_Day": "Day {day}"}"##,
                "#Status_Day: \"{day}\" is a slot Steam cannot fill: Steam fills %field% and \
                 {#Token_%field%} alone",
            ),
        ] {
            assert_eq!(
                presence(source, &records()).map(|_| ()),
                Err(why.to_owned()),
                "{source}"
            );
        }
        let quoted = English {
            presence: Some(presence(r##"{"#menu": "At the \"menu\""}"##, &[]).unwrap()),
            ..English::default()
        };
        assert_eq!(
            written(&quoted, &[]),
            Err(vec![
                "rich_presence_english.vdf would not be read back: \"At the \"menu\"\" holds a \
                 double quote, which a KeyValues file cannot hold"
                    .to_owned()
            ])
        );
    }

    #[test]
    fn a_hand_kept_english_file_is_held_to_the_same_tokens_and_lines() {
        let file = |token: &str, line: &str| {
            format!(
                "\"lang\"\n{{\n\t\"Language\"\t\"english\"\n\t\"Tokens\"\n\t{{\n\t\t\"{token}\"\t\
                 \"{line}\"\n\t}}\n}}\n"
            )
        };
        assert_eq!(
            presence_english(&file("#Status Day", "Day")).map(|_| ()),
            Err(
                "#Status Day is no token Steam can name: after its #, letters, digits and _ only"
                    .to_owned()
            )
        );
        assert_eq!(
            presence_english(&file("#Status_Day", "")).map(|_| ()),
            Err("#Status_Day has no English. Give it its line".to_owned())
        );
        assert_eq!(
            presence_english(&file("#Status_Day", "Day")).map(|told| told.tokens.len()),
            Ok(1)
        );
    }

    #[test]
    fn an_empty_text_on_the_store_or_workshop_page_is_refused() {
        for (source, why) in [
            (
                r#"{"blocks": [{"kind": "paragraph", "text": ""}]}"#,
                "block 1's \"text\" is empty",
            ),
            (
                r#"{"blocks": [{"kind": "field", "field": "", "text": "A"}]}"#,
                "block 1's \"field\" is empty",
            ),
            (
                r#"{"blocks": [{"kind": "image", "image": ""}]}"#,
                "block 1's \"image\" is empty",
            ),
        ] {
            assert_eq!(store(source).map(|_| ()), Err(why.to_owned()), "{source}");
        }
        assert_eq!(
            workshop(r#"{"title": "", "description": "Made."}"#).map(|_| ()),
            Err("\"title\" is empty".to_owned())
        );
        assert_eq!(
            workshop(r#"{"title": "Mods", "description": ""}"#).map(|_| ()),
            Err("\"description\" is empty".to_owned())
        );
    }

    #[test]
    fn every_text_a_catalogue_leaves_untranslated_or_fuzzy_is_named_and_nothing_written() {
        let english = English {
            store: Some(store(STORE_PAGE).unwrap()),
            workshop: Some(
                workshop(r#"{"title": "New title", "description": "Made by other players."}"#)
                    .unwrap(),
            ),
            presence: Some(presence(PRESENCE_SOURCE, &records()).unwrap()),
            news: Vec::new(),
            achievements: Vec::new(),
        };
        let unsure = GERMAN.replace("msgstr \"Saiten\"", "msgstr \"\"").replace(
            "msgctxt \"bishop.name\"",
            "#, fuzzy\nmsgctxt \"bishop.name\"",
        );
        assert_eq!(
            written(&english, &[german(&unsure)]),
            Err(vec![
                "de.po does not translate \"Strings\", under msgctxt \"store page\"".to_owned(),
                "de.po does not translate \"New title\", under msgctxt \"steam workshop\""
                    .to_owned(),
                "de.po: \"base:alder\", under msgctxt \"bishop.name\", is marked fuzzy".to_owned(),
            ])
        );
    }

    #[test]
    fn every_text_a_catalogue_leaves_untranslated_or_fuzzy_can_be_written_in_english() {
        let english = English {
            store: Some(store(STORE_PAGE).unwrap()),
            workshop: Some(
                workshop(r#"{"title": "New title", "description": "Made by other players."}"#)
                    .unwrap(),
            ),
            presence: Some(presence(PRESENCE_SOURCE, &records()).unwrap()),
            news: Vec::new(),
            achievements: Vec::new(),
        };
        let unsure = GERMAN.replace("msgstr \"Saiten\"", "msgstr \"\"").replace(
            "msgctxt \"bishop.name\"",
            "#, fuzzy\nmsgctxt \"bishop.name\"",
        );
        let (files, left) = written_leaving(&english, &[german(&unsure)], true).unwrap();
        assert_eq!(left, ["de.po", "de.po", "de.po"]);
        assert!(file(&files, "store/german.json").contains("Strings"));
        assert!(!file(&files, "store/german.json").contains("Saiten"));
        assert!(file(&files, "store/german.json").contains("Rechte vorbehalten."));
        assert!(
            file(&files, "workshop/german.json").contains("\"title\": \"New title\""),
            "{}",
            file(&files, "workshop/german.json")
        );
        assert!(
            file(&files, "rich_presence_german.vdf")
                .contains("\t\t\"#Bishop_alder\"\t\t\"The Alder Witch\"\n"),
            "{}",
            file(&files, "rich_presence_german.vdf")
        );
        let translated = English {
            workshop: Some(
                workshop(
                    r#"{"title": "Mods for your mill", "description": "Made by other players."}"#,
                )
                .unwrap(),
            ),
            ..english
        };
        assert_eq!(
            written_leaving(&translated, &[german(GERMAN)], true),
            written(&translated, &[german(GERMAN)]).map(|whole| (whole, Vec::new())),
            "a catalogue that translates everything is written the same either way"
        );
    }

    #[test]
    fn steam_s_fields_are_braced_for_translators_and_back_with_a_token_kept_whole() {
        assert_eq!(
            braced("{#Bishop_%bishop%} at 100% %"),
            "{#Bishop_{bishop}} at 100% %"
        );
        assert_eq!(
            steam_fields("{#Bishop_{bishop}}, {open {} {two words}"),
            "{#Bishop_%bishop%}, {open {} {two words}"
        );
        assert_eq!(steam_fields("ends {"), "ends {");
    }

    #[test]
    fn steams_room_holds_exactly_its_count_and_refuses_one_more() {
        assert_eq!(past_room(STORE, "english", &"a".repeat(300), 300), None);
        assert_eq!(
            past_room(STORE, "english", &"\u{e4}".repeat(301), 300),
            Some(format!(
                "{STORE}: \"{}\" is 301 characters in english, past the 300 Steam shows. Shorten it",
                "\u{e4}".repeat(301)
            ))
        );
    }

    #[test]
    fn a_text_said_twice_is_one_entry_held_to_the_room_either_gives_it() {
        let english = English {
            store: Some(
                store(
                    r#"{"blocks": [{"kind": "paragraph", "text": "A mill."},
                    {"kind": "short", "text": "A mill."}]}"#,
                )
                .unwrap(),
            ),
            workshop: None,
            presence: None,
            news: Vec::new(),
            achievements: Vec::new(),
        };
        assert_eq!(
            entries(&english),
            Ok(vec![Entry {
                context: STORE_CONTEXT.to_owned(),
                english: "A mill.".to_owned(),
                note: STORE_NOTE.to_owned(),
                most: Some(SHORT_MOST),
            }])
        );
    }

    #[test]
    fn the_template_leaves_out_each_text_whose_context_its_file_names() {
        let listed = achievements::together(vec![(
            "a.json".to_owned(),
            achievements::read(
                r#"{"sets": [{"setid": "1", "name": "Firsts", "name_context": "deed.sets"},
                             {"setid": "2", "name": "Lasts"}],
                "achievements": [
                    {"api_name": "FIRST_GRIST", "set": "1", "name": "First grist",
                     "name_context": "deed.first_grist",
                     "description": "Grind your first sack of grain.",
                     "description_context": "deed.first_grist.about"},
                    {"api_name": "QUIET", "name": "Quiet", "name_context": "deed.quiet",
                     "description": "Say nothing."},
                    {"api_name": "HUSH", "name": "Hush"}]}"#,
            )
            .unwrap(),
        )])
        .unwrap();
        let mut given: Vec<(String, String)> = achievement_entries(&listed)
            .into_iter()
            .map(|entry| (entry.context, entry.english))
            .collect();
        given.sort();
        let under = |english: &str| (achievements::CONTEXT.to_owned(), english.to_owned());
        assert_eq!(
            given,
            [under("Hush"), under("Lasts"), under("Say nothing.")]
        );
    }

    #[test]
    fn the_template_gives_each_achievement_no_record_keys_by_its_english_with_a_note() {
        let listed = achievements::together(vec![(
            "a.json".to_owned(),
            achievements::read(
                r#"{"sets": [{"setid": "1", "name": "Firsts"}],
                "achievements": [
                    {"api_name": "FIRST_GRIST", "set": "1", "name": "First grist",
                     "description": "Grind your first sack of grain."},
                    {"api_name": "HUSH", "name": "Hush"},
                    {"api_name": "QUIET", "name": "Hush", "description": "Say nothing."},
                    {"api_name": "KEPT", "id": "base:kept", "name": "Kept"}]}"#,
            )
            .unwrap(),
        )])
        .unwrap();
        let english = English {
            achievements: achievement_entries(&listed),
            ..English::default()
        };
        let given = entries(&english).unwrap();
        let entry = |text: &str, note: &str| Entry {
            context: achievements::CONTEXT.to_owned(),
            english: text.to_owned(),
            note: note.to_owned(),
            most: None,
        };
        assert_eq!(
            given,
            [
                entry(
                    "First grist",
                    "The name of the game's Steam achievement FIRST_GRIST. Plain text."
                ),
                entry(
                    "Firsts",
                    "The name of set 1 of the game's Steam achievements. Plain text."
                ),
                entry(
                    "Grind your first sack of grain.",
                    "What the player does to earn the game's Steam achievement FIRST_GRIST, \
                     shown under its name. Plain text."
                ),
                entry(
                    "Hush",
                    "The name of the game's Steam achievement HUSH. Plain text.\n\
                     The name of the game's Steam achievement QUIET. Plain text."
                ),
                entry(
                    "Say nothing.",
                    "What the player does to earn the game's Steam achievement QUIET, shown \
                     under its name. Plain text."
                ),
            ]
        );
        let template = template(&given);
        assert!(
            template.contains(
                "#. The name of the game's Steam achievement HUSH. Plain text.\n\
                 #. The name of the game's Steam achievement QUIET. Plain text.\n\
                 msgctxt \"steam achievements\"\nmsgid \"Hush\"\nmsgstr \"\"\n"
            ),
            "{template}"
        );
    }

    #[test]
    fn a_translated_short_description_past_steams_room_names_its_catalogue() {
        let english = English {
            store: Some(
                store(r#"{"itemid": 1000090, "blocks": [{"kind": "short", "text": "A mill."}]}"#)
                    .unwrap(),
            ),
            workshop: None,
            presence: None,
            news: Vec::new(),
            achievements: Vec::new(),
        };
        let german = Catalogued {
            file: "de.po".to_owned(),
            language: "german",
            catalogue: po::read(&format!(
                "msgctxt \"store page\"\nmsgid \"A mill.\"\nmsgstr \"{}\"\n",
                "m".repeat(301)
            ))
            .unwrap(),
        };
        assert_eq!(
            written(&english, &[german]),
            Err(vec![format!(
                "de.po: \"{}\" is 301 characters in german, past the 300 Steam shows. Shorten it",
                "m".repeat(301)
            )])
        );
    }

    #[test]
    fn a_translated_description_past_steams_room_names_its_catalogue() {
        let page = Workshop {
            title: "Harbours".to_owned(),
            description: "Made by players.".to_owned(),
        };
        let german = Catalogued {
            file: "de.po".to_owned(),
            language: "german",
            catalogue: po::read(&format!(
                "msgctxt \"steam workshop\"\nmsgid \"Harbours\"\nmsgstr \"H\u{e4}fen\"\n\n\
                 msgctxt \"steam workshop\"\nmsgid \"Made by players.\"\nmsgstr \"{}\"\n",
                "b".repeat(201)
            ))
            .unwrap(),
        };
        let english = English {
            store: None,
            workshop: Some(page),
            presence: None,
            news: Vec::new(),
            achievements: Vec::new(),
        };
        assert_eq!(
            written(&english, &[german]),
            Err(vec![format!(
                "de.po: \"{}\" is 201 characters in german, past the 200 Steam shows. Shorten it",
                "b".repeat(201)
            )])
        );
    }

    #[test]
    fn a_post_takes_a_title_of_80_characters_and_closes_each_list_where_it_ends() {
        let given = |title: &str| {
            format!(
                r#"{{"title": "{title}", "body": [
                    {{"kind": "item", "text": "One"}}, {{"kind": "paragraph", "text": "Two"}},
                    {{"kind": "item", "text": "Three"}}]}}"#
            )
        };
        assert_eq!(
            post("long", &given(&"n".repeat(81))).unwrap_err(),
            "\"title\" is 81 characters, past the 80 Steam's event editor takes. Shorten it"
        );
        let title = "n".repeat(80);
        let english = English {
            news: vec![post("long", &given(&title)).unwrap()],
            ..English::default()
        };
        assert_eq!(
            written(&english, &[]).unwrap(),
            [(
                "news/long.csv".to_owned(),
                format!(
                    "language,title,body\nenglish,{title},[list][*][p]One[/p][/*][/list][p]Two[/p]\
                     [list][*][p]Three[/p][/*][/list]\n"
                )
            )]
        );
    }
}
