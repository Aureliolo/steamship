use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Cursor, Read as _};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::picture::{self, Format, Picture};
use crate::po;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Size {
    Exact(u32, u32),
    Widescreen,
    Logo,
    Shortcut,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Formats {
    Picture,
    Png,
    SeeThroughPng,
    Jpeg,
    IconOrPng,
    AppleIcon,
    PngZip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Nothing,
    Id,
    Badge,
    Before(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    name: &'static str,
    stem: &'static str,
    size: Size,
    formats: Formats,
    per_language: bool,
    part: Option<Part>,
    limit: Option<usize>,
}

impl Asset {
    const fn for_every_language(self) -> Self {
        Self {
            per_language: false,
            ..self
        }
    }

    const fn smaller_than_350_kb(self) -> Self {
        Self {
            limit: Some(358_400),
            ..self
        }
    }

    fn id_in<'stem>(&self, stem: &'stem str) -> Option<&'stem str> {
        let rest = stem.strip_prefix(self.stem)?;
        match self.part? {
            Part::Nothing => rest.is_empty().then_some(rest),
            Part::Id => (!rest.is_empty()).then_some(rest),
            Part::Badge => BADGES.contains(&rest).then_some(rest),
            Part::Before(size) => rest.strip_suffix(size).filter(|name| !name.is_empty()),
        }
    }
}

const fn asset(name: &'static str, stem: &'static str, size: Size, formats: Formats) -> Asset {
    Asset {
        name,
        stem,
        size,
        formats,
        per_language: true,
        part: None,
        limit: None,
    }
}

const fn community(
    name: &'static str,
    stem: &'static str,
    part: Part,
    size: Size,
    formats: Formats,
) -> Asset {
    Asset {
        part: Some(part),
        ..asset(name, stem, size, formats).for_every_language()
    }
}

const LARGE_CARD: Asset = community(
    "large card",
    "card_large_",
    Part::Id,
    Size::Exact(1920, 1080),
    Formats::Jpeg,
)
.smaller_than_350_kb();
const SMALL_CARD: Asset = community(
    "small card",
    "card_small_",
    Part::Id,
    Size::Exact(206, 184),
    Formats::Png,
);
const CARD_LOGO: Asset = community(
    "card game logo",
    "card_logo",
    Part::Nothing,
    Size::Exact(206, 44),
    Formats::SeeThroughPng,
);
const BADGE: Asset = community(
    "badge",
    "badge_",
    Part::Badge,
    Size::Exact(80, 80),
    Formats::SeeThroughPng,
);
const SMALL_EMOTICON: Asset = community(
    "small emoticon",
    "emoticon_",
    Part::Before("_18"),
    Size::Exact(18, 18),
    Formats::SeeThroughPng,
);
const LARGE_EMOTICON: Asset = community(
    "large emoticon",
    "emoticon_",
    Part::Before("_54"),
    Size::Exact(54, 54),
    Formats::SeeThroughPng,
);
const PROFILE_BACKGROUND: Asset = community(
    "profile background",
    "profile_background_",
    Part::Id,
    Size::Exact(1920, 1080),
    Formats::Jpeg,
)
.smaller_than_350_kb();

const COMMUNITY: [Asset; 7] = [
    LARGE_CARD,
    SMALL_CARD,
    CARD_LOGO,
    BADGE,
    SMALL_EMOTICON,
    LARGE_EMOTICON,
    PROFILE_BACKGROUND,
];

const BADGES: [&str; 6] = ["1", "2", "3", "4", "5", "foil"];

const ASSETS: [Asset; 18] = [
    asset(
        "header capsule",
        "header_capsule",
        Size::Exact(920, 430),
        Formats::Picture,
    ),
    asset(
        "small capsule",
        "small_capsule",
        Size::Exact(462, 174),
        Formats::Picture,
    ),
    asset(
        "main capsule",
        "main_capsule",
        Size::Exact(1232, 706),
        Formats::Picture,
    ),
    asset(
        "vertical capsule",
        "vertical_capsule",
        Size::Exact(748, 896),
        Formats::Picture,
    ),
    asset(
        "screenshot",
        "screenshot",
        Size::Widescreen,
        Formats::Picture,
    ),
    asset(
        "page background",
        "page_background",
        Size::Exact(1438, 810),
        Formats::Picture,
    ),
    asset(
        "bundle header",
        "bundle_header",
        Size::Exact(707, 232),
        Formats::Picture,
    )
    .for_every_language(),
    asset(
        "library capsule",
        "library_capsule",
        Size::Exact(600, 900),
        Formats::Png,
    ),
    asset(
        "library header",
        "library_header",
        Size::Exact(920, 430),
        Formats::Png,
    ),
    asset(
        "library hero",
        "library_hero",
        Size::Exact(3840, 1240),
        Formats::Png,
    ),
    asset(
        "library logo",
        "library_logo",
        Size::Logo,
        Formats::SeeThroughPng,
    ),
    asset(
        "shortcut icon",
        "shortcut_icon",
        Size::Shortcut,
        Formats::IconOrPng,
    )
    .for_every_language(),
    asset("app icon", "app_icon", Size::Exact(184, 184), Formats::Jpeg).for_every_language(),
    asset("Mac icon", "mac_icon", Size::Any, Formats::AppleIcon).for_every_language(),
    asset("Linux icons", "linux_icons", Size::Any, Formats::PngZip).for_every_language(),
    asset(
        "event cover",
        "event_cover",
        Size::Exact(800, 450),
        Formats::Picture,
    )
    .for_every_language(),
    asset(
        "event header",
        "event_header",
        Size::Exact(1920, 622),
        Formats::Picture,
    )
    .for_every_language(),
    asset(
        "Workshop branding image",
        "workshop_header",
        Size::Exact(948, 203),
        Formats::Jpeg,
    )
    .for_every_language(),
];

pub const SCREENSHOTS: usize = 5;

const LOOKED_AT: [&str; 6] = ["png", "jpg", "jpeg", "ico", "icns", "zip"];

const ZIPPED_LIMIT: u64 = 0x0040_0000;

#[must_use]
pub fn named(stem: &str) -> Option<(&'static Asset, Option<&'static str>)> {
    let stem = stem.to_ascii_lowercase();
    if let Some(asset) = COMMUNITY.iter().find(|asset| asset.id_in(&stem).is_some()) {
        return Some((asset, None));
    }
    let (base, language) = stem
        .rsplit_once('_')
        .and_then(|(base, last)| Some((base, Some(po::steam_language_named(last)?))))
        .unwrap_or((&stem, None));
    ASSETS
        .iter()
        .find(|asset| {
            if asset.size == Size::Widescreen {
                base.starts_with(asset.stem)
            } else {
                base == asset.stem
            }
        })
        .map(|asset| (asset, language))
}

#[must_use]
pub fn problems(asset: &Asset, picture: &Picture) -> Vec<String> {
    let mut found = Vec::new();
    let png = matches!(picture.format, Format::Png { .. });
    let (taken, kind) = match asset.formats {
        Formats::Picture => (png || picture.format == Format::Jpeg, "a PNG or a JPEG"),
        Formats::Png => (png, "a PNG"),
        Formats::SeeThroughPng if png => (
            picture.format == Format::Png { transparent: true },
            "a PNG that can be see-through, with an alpha channel",
        ),
        Formats::SeeThroughPng => (false, "a PNG that can be see-through"),
        Formats::Jpeg => (picture.format == Format::Jpeg, "a JPEG"),
        Formats::IconOrPng => (
            png || picture.format == Format::Ico,
            "a Windows icon or a PNG",
        ),
        Formats::AppleIcon => (picture.format == Format::Icns, "an Apple icon (ICNS)"),
        Formats::PngZip => (false, "a zip of PNGs"),
    };
    if !taken {
        found.push(format!(
            "the {} must be {kind}, not {}",
            asset.name,
            picture.format.with_article()
        ));
    }
    let (width, height) = (picture.width, picture.height);
    let size_wanted = match asset.size {
        Size::Exact(wanted_width, wanted_height) => ((width, height)
            != (wanted_width, wanted_height))
            .then(|| format!("{wanted_width}x{wanted_height}")),
        Size::Widescreen => {
            let widescreen =
                u64::from(width).saturating_mul(9) == u64::from(height).saturating_mul(16);
            (width < 1920 || !widescreen).then_some("at least 1920x1080, and 16:9".to_owned())
        }
        Size::Logo => {
            let fits = (width == 1280 && height <= 720) || (height == 720 && width <= 1280);
            (!fits).then_some("1280 wide or 720 tall, and no larger".to_owned())
        }
        Size::Shortcut => {
            let fits = (width, height) == (256, 256) || (png && (width, height) == (512, 512));
            (!fits).then_some("256x256, or 512x512 as a PNG".to_owned())
        }
        Size::Any => None,
    };
    if let Some(wanted) = size_wanted {
        let what_to_do = asset
            .part
            .map_or_default(|_| format!(". Export it at {wanted}"));
        found.push(format!(
            "the {} must be {wanted}, and it is {width}x{height}{what_to_do}",
            asset.name
        ));
    }
    found
}

fn too_large(asset: &Asset, bytes: usize) -> Option<String> {
    asset.limit.filter(|&limit| bytes >= limit).map(|limit| {
        format!(
            "the {} must be smaller than {} KB, and it is {} KB. Save it at a lower JPEG quality",
            asset.name,
            limit.div_ceil(1024),
            bytes.div_ceil(1024)
        )
    })
}

fn misnamed(asset: &Asset, stem: &str) -> Option<String> {
    let Some(Part::Before(_)) = asset.part else {
        return None;
    };
    let stem = stem.to_ascii_lowercase();
    let name = asset.id_in(&stem)?;
    (!name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    .then(|| "an emoticon's name takes only a-z, A-Z, 0-9 and _. Rename the file".to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub name: String,
    pub kept_as: Option<(&'static Asset, Option<&'static str>)>,
    pub found: Result<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub files: Vec<Checked>,
    pub unchecked: Vec<String>,
}

fn folder_language(name: &str) -> Option<&'static str> {
    po::steam_language_named(name).or_else(|| po::steam_language(name))
}

fn listed(folder: &Path) -> io::Result<Vec<(String, PathBuf, bool)>> {
    let mut listed = fs::read_dir(folder)?
        .map(|entry| {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path(), entry.path().is_dir()))
        })
        .collect::<io::Result<Vec<_>>>()?;
    listed.sort();
    Ok(listed)
}

fn looked_at(path: &Path) -> bool {
    path.is_file()
        && path.extension().is_some_and(|extension| {
            LOOKED_AT
                .iter()
                .any(|looked_at| extension.eq_ignore_ascii_case(looked_at))
        })
}

/// # Errors
/// When a folder cannot be listed. An unreadable file is that file's problem.
pub fn check(folder: &Path) -> io::Result<Store> {
    let mut files = Vec::new();
    let mut unchecked = Vec::new();
    for (name, path, is_folder) in listed(folder)? {
        if !is_folder {
            if looked_at(&path) {
                files.push(checked(name, &path, None));
            }
            continue;
        }
        let Some(language) = folder_language(&name) else {
            unchecked.push(name);
            continue;
        };
        for (inner, inner_path, inner_is_folder) in listed(&path)? {
            let named = format!("{name}/{inner}");
            match (inner_is_folder, looked_at(&inner_path)) {
                (true, _) => unchecked.push(named),
                (false, true) => files.push(checked(named, &inner_path, Some((&name, language)))),
                (false, false) => {}
            }
        }
    }
    Ok(Store { files, unchecked })
}

fn checked(name: String, path: &Path, folder: Option<(&str, &'static str)>) -> Checked {
    let stem = path
        .file_stem()
        .map_or_default(|stem| stem.to_string_lossy().into_owned());
    let kept_as = named(&stem);
    let of_folder = folder.map(|(_, language)| language);
    let found = kept_as
        .ok_or_else(|| {
            vec![
                "is named for no asset. Name it header_capsule, screenshot_01, library_logo and \
                 so on"
                    .to_owned(),
            ]
        })
        .and_then(|(asset, from_name)| {
            if let Some(language) = from_name
                && !asset.per_language
            {
                return Err(vec![format!(
                    "Steamworks reads a language from the file name only for the store page's \
                     and the library's artwork, not for the {}. Name it {}, without _{language}",
                    asset.name, asset.stem
                )]);
            }
            if let Some((folder, _)) = folder
                && !asset.per_language
            {
                return Err(vec![format!(
                    "Steamworks takes one {} for every language. Keep it beside the folders for \
                     a language, not in {folder}",
                    asset.name
                )]);
            }
            if let (Some((folder, _)), Some(of_folder), Some(of_name)) =
                (folder, of_folder, from_name)
                && of_folder != of_name
            {
                return Err(vec![format!(
                    "is in {folder}, the folder for {of_folder}, and its name says {of_name}"
                )]);
            }
            let language = from_name.or(of_folder);
            let bytes = fs::read(path).map_err(|error| vec![error.to_string()])?;
            let held = if asset.formats == Formats::PngZip {
                linux_icons(&bytes)?
            } else {
                let picture = picture::read(&bytes).map_err(|why| vec![why])?;
                let mut wrong = problems(asset, &picture);
                wrong.extend(too_large(asset, bytes.len()));
                wrong.extend(misnamed(asset, &stem));
                if !wrong.is_empty() {
                    return Err(wrong);
                }
                format!("{}x{} {}", picture.width, picture.height, picture.format)
            };
            let language = language.map_or_default(|language| format!(" for {language}"));
            Ok(format!("{}{language}, {held}", asset.name))
        });
    Checked {
        name,
        kept_as: kept_as.map(|(asset, from_name)| (asset, from_name.or(of_folder))),
        found,
    }
}

/// # Errors
/// Every file that is not a square PNG, and a zip that cannot be read or holds none.
pub fn linux_icons(bytes: &[u8]) -> Result<String, Vec<String>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| vec![format!("cannot be read as a zip: {error}")])?;
    let mut wrong = Vec::new();
    let mut sides = Vec::new();
    for index in 0..zip.len() {
        let mut entry = match zip.by_index(index) {
            Ok(entry) => entry,
            Err(error) => {
                wrong.push(format!("cannot be read as a zip: {error}"));
                continue;
            }
        };
        let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        if entry.is_dir() || from_macos(&name) {
            continue;
        }
        let mut start = Vec::new();
        if let Err(error) = entry.by_ref().take(ZIPPED_LIMIT).read_to_end(&mut start) {
            wrong.push(format!("{name} cannot be read from the zip: {error}"));
            continue;
        }
        match picture::read(&start) {
            Ok(Picture {
                format: Format::Png { .. },
                width,
                height,
            }) if width == height => sides.push(width),
            Ok(Picture {
                format: Format::Png { .. },
                width,
                height,
            }) => wrong.push(format!(
                "the Linux icons must be square, and {name} is {width}x{height}"
            )),
            Ok(picture) => wrong.push(format!(
                "the Linux icons must be PNGs, and {name} is {}",
                picture.format.with_article()
            )),
            Err(why) => wrong.push(format!("the Linux icons must be PNGs, and {name} {why}")),
        }
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    sides.sort_unstable();
    match (sides.first(), sides.last()) {
        (Some(smallest), Some(largest)) if sides.len() > 1 => Ok(format!(
            "{} PNGs from {smallest}x{smallest} to {largest}x{largest}",
            sides.len()
        )),
        (Some(only), _) => Ok(format!("a {only}x{only} PNG")),
        (None, _) => Err(vec![
            "the Linux icons must be PNGs, and the zip holds none".to_owned(),
        ]),
    }
}

fn from_macos(name: &str) -> bool {
    name.rsplit('/')
        .next()
        .is_some_and(|file| file.starts_with('.'))
}

#[must_use]
pub fn too_few_screenshots(checked: &[Checked]) -> Option<usize> {
    let screenshots = checked
        .iter()
        .filter(|file| {
            file.kept_as.is_some_and(|(asset, language)| {
                asset.size == Size::Widescreen && language.is_none()
            })
        })
        .count();
    (1..SCREENSHOTS)
        .contains(&screenshots)
        .then_some(screenshots)
}

fn ids(checked: &[Checked], asset: &Asset) -> BTreeMap<String, String> {
    checked
        .iter()
        .filter(|file| {
            file.kept_as
                .is_some_and(|(kept, language)| kept == asset && language.is_none())
        })
        .filter_map(|file| {
            let typed = Path::new(&file.name).file_stem()?.to_string_lossy();
            let lower = typed.to_ascii_lowercase();
            let id = asset.id_in(&lower)?;
            let as_typed = typed.get(asset.stem.len()..)?.get(..id.len())?;
            Some((id.to_owned(), as_typed.to_owned()))
        })
        .collect()
}

fn only_in<'ids>(
    one: &'ids BTreeMap<String, String>,
    other: &'ids BTreeMap<String, String>,
) -> impl Iterator<Item = &'ids String> {
    one.iter()
        .filter(|(id, _)| !other.contains_key(*id))
        .map(|(_, typed)| typed)
}

fn miscounted(what: &str, count: usize, taken: &RangeInclusive<usize>) -> Option<String> {
    (!taken.contains(&count)).then(|| {
        format!(
            "Steamworks takes {} to {} {what}, and the folder has {count}",
            taken.start(),
            taken.end()
        )
    })
}

fn incomplete_cards(checked: &[Checked]) -> Vec<String> {
    let large = ids(checked, &LARGE_CARD);
    let small = ids(checked, &SMALL_CARD);
    let logo = !ids(checked, &CARD_LOGO).is_empty();
    let cards = large.keys().chain(small.keys()).collect::<BTreeSet<_>>();
    if cards.is_empty() && !logo {
        return Vec::new();
    }
    let mut found = Vec::new();
    found.extend(miscounted("trading cards", cards.len(), &(5..=15)));
    found.extend(
        only_in(&large, &small).map(|id| {
            format!("card_small_{id}.png is missing. Add the card's small size, 206x184")
        }),
    );
    found.extend(
        only_in(&small, &large).map(|id| {
            format!("card_large_{id}.jpg is missing. Add the card's large size, 1920x1080")
        }),
    );
    if !logo {
        found.push(
            "card_logo.png is missing. Add the game's logo for its cards, 206x44 and see-through"
                .to_owned(),
        );
    }
    found
}

#[must_use]
pub fn incomplete_sets(checked: &[Checked]) -> Vec<String> {
    let mut found = incomplete_cards(checked);

    let badges = ids(checked, &BADGE);
    if !badges.is_empty() {
        found.extend(
            BADGES
                .iter()
                .filter(|badge| !badges.contains_key(**badge))
                .map(|badge| {
                    format!(
                        "badge_{badge}.png is missing. Steamworks takes badge_1 to badge_5 and \
                         badge_foil"
                    )
                }),
        );
    }

    let small = ids(checked, &SMALL_EMOTICON);
    let large = ids(checked, &LARGE_EMOTICON);
    let emoticons = small.keys().chain(large.keys()).collect::<BTreeSet<_>>();
    if !emoticons.is_empty() {
        found.extend(miscounted("emoticons", emoticons.len(), &(5..=10)));
        found.extend(only_in(&small, &large).map(|name| {
            format!("emoticon_{name}_54.png is missing. Add the emoticon's 54x54 size")
        }));
        found.extend(only_in(&large, &small).map(|name| {
            format!("emoticon_{name}_18.png is missing. Add the emoticon's 18x18 size")
        }));
    }

    let backgrounds = ids(checked, &PROFILE_BACKGROUND).len();
    if backgrounds > 0 {
        found.extend(miscounted("profile backgrounds", backgrounds, &(3..=10)));
    }
    found
}

#[cfg(test)]
mod tests {
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    const fn png(width: u32, height: u32, transparent: bool) -> Picture {
        Picture {
            format: Format::Png { transparent },
            width,
            height,
        }
    }

    const fn of(format: Format, width: u32, height: u32) -> Picture {
        Picture {
            format,
            width,
            height,
        }
    }

    fn asset_named(stem: &str) -> &'static Asset {
        named(stem).unwrap().0
    }

    #[test]
    fn a_file_is_known_by_its_name_whatever_its_case_and_screenshots_by_how_they_start() {
        assert_eq!(asset_named("Header_Capsule").name, "header capsule");
        assert_eq!(asset_named("screenshot_07").name, "screenshot");
        assert_eq!(asset_named("screenshot").name, "screenshot");
        assert_eq!(named("header_capsule_old"), None);
        assert_eq!(named("capsule"), None);
    }

    #[test]
    fn a_name_ending_in_steams_name_for_a_language_is_that_language_s() {
        for (stem, asset, language) in [
            ("header_capsule_koreana", "header capsule", Some("koreana")),
            ("Library_Logo_SChinese", "library logo", Some("schinese")),
            (
                "screenshot_3_market_brazilian",
                "screenshot",
                Some("brazilian"),
            ),
            ("screenshot_latam", "screenshot", Some("latam")),
            ("screenshot_3_market", "screenshot", None),
            ("mac_icon_french", "Mac icon", Some("french")),
        ] {
            let (found, said) = named(stem).unwrap();
            assert_eq!((found.name, said), (asset, language), "{stem}");
        }
        assert_eq!(named("header_capsule_klingon"), None);
        assert_eq!(named("capsule_french"), None);
    }

    #[test]
    fn the_right_size_and_format_is_no_problem() {
        for (stem, picture) in [
            ("header_capsule", png(920, 430, false)),
            ("header_capsule", of(Format::Jpeg, 920, 430)),
            ("screenshot_1", png(1920, 1080, false)),
            ("screenshot_2", of(Format::Jpeg, 3840, 2160)),
            ("library_logo", png(1280, 400, true)),
            ("library_logo", png(900, 720, true)),
            ("library_hero", png(3840, 1240, false)),
            ("shortcut_icon", of(Format::Ico, 256, 256)),
            ("shortcut_icon", png(256, 256, true)),
            ("shortcut_icon", png(512, 512, false)),
            ("app_icon", of(Format::Jpeg, 184, 184)),
            ("mac_icon", of(Format::Icns, 128, 128)),
            ("mac_icon", of(Format::Icns, 1024, 1024)),
            ("workshop_header", of(Format::Jpeg, 948, 203)),
        ] {
            assert_eq!(
                problems(asset_named(stem), &picture),
                Vec::<String>::new(),
                "{stem}"
            );
        }
    }

    #[test]
    fn every_wrong_size_and_format_is_named() {
        for (stem, picture, said) in [
            (
                "header_capsule",
                png(921, 430, false),
                vec!["the header capsule must be 920x430, and it is 921x430"],
            ),
            (
                "header_capsule",
                of(Format::Ico, 920, 430),
                vec!["the header capsule must be a PNG or a JPEG, not a Windows icon"],
            ),
            (
                "screenshot_01",
                png(1920, 1200, false),
                vec!["the screenshot must be at least 1920x1080, and 16:9, and it is 1920x1200"],
            ),
            (
                "screenshot_01",
                png(1280, 720, false),
                vec!["the screenshot must be at least 1920x1080, and 16:9, and it is 1280x720"],
            ),
            (
                "library_logo",
                png(1280, 721, false),
                vec![
                    "the library logo must be a PNG that can be see-through, with an alpha \
                     channel, not a PNG",
                    "the library logo must be 1280 wide or 720 tall, and no larger, and it is \
                     1280x721",
                ],
            ),
            (
                "library_logo",
                of(Format::Jpeg, 1000, 500),
                vec![
                    "the library logo must be a PNG that can be see-through, not a JPEG",
                    "the library logo must be 1280 wide or 720 tall, and no larger, and it is \
                     1000x500",
                ],
            ),
            (
                "library_capsule",
                of(Format::Jpeg, 600, 900),
                vec!["the library capsule must be a PNG, not a JPEG"],
            ),
            (
                "library_logo",
                of(Format::Icns, 1280, 1280),
                vec![
                    "the library logo must be a PNG that can be see-through, not an Apple icon",
                    "the library logo must be 1280 wide or 720 tall, and no larger, and it is \
                     1280x1280",
                ],
            ),
            (
                "library_capsule",
                of(Format::Ico, 600, 900),
                vec!["the library capsule must be a PNG, not a Windows icon"],
            ),
            (
                "workshop_header",
                png(948, 204, false),
                vec![
                    "the Workshop branding image must be a JPEG, not a PNG",
                    "the Workshop branding image must be 948x203, and it is 948x204",
                ],
            ),
        ] {
            assert_eq!(problems(asset_named(stem), &picture), said, "{stem}");
        }
    }

    #[test]
    fn every_wrong_size_and_format_of_an_icon_is_named() {
        for (stem, picture, said) in [
            (
                "app_icon",
                png(184, 184, false),
                vec!["the app icon must be a JPEG, not a PNG"],
            ),
            (
                "app_icon",
                of(Format::Ico, 184, 184),
                vec!["the app icon must be a JPEG, not a Windows icon"],
            ),
            (
                "shortcut_icon",
                of(Format::Jpeg, 256, 256),
                vec!["the shortcut icon must be a Windows icon or a PNG, not a JPEG"],
            ),
            (
                "shortcut_icon",
                of(Format::Ico, 128, 128),
                vec!["the shortcut icon must be 256x256, or 512x512 as a PNG, and it is 128x128"],
            ),
            (
                "shortcut_icon",
                png(384, 384, true),
                vec!["the shortcut icon must be 256x256, or 512x512 as a PNG, and it is 384x384"],
            ),
            (
                "shortcut_icon",
                png(512, 256, true),
                vec!["the shortcut icon must be 256x256, or 512x512 as a PNG, and it is 512x256"],
            ),
            (
                "mac_icon",
                png(512, 512, true),
                vec!["the Mac icon must be an Apple icon (ICNS), not a PNG"],
            ),
            (
                "linux_icons",
                png(16, 16, true),
                vec!["the Linux icons must be a zip of PNGs, not a PNG"],
            ),
        ] {
            assert_eq!(problems(asset_named(stem), &picture), said, "{stem}");
        }
    }

    fn png_file(width: u32, height: u32) -> Vec<u8> {
        let mut file = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        file.extend_from_slice(&width.to_be_bytes());
        file.extend_from_slice(&height.to_be_bytes());
        file.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        file.extend_from_slice(b"\x00\x00\x00\x00IEND\x00\x00\x00\x00");
        file
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        for (name, contents) in entries {
            if name.ends_with('/') {
                zip.add_directory(*name, options).unwrap();
            } else {
                zip.start_file(*name, options).unwrap();
                io::Write::write_all(&mut zip, contents).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn linux_icons_are_square_pngs_of_any_size_and_names_in_a_zip() {
        let (sixteen, large) = (png_file(16, 16), png_file(1024, 1024));
        assert_eq!(
            linux_icons(&zip_of(&[
                ("Linux/", b""),
                ("Linux/1024.png", &large),
                ("Linux/16.png", &sixteen),
                ("Linux/24.png", &png_file(24, 24)),
            ])),
            Ok("3 PNGs from 16x16 to 1024x1024".to_owned())
        );
        assert_eq!(
            linux_icons(&zip_of(&[
                ("civ5.png", &png_file(256, 256)),
                ("__MACOSX/", b""),
                ("__MACOSX/._civ5.png", b"\x00\x05\x16\x07\x00\x02\x00\x00"),
                ("icons/.DS_Store", b"Bud1"),
            ])),
            Ok("a 256x256 PNG".to_owned())
        );
    }

    #[test]
    fn every_file_in_the_linux_icons_that_is_no_square_png_is_named() {
        assert_eq!(
            linux_icons(&zip_of(&[
                ("16.png", &png_file(16, 16)),
                ("32.png", &png_file(32, 16)),
                ("readme.txt", b"icons"),
                (
                    "48.jpg",
                    b"\xff\xd8\xff\xc0\x00\x11\x08\x00\x30\x00\x30\x03"
                ),
            ])),
            Err(vec![
                "the Linux icons must be square, and 32.png is 32x16".to_owned(),
                "the Linux icons must be PNGs, and readme.txt is not a PNG, a JPEG, a Windows \
                 icon or an Apple icon"
                    .to_owned(),
                "the Linux icons must be PNGs, and 48.jpg is a JPEG".to_owned(),
            ])
        );
        assert_eq!(
            linux_icons(&zip_of(&[("icons/", b""), ("__MACOSX/._16.png", b"")])),
            Err(vec![
                "the Linux icons must be PNGs, and the zip holds none".to_owned()
            ])
        );
        let refused = linux_icons(&png_file(16, 16)).unwrap_err();
        assert!(
            matches!(refused.as_slice(), [only] if only.starts_with("cannot be read as a zip: ")),
            "{refused:?}"
        );
    }

    #[test]
    fn damaged_files_in_the_linux_icons_are_each_named() {
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["16.png", "32.png", "48.png"] {
            zip.start_file(name, stored).unwrap();
            io::Write::write_all(&mut zip, &png_file(16, 16)).unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        let at = |pattern: &[u8], nth: usize| {
            bytes
                .windows(pattern.len())
                .enumerate()
                .filter(|(_, window)| *window == pattern)
                .nth(nth)
                .unwrap()
                .0
        };
        let damaged = at(b"\x89PNG", 1).checked_add(1).unwrap();
        let method = at(b"PK\x01\x02", 2).checked_add(10).unwrap();
        *bytes.get_mut(damaged).expect("a byte of the PNG") = b'Q';
        *bytes.get_mut(method).expect("the method's byte") = 12;

        let said = linux_icons(&bytes).unwrap_err();
        assert!(
            matches!(
                said.as_slice(),
                [checksum, unsupported]
                    if checksum.starts_with("32.png cannot be read from the zip: ")
                        && unsupported.starts_with("48.png cannot be read from the zip: ")
            ),
            "{said:?}"
        );
    }

    #[test]
    fn a_folder_is_checked_file_by_file_and_other_files_are_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let mut header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        header.extend_from_slice(&920_u32.to_be_bytes());
        header.extend_from_slice(&430_u32.to_be_bytes());
        header.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        header.extend_from_slice(b"\x00\x00\x00\x00IEND\x00\x00\x00\x00");
        fs::write(folder.path().join("header_capsule.png"), &header).unwrap();
        fs::write(folder.path().join("library_header.PNG"), &header).unwrap();
        fs::write(folder.path().join("capsule.png"), &header).unwrap();
        fs::write(folder.path().join("screenshot_1.jpg"), "not a picture").unwrap();
        fs::write(folder.path().join("notes.txt"), "left alone").unwrap();
        fs::create_dir_all(folder.path().join("old.png")).unwrap();

        fs::write(
            folder.path().join("linux_icons.zip"),
            zip_of(&[("16.png", &header)]),
        )
        .unwrap();
        fs::write(folder.path().join("mac_icon.icns"), "not an icon").unwrap();
        fs::write(folder.path().join("header_capsule_french.png"), &header).unwrap();
        fs::write(folder.path().join("app_icon_french.jpg"), "never read").unwrap();

        let store = check(folder.path()).unwrap();
        assert_eq!(store.unchecked, ["old.png"]);
        let checked = store.files;
        let said: Vec<(String, Result<String, Vec<String>>)> = checked
            .iter()
            .map(|file| (file.name.clone(), file.found.clone()))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "app_icon_french.jpg".to_owned(),
                    Err(vec![
                        "Steamworks reads a language from the file name only for the store \
                         page's and the library's artwork, not for the app icon. Name it \
                         app_icon, without _french"
                            .to_owned()
                    ])
                ),
                (
                    "capsule.png".to_owned(),
                    Err(vec![
                        "is named for no asset. Name it header_capsule, screenshot_01, \
                         library_logo and so on"
                            .to_owned()
                    ])
                ),
                (
                    "header_capsule.png".to_owned(),
                    Ok("header capsule, 920x430 PNG".to_owned())
                ),
                (
                    "header_capsule_french.png".to_owned(),
                    Ok("header capsule for french, 920x430 PNG".to_owned())
                ),
                (
                    "library_header.PNG".to_owned(),
                    Ok("library header, 920x430 PNG".to_owned())
                ),
                (
                    "linux_icons.zip".to_owned(),
                    Err(vec![
                        "the Linux icons must be square, and 16.png is 920x430".to_owned()
                    ])
                ),
                (
                    "mac_icon.icns".to_owned(),
                    Err(vec![
                        "is not a PNG, a JPEG, a Windows icon or an Apple icon".to_owned()
                    ])
                ),
                (
                    "screenshot_1.jpg".to_owned(),
                    Err(vec![
                        "is not a PNG, a JPEG, a Windows icon or an Apple icon".to_owned()
                    ])
                ),
            ]
        );
        assert_eq!(too_few_screenshots(&checked), Some(1));
        assert!(
            check(&folder.path().join("absent"))
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn a_folder_for_a_language_is_checked_as_that_language_s_and_others_are_named() {
        let folder = tempfile::tempdir().unwrap();
        let header = png_file(920, 430);
        for inner in ["de", "pt_BR", "german", "de/sketches", "achievements"] {
            fs::create_dir_all(folder.path().join(inner)).unwrap();
        }
        let files: [(&str, &[u8]); 8] = [
            ("de/header_capsule.png", &header),
            ("de/header_capsule_french.png", &header),
            ("de/app_icon.jpg", b"never read"),
            ("de/screenshot_1.jpg", b"not a picture"),
            ("de/notes.txt", b"left alone"),
            ("german/header_capsule_german.png", &header),
            ("pt_BR/library_header.png", &header),
            ("achievements/FIRST_POUR.png", &header),
        ];
        for (name, contents) in files {
            fs::write(folder.path().join(name), contents).unwrap();
        }

        let store = check(folder.path()).unwrap();
        assert_eq!(store.unchecked, ["achievements", "de/sketches"]);
        let said: Vec<(&str, Result<&str, Vec<&str>>)> = store
            .files
            .iter()
            .map(|file| {
                (
                    file.name.as_str(),
                    file.found
                        .as_deref()
                        .map_err(|problems| problems.iter().map(String::as_str).collect()),
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "de/app_icon.jpg",
                    Err(vec![
                        "Steamworks takes one app icon for every language. Keep it beside the \
                         folders for a language, not in de"
                    ])
                ),
                (
                    "de/header_capsule.png",
                    Ok("header capsule for german, 920x430 PNG")
                ),
                (
                    "de/header_capsule_french.png",
                    Err(vec![
                        "is in de, the folder for german, and its name says french"
                    ])
                ),
                (
                    "de/screenshot_1.jpg",
                    Err(vec![
                        "is not a PNG, a JPEG, a Windows icon or an Apple icon"
                    ])
                ),
                (
                    "german/header_capsule_german.png",
                    Ok("header capsule for german, 920x430 PNG")
                ),
                (
                    "pt_BR/library_header.png",
                    Ok("library header for brazilian, 920x430 PNG")
                ),
            ]
        );
        assert_eq!(too_few_screenshots(&store.files), None);
    }

    #[test]
    fn screenshots_are_too_few_only_when_there_are_some_but_not_five() {
        let screenshot = |stem: String| Checked {
            kept_as: named(&stem),
            name: format!("{stem}.png"),
            found: Err(Vec::new()),
        };
        let some: Vec<Checked> = (1..=4_u8)
            .map(|number| screenshot(format!("screenshot_{number}")))
            .collect();
        assert_eq!(too_few_screenshots(&some), Some(4));
        let enough: Vec<Checked> = (1..=5_u8)
            .map(|number| screenshot(format!("screenshot_{number}")))
            .collect();
        assert_eq!(too_few_screenshots(&enough), None);
        assert_eq!(too_few_screenshots(&[]), None);
        let mut localised = some;
        localised
            .extend((1..=5_u8).map(|number| screenshot(format!("screenshot_{number}_german"))));
        assert_eq!(too_few_screenshots(&localised), Some(4));
    }

    fn jpeg_file(width: u16, height: u16, bytes: usize) -> Vec<u8> {
        let mut file = b"\xff\xd8\xff\xc0\x00\x11\x08".to_vec();
        file.extend_from_slice(&height.to_be_bytes());
        file.extend_from_slice(&width.to_be_bytes());
        file.push(3);
        file.resize(bytes, 0);
        file
    }

    fn community_set() -> Vec<(String, Vec<u8>)> {
        let mut files = vec![("card_logo.png".to_owned(), png_file(206, 44))];
        for card in 1..=5_u8 {
            files.push((
                format!("card_large_{card}.jpg"),
                jpeg_file(1920, 1080, 358_399),
            ));
            files.push((format!("card_small_{card}.png"), png_file(206, 184)));
        }
        for badge in BADGES {
            files.push((format!("badge_{badge}.png"), png_file(80, 80)));
        }
        for emoticon in ["Ale", "bread", "cat_2", "dog", "egg"] {
            files.push((format!("emoticon_{emoticon}_18.png"), png_file(18, 18)));
            files.push((format!("emoticon_{emoticon}_54.png"), png_file(54, 54)));
        }
        for background in ["hall", "cellar", "yard"] {
            files.push((
                format!("profile_background_{background}.jpg"),
                jpeg_file(1920, 1080, 1000),
            ));
        }
        files
    }

    fn checked_folder(files: &[(String, Vec<u8>)]) -> Vec<Checked> {
        let folder = tempfile::tempdir().unwrap();
        for (name, contents) in files {
            fs::write(folder.path().join(name), contents).unwrap();
        }
        check(folder.path()).unwrap().files
    }

    fn refusals(checked: &[Checked]) -> Vec<String> {
        checked
            .iter()
            .filter_map(|file| Some((&file.name, file.found.as_ref().err()?)))
            .flat_map(|(name, problems)| {
                problems
                    .iter()
                    .map(move |problem| format!("{name}: {problem}"))
            })
            .collect()
    }

    #[test]
    fn a_full_set_of_community_art_passes() {
        let checked = checked_folder(&community_set());
        assert_eq!(refusals(&checked), Vec::<String>::new());
        assert_eq!(incomplete_sets(&checked), Vec::<String>::new());
    }

    #[test]
    fn a_large_card_of_the_wrong_size_or_over_the_byte_limit_is_named_with_what_to_do() {
        let checked = checked_folder(&[
            ("card_large_1.jpg".to_owned(), jpeg_file(1280, 720, 1000)),
            (
                "card_large_2.jpg".to_owned(),
                jpeg_file(1920, 1080, 358_400),
            ),
        ]);
        assert_eq!(
            refusals(&checked),
            [
                "card_large_1.jpg: the large card must be 1920x1080, and it is 1280x720. Export \
                 it at 1920x1080",
                "card_large_2.jpg: the large card must be smaller than 350 KB, and it is 350 KB. \
                 Save it at a lower JPEG quality",
            ]
        );
    }

    #[test]
    fn a_card_an_emoticon_a_badge_or_the_logo_that_is_missing_is_named() {
        let mut files = community_set();
        files.retain(|(name, _)| {
            ![
                "card_logo.png",
                "card_small_3.png",
                "badge_foil.png",
                "emoticon_Ale_54.png",
                "profile_background_yard.jpg",
            ]
            .contains(&name.as_str())
        });
        assert_eq!(
            incomplete_sets(&checked_folder(&files)),
            [
                "card_small_3.png is missing. Add the card's small size, 206x184",
                "card_logo.png is missing. Add the game's logo for its cards, 206x44 and \
                 see-through",
                "badge_foil.png is missing. Steamworks takes badge_1 to badge_5 and badge_foil",
                "emoticon_Ale_54.png is missing. Add the emoticon's 54x54 size",
                "Steamworks takes 3 to 10 profile backgrounds, and the folder has 2",
            ]
        );
    }

    #[test]
    fn an_emoticon_named_with_another_character_is_refused() {
        let checked = checked_folder(&[("emoticon_a-b_18.png".to_owned(), png_file(18, 18))]);
        assert_eq!(
            refusals(&checked),
            [
                "emoticon_a-b_18.png: an emoticon's name takes only a-z, A-Z, 0-9 and _. Rename the \
              file"
            ]
        );
    }
}
