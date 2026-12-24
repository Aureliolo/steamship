use std::error;
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use crate::account::Account;
use crate::calendar;
use crate::digest;
use crate::platform::Platform;
use crate::project::{self, Project};
use crate::scripts;
use crate::steamcmd;
#[cfg(unix)]
use crate::unix as native;
use crate::update;
use crate::vdf;
use crate::webapi;
#[cfg(windows)]
use crate::windows as native;

pub const VARIABLE: &str = "STEAMSHIP_LOGIN";

const PREFIX: &str = "steamship-login-";

const WRITTEN: u64 = 2;

const NEWEST: u64 = 3;

pub const SECRET_LIMIT: usize = 48 * 1024;

pub struct Login {
    account: Account,
    config: Zeroizing<Vec<u8>>,
    packed_on: Option<String>,
}

impl fmt::Debug for Login {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Login").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum Error {
    Unreadable,
    Newer { format: u64 },
    NotSaved { path: PathBuf },
    Io { path: PathBuf, error: io::Error },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => write!(
                formatter,
                "{VARIABLE} does not hold a login packed by steamship ci. Pack the login again \
                 with steamship ci"
            ),
            Self::Newer { format } => write!(
                formatter,
                "{VARIABLE} holds a login packed by a newer steamship, in format {format}. This \
                 steamship reads formats {WRITTEN} and {NEWEST}. Upgrade steamship, or raise the \
                 action's pin, to the release that packed it"
            ),
            Self::NotSaved { path } => {
                write!(formatter, "there is no saved login in {}", path.display())
            }
            Self::Io { path, error } => write!(formatter, "{}: {error}", path.display()),
        }
    }
}

impl error::Error for Error {}

impl Login {
    /// # Errors
    /// When there is none, or it cannot be read.
    pub fn saved(home: &Path, platform: Platform, account: Account) -> Result<Self, Error> {
        let path = steamcmd::saved_login(home, platform);
        match fs::read(&path).map(Zeroizing::new) {
            Ok(config) if !config.is_empty() => Ok(Self {
                account,
                config: Zeroizing::new(without_servers(&config)),
                packed_on: None,
            }),
            Ok(_) => Err(Error::NotSaved { path }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(Error::NotSaved { path }),
            Err(error) => Err(Error::Io { path, error }),
        }
    }

    #[must_use]
    pub fn packed(&self, on: &str) -> Zeroizing<String> {
        let digits = Zeroizing::new(digest::hex(&self.config));
        Zeroizing::new(format!(
            "{PREFIX}{WRITTEN}:{on}:{}:{}",
            self.account.name(),
            *digits
        ))
    }

    /// # Errors
    /// When `text` is not a login packed by [`Login::packed`], or was packed in a newer format.
    pub fn unpack(text: &str) -> Result<Self, Error> {
        let rest = text.trim().strip_prefix(PREFIX).ok_or(Error::Unreadable)?;
        let (number, rest) = rest.split_once(':').ok_or(Error::Unreadable)?;
        match update::number(number).ok_or(Error::Unreadable)? {
            WRITTEN => Self::unpack_by_position(rest),
            NEWEST => Self::unpack_by_name(rest),
            0..WRITTEN => Err(Error::Unreadable),
            format => Err(Error::Newer { format }),
        }
    }

    fn unpack_by_name(fields: &str) -> Result<Self, Error> {
        let mut on = None;
        let mut account = None;
        let mut config = None;
        for field in fields.split(':') {
            let (name, value) = field.split_once('=').ok_or(Error::Unreadable)?;
            let slot = match name {
                "on" => &mut on,
                "account" => &mut account,
                "config" => &mut config,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(Error::Unreadable);
            }
        }
        let on = on.ok_or(Error::Unreadable)?;
        let account = account.ok_or(Error::Unreadable)?;
        let config = config.ok_or(Error::Unreadable)?;
        Self::from_parts(on, account, config)
    }

    fn unpack_by_position(rest: &str) -> Result<Self, Error> {
        let (on, rest) = rest.split_once(':').ok_or(Error::Unreadable)?;
        let (name, digits) = rest.split_once(':').ok_or(Error::Unreadable)?;
        Self::from_parts(on, name, digits)
    }

    fn from_parts(on: &str, name: &str, digits: &str) -> Result<Self, Error> {
        if !is_day(on) {
            return Err(Error::Unreadable);
        }
        let account = Account::parse(name).ok().ok_or(Error::Unreadable)?;
        let config = digest::bytes_from_hex(digits)
            .filter(|config| !config.is_empty())
            .ok_or(Error::Unreadable)?;
        Ok(Self {
            account,
            config: Zeroizing::new(config),
            packed_on: Some(on.to_owned()),
        })
    }

    #[must_use]
    pub const fn account(&self) -> &Account {
        &self.account
    }

    #[must_use]
    pub fn packed_on(&self) -> Option<&str> {
        self.packed_on.as_deref()
    }

    /// # Errors
    /// When the file or its folder cannot be written.
    pub fn restore(&self, home: &Path, platform: Platform) -> Result<PathBuf, Error> {
        let path = steamcmd::saved_login(home, platform);
        let at = |error| Error::Io {
            path: path.clone(),
            error,
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(at)?;
        }
        write_private(&path, &self.config).map_err(at)?;
        Ok(path)
    }
}

#[must_use]
pub fn without_servers(config: &[u8]) -> Vec<u8> {
    let Ok(text) = str::from_utf8(config) else {
        return config.to_vec();
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(start) = lines
        .iter()
        .position(|line| line.trim() == "\"CMWebSocket\"")
    else {
        return config.to_vec();
    };
    let mut depth = 0_usize;
    for (index, line) in lines.iter().enumerate().skip(start.saturating_add(1)) {
        match line.trim() {
            "{" => depth = depth.saturating_add(1),
            "}" if depth > 1 => depth = depth.saturating_sub(1),
            "}" if depth == 1 => {
                let kept = lines
                    .iter()
                    .take(start)
                    .chain(lines.iter().skip(index.saturating_add(1)));
                return kept.copied().collect::<String>().into_bytes();
            }
            _ if depth == 0 => return config.to_vec(),
            _ => {}
        }
    }
    config.to_vec()
}

fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.char_indices().all(|(at, character)| {
            if at == 4 || at == 7 {
                character == '-'
            } else {
                character.is_ascii_digit()
            }
        })
}

#[must_use]
pub fn day(seconds: u64) -> String {
    let (year, month, day) = calendar::date(seconds);
    format!("{year:04}-{month:02}-{day:02}")
}

/// # Errors
/// When the file cannot be written.
pub fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    native::create_private(path)?.write_all(contents)
}

#[must_use]
pub fn secret_name(name: &str) -> bool {
    name.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && name
            .bytes()
            .next()
            .is_some_and(|first| !first.is_ascii_digit())
        && !name.to_ascii_uppercase().starts_with("GITHUB_")
}

#[must_use]
pub fn github_repository(url: &str) -> Option<String> {
    let url = url.trim();
    let path = [
        "https://github.com/",
        "ssh://git@github.com/",
        "git@github.com:",
    ]
    .iter()
    .find_map(|prefix| url.strip_prefix(prefix))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let fine = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (fine(owner) && fine(name)).then(|| format!("{owner}/{name}"))
}

const DEEPEST: usize = 8;

const LARGEST: u64 = 1 << 20;

const SKIPPED: [&str; 2] = ["target", "node_modules"];

/// # Errors
/// When `root` itself cannot be read.
pub fn app_scripts(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root)? {
        look(&entry?, 0, &mut found);
    }
    found.sort();
    Ok(found)
}

fn look(entry: &fs::DirEntry, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(kind) = entry.file_type() else {
        return;
    };
    let name = entry.file_name();
    let name = name.to_string_lossy();
    let path = entry.path();
    if kind.is_dir() {
        if depth < DEEPEST && !name.starts_with('.') && !SKIPPED.contains(&name.as_ref()) {
            for inner in fs::read_dir(&path).into_iter().flatten().flatten() {
                look(&inner, depth.saturating_add(1), found);
            }
        }
        return;
    }
    let script = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("vdf"))
        && entry
            .metadata()
            .is_ok_and(|metadata| metadata.len() <= LARGEST)
        && is_app_script(&path);
    if script {
        found.push(path);
    }
}

fn is_app_script(path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| vdf::parse(&text).ok())
        .is_some_and(|document| document.block("AppBuild").is_some())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Uploads {
    Script,
    Unfit(String),
    Game {
        version_from_ref: bool,
        web_api_key: bool,
    },
}

#[must_use]
pub fn uploads(root: Option<&Path>, script: &Path, running: &str) -> Uploads {
    game_uploads(root, script, running).unwrap_or_else(Uploads::Unfit)
}

fn game_uploads(root: Option<&Path>, script: &Path, running: &str) -> Result<Uploads, String> {
    // The action runs at the repository's root, so only a game there is found without a script.
    let Some(game) = root
        .map(Project::find)
        .transpose()?
        .flatten()
        .filter(|game| Some(game.root.as_path()) == root && same_file(&game.script, script))
    else {
        return Ok(Uploads::Script);
    };
    game.pinned(running)?;
    let set_live = scripts::load(&game.script)
        .map_err(|problems| {
            let said: Vec<String> = problems.iter().map(ToString::to_string).collect();
            said.join(", ")
        })?
        .set_live;
    if let Err(why) = game.live_on(set_live.as_deref()) {
        return Ok(Uploads::Unfit(why));
    }
    let records = !game.records(project::ACHIEVEMENTS)?.is_empty()
        || !game.records(project::LEADERBOARDS)?.is_empty();
    Ok(Uploads::Game {
        version_from_ref: game.version().is_err(),
        web_api_key: records || !game.released || game.green.is_some(),
    })
}

fn same_file(one: &Path, other: &Path) -> bool {
    matches!((fs::canonicalize(one), fs::canonicalize(other)), (Ok(one), Ok(other)) if one == other)
}

#[must_use]
pub fn step(script: &str, uploads: &Uploads, pinned: &str, release: &str, secret: &str) -> String {
    let (app, version, key) = match uploads {
        Uploads::Script | Uploads::Unfit(_) => (true, true, false),
        &Uploads::Game {
            version_from_ref,
            web_api_key,
        } => (false, version_from_ref, web_api_key),
    };
    let mut inputs = Vec::new();
    if app {
        inputs.push(format!("app: {script}"));
    }
    if version {
        inputs.push("version: ${{ github.ref_name }}".to_owned());
    }
    inputs.push(format!("login: ${{{{ secrets.{secret} }}}}"));
    if key {
        inputs.push(format!("web-api-key: ${{{{ secrets.{} }}}}", webapi::KEY));
    }
    format!(
        "      - name: Upload to Steam\n        \
         uses: Aureliolo/steamship@{pinned} # {release}\n        \
         with:\n          \
         {}\n",
        inputs.join("\n          ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026-09-28";

    fn login() -> Login {
        Login {
            account: Account::parse("build_bot").unwrap(),
            config: Zeroizing::new(b"\"token\" \"a_saved_login_token\"\n".to_vec()),
            packed_on: None,
        }
    }

    #[test]
    fn a_packed_login_unpacks_to_the_same_account_file_and_day() {
        let packed = login().packed(DAY);
        assert!(
            packed.starts_with("steamship-login-2:2026-09-28:build_bot:"),
            "{}",
            *packed
        );
        assert!(
            !packed.contains("a_saved_login_token"),
            "the file is not readable in it"
        );
        let unpacked = Login::unpack(&format!("  {}\n", *packed)).unwrap();
        assert_eq!(unpacked.account().name(), "build_bot");
        assert_eq!(*unpacked.config, *login().config);
        assert_eq!(unpacked.packed_on(), Some(DAY));
        assert_eq!(login().packed_on(), None);
    }

    #[test]
    fn only_a_login_packed_by_steamship_unpacks_and_none_of_another_is_repeated() {
        let packed = login().packed(DAY);
        let digits = packed.rsplit(':').next().unwrap();
        for wrong in [
            String::new(),
            format!("steamship-login-3:{DAY}:build_bot:{digits}"),
            format!("steamship-login-2:build_bot:{digits}"),
            format!("steamship-login-2:2026-9-28:build_bot:{digits}"),
            format!("steamship-login-2:2026-09-2x:build_bot:{digits}"),
            format!("steamship-login-2:2026_09_28:build_bot:{digits}"),
            format!("steamship-login-2:{DAY}:{digits}"),
            format!("steamship-login-1:build_bot:{digits}"),
            format!("steamship-login-1:{DAY}:build_bot:{digits}"),
            format!("steamship-login-2:{DAY}:+quit:{digits}"),
            format!("steamship-login-2:{DAY}:build_bot:"),
            format!("steamship-login-2:{DAY}:build_bot:0"),
            format!("steamship-login-2:{DAY}:build_bot:zz"),
        ] {
            let error = Login::unpack(&wrong).unwrap_err();
            assert!(matches!(error, Error::Unreadable), "{wrong}");
            assert_eq!(
                error.to_string(),
                "STEAMSHIP_LOGIN does not hold a login packed by steamship ci. Pack the login \
                 again with steamship ci"
            );
        }
    }

    fn digits() -> String {
        digest::hex(&login().config)
    }

    #[test]
    fn a_login_of_a_newer_format_is_named_as_newer() {
        for (text, expected) in [
            ("steamship-login-4:x", 4_u64),
            ("steamship-login-12:on=2026-01-01", 12_u64),
        ] {
            let error = Login::unpack(text).unwrap_err();
            assert!(
                matches!(error, Error::Newer { format } if format == expected),
                "{text}"
            );
            assert_eq!(
                error.to_string(),
                format!(
                    "STEAMSHIP_LOGIN holds a login packed by a newer steamship, in format \
                     {expected}. This steamship reads formats 2 and 3. Upgrade steamship, or \
                     raise the action's pin, to the release that packed it"
                )
            );
        }
    }

    #[test]
    fn format_3_is_read_by_name_in_any_order_and_unknown_fields_are_skipped() {
        let digits = digits();
        let by_position =
            Login::unpack(&format!("steamship-login-2:{DAY}:build_bot:{digits}")).unwrap();
        let by_name = Login::unpack(&format!(
            "steamship-login-3:config={digits}:later=1:account=build_bot:on={DAY}"
        ))
        .unwrap();
        assert_eq!(by_name.account().name(), by_position.account().name());
        assert_eq!(*by_name.config, *by_position.config);
        assert_eq!(by_name.packed_on(), Some(DAY));
    }

    #[test]
    fn format_3_without_a_needed_field_or_with_one_twice_is_unreadable() {
        let digits = digits();
        for wrong in [
            format!("steamship-login-3:on={DAY}:account=build_bot"),
            format!("steamship-login-3:account=build_bot:config={digits}"),
            format!("steamship-login-3:on={DAY}:config={digits}"),
            format!("steamship-login-3:on={DAY}:account=build_bot:account=other:config={digits}"),
            format!("steamship-login-3:on={DAY}:on={DAY}:account=build_bot:config={digits}"),
            format!("steamship-login-3:on={DAY}:account=build_bot:config={digits}:config={digits}"),
            format!("steamship-login-3:on={DAY}:account=build_bot:config={digits}:stray"),
            format!("steamship-login-3:on={DAY}:account=build_bot:config={digits}:account=a=b"),
            format!("steamship-login-3:on={DAY}:account=build_bot:config="),
            format!("steamship-login-3:on=2026-9-28:account=build_bot:config={digits}"),
            format!("steamship-login-3:on={DAY}:account=+quit:config={digits}"),
        ] {
            let error = Login::unpack(&wrong).unwrap_err();
            assert!(matches!(error, Error::Unreadable), "{wrong}");
            let shown = error.to_string();
            assert!(!shown.contains("build_bot") && !shown.contains(&digits));
        }
    }

    #[test]
    fn a_tag_with_no_number_or_an_older_one_is_unreadable() {
        let thirty = "9".repeat(30);
        for wrong in [
            "steamship-login-:x".to_owned(),
            "steamship-login-1:x".to_owned(),
            "steamship-login-0:x".to_owned(),
            "steamship-login-x:y".to_owned(),
            "steamship-login-+4:x".to_owned(),
            "steamship-login-4".to_owned(),
            format!("steamship-login-{thirty}:x"),
        ] {
            let error = Login::unpack(&wrong).unwrap_err();
            assert!(matches!(error, Error::Unreadable), "{wrong}");
        }
    }

    #[test]
    fn a_number_is_read_as_a_number() {
        let digits = digits();
        let padded =
            Login::unpack(&format!("steamship-login-02:{DAY}:build_bot:{digits}")).unwrap();
        assert_eq!(padded.account().name(), "build_bot");
        assert_eq!(*padded.config, *login().config);
        let padded_three = Login::unpack(&format!(
            "steamship-login-03:on={DAY}:account=build_bot:config={digits}"
        ))
        .unwrap();
        assert_eq!(padded_three.packed_on(), Some(DAY));
        let error = Login::unpack("steamship-login-99999999999:x").unwrap_err();
        assert!(
            matches!(
                error,
                Error::Newer {
                    format: 99_999_999_999
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn a_format_3_value_may_hold_an_equals_sign() {
        let digits = digits();
        let plain = Login::unpack(&format!(
            "steamship-login-3:on={DAY}:account=build_bot:config={digits}"
        ))
        .unwrap();
        let with_equals = Login::unpack(&format!(
            "steamship-login-3:on={DAY}:later=a=b:account=build_bot:config={digits}"
        ))
        .unwrap();
        assert_eq!(with_equals.account().name(), plain.account().name());
        assert_eq!(*with_equals.config, *plain.config);
        assert_eq!(with_equals.packed_on(), plain.packed_on());
    }

    #[test]
    fn a_login_is_never_shown_by_debug() {
        assert_eq!(format!("{:?}", login()), "Login { .. }");
    }

    #[test]
    fn a_login_is_restored_where_steamcmd_looks_on_each_system_and_read_back() {
        for platform in [Platform::Windows, Platform::Linux, Platform::MacOs] {
            let home = tempfile::tempdir().unwrap();
            let path = login().restore(home.path(), platform).unwrap();
            assert_eq!(path, steamcmd::saved_login(home.path(), platform));
            assert_eq!(fs::read(&path).unwrap(), *login().config);
            let saved =
                Login::saved(home.path(), platform, Account::parse("build_bot").unwrap()).unwrap();
            assert_eq!(*saved.packed(DAY), *login().packed(DAY));
        }
    }

    #[test]
    fn a_restored_login_replaces_the_one_there() {
        let home = tempfile::tempdir().unwrap();
        let path = steamcmd::saved_login(home.path(), Platform::Linux);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "an older, longer login than the one restored over it",
        )
        .unwrap();
        drop(login().restore(home.path(), Platform::Linux).unwrap());
        assert_eq!(fs::read(&path).unwrap(), *login().config);
    }

    #[cfg(unix)]
    #[test]
    fn a_restored_login_is_readable_by_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt as _;

        let home = tempfile::tempdir().unwrap();
        let path = steamcmd::saved_login(home.path(), Platform::Linux);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        drop(login().restore(home.path(), Platform::Linux).unwrap());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn no_saved_login_or_an_empty_one_is_not_packed() {
        let home = tempfile::tempdir().unwrap();
        let account = || Account::parse("build_bot").unwrap();
        let missing = Login::saved(home.path(), Platform::Linux, account()).unwrap_err();
        let path = steamcmd::saved_login(home.path(), Platform::Linux);
        assert_eq!(
            missing.to_string(),
            format!("there is no saved login in {}", path.display())
        );
        fs::create_dir_all(&path).unwrap();
        let unreadable = Login::saved(home.path(), Platform::Linux, account()).unwrap_err();
        assert!(matches!(unreadable, Error::Io { .. }), "{unreadable}");
        assert!(
            unreadable
                .to_string()
                .starts_with(&format!("{}: ", path.display())),
            "{unreadable}"
        );
        fs::remove_dir(&path).unwrap();
        fs::write(&path, "").unwrap();
        let empty = Login::saved(home.path(), Platform::Linux, account()).unwrap_err();
        assert!(matches!(empty, Error::NotSaved { .. }), "{empty}");
    }

    const CONFIG: &str = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"AutoUpdateWindowEnabled\"\t\t\"0\"\n\t\t\t\t\"CMWebSocket\"\n\t\t\t\t{\n\t\t\t\t\t\"cmp1.steamserver.net:443\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"dc\"\t\t\"fra\"\n\t\t\t\t\t}\n\t\t\t\t\t\"cmp2.steamserver.net:27018\"\n\t\t\t\t\t{\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t\t\"MTBF\"\t\t\"123\"\n\t\t\t\t\"ConnectCache\"\n\t\t\t\t{\n\t\t\t\t\t\"1a2b3c\"\t\t\"a_saved_login_token\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

    #[test]
    fn a_saved_login_is_packed_without_the_servers_steamcmd_reached() {
        let kept = String::from_utf8(without_servers(CONFIG.as_bytes())).unwrap();
        assert_eq!(
            kept,
            CONFIG.replace(
                "\t\t\t\t\"CMWebSocket\"\n\t\t\t\t{\n\t\t\t\t\t\"cmp1.steamserver.net:443\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"dc\"\t\t\"fra\"\n\t\t\t\t\t}\n\t\t\t\t\t\"cmp2.steamserver.net:27018\"\n\t\t\t\t\t{\n\t\t\t\t\t}\n\t\t\t\t}\n",
                ""
            )
        );
        let home = tempfile::tempdir().unwrap();
        let path = steamcmd::saved_login(home.path(), Platform::Linux);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, CONFIG).unwrap();
        let saved = Login::saved(
            home.path(),
            Platform::Linux,
            Account::parse("build_bot").unwrap(),
        )
        .unwrap();
        assert_eq!(*saved.config, kept.into_bytes());
    }

    #[test]
    fn a_file_not_laid_out_as_steamcmd_lays_it_out_is_packed_whole() {
        for config in [
            b"\"Steam\"\n{\n\t\"ConnectCache\"\n\t{\n\t}\n}\n".as_slice(),
            b"\"CMWebSocket\"\t\t\"a value, not a block\"\n\"MTBF\"\t\t\"1\"\n",
            b"\"CMWebSocket\"\n\"MTBF\"\t\t\"1\"\n{\n}\n",
            b"\"CMWebSocket\"\n{\n\t\"never closed\"\n\t{\n\t}\n",
            b"\"CMWebSocket\"\n}\n\"MTBF\"\t\t\"1\"\n",
            b"\"CMWebSocket\"\n{\n}\n\xff",
        ] {
            assert_eq!(without_servers(config), config, "{}", config.escape_ascii());
        }
    }

    #[test]
    fn a_day_is_written_as_iso_8601_in_utc() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(1_790_581_931), "2026-09-28");
        assert!(is_day(&day(1_790_581_931)));
        for wrong in [
            "",
            "2026-09-2",
            "2026-09-280",
            "2026/09/28",
            "20260-9-28",
            "2026-09-2\u{668}",
        ] {
            assert!(!is_day(wrong), "{wrong}");
        }
    }

    #[test]
    fn names_a_secret_only_as_github_allows() {
        for good in ["STEAMSHIP_LOGIN", "steam_login_2", "_X"] {
            assert!(secret_name(good), "{good}");
        }
        for bad in [
            "",
            "2FA",
            "GITHUB_TOKEN",
            "github_x",
            "A-B",
            "A B",
            "A\u{e9}",
        ] {
            assert!(!secret_name(bad), "{bad}");
        }
    }

    #[test]
    fn reads_the_repository_from_every_way_github_is_cloned() {
        for url in [
            "https://github.com/Aureliolo/falcon-ridge-overseer",
            "https://github.com/Aureliolo/falcon-ridge-overseer.git",
            "https://github.com/Aureliolo/falcon-ridge-overseer/",
            "git@github.com:Aureliolo/falcon-ridge-overseer.git",
            "ssh://git@github.com/Aureliolo/falcon-ridge-overseer.git\n",
        ] {
            assert_eq!(
                github_repository(url).as_deref(),
                Some("Aureliolo/falcon-ridge-overseer"),
                "{url}"
            );
        }
        for url in [
            "https://gitlab.com/a/b",
            "https://github.com/a",
            "https://github.com/a/b/c",
            "https://github.com//b",
            "https://github.com/a/b c",
            "C:/Users/a/b",
        ] {
            assert_eq!(github_repository(url), None, "{url}");
        }
    }

    #[test]
    fn finds_app_build_scripts_by_what_they_hold() {
        let root = tempfile::tempdir().unwrap();
        let put = |relative: &str, text: &str| {
            let path = root.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let app = r#""AppBuild" { "AppID" "1000" }"#;
        put("steam/app_build.vdf", app);
        put("deploy/Other.VDF", r#""appbuild" { "AppID" "1001" }"#);
        put(
            "steam/depot_build.vdf",
            r#""DepotBuild" { "DepotID" "1001" }"#,
        );
        put("steam/broken.vdf", "\"AppBuild\" {");
        put("steam/app_build.txt", app);
        put(".hidden/app_build.vdf", app);
        put("target/app_build.vdf", app);
        put("node_modules/x/app_build.vdf", app);
        put("a/b/c/d/e/f/g/h/i/app_build.vdf", app);
        put("a/b/c/d/e/f/g/h/app_build.vdf", app);
        let found: Vec<PathBuf> = app_scripts(root.path())
            .unwrap()
            .iter()
            .map(|path| path.strip_prefix(root.path()).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            found,
            [
                Path::new("a/b/c/d/e/f/g/h/app_build.vdf").to_path_buf(),
                Path::new("deploy/Other.VDF").to_path_buf(),
                Path::new("steam/app_build.vdf").to_path_buf(),
            ]
            .map(|path| path.components().collect::<PathBuf>())
        );
        drop(app_scripts(&root.path().join("missing")).unwrap_err());
    }

    #[test]
    fn the_step_pins_the_action_by_commit_and_takes_the_login_from_the_secret() {
        let step = step(
            "steam/app_build.vdf",
            &Uploads::Script,
            "0123abcd",
            "v0.4.0",
            "STEAMSHIP_LOGIN",
        );
        assert_eq!(
            step,
            "      - name: Upload to Steam\n        \
             uses: Aureliolo/steamship@0123abcd # v0.4.0\n        \
             with:\n          \
             app: steam/app_build.vdf\n          \
             version: ${{ github.ref_name }}\n          \
             login: ${{ secrets.STEAMSHIP_LOGIN }}\n"
        );
    }

    fn game(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let app = r#""AppBuild" { "AppID" "480" "ContentRoot" ".." "SetLive" "testing"
            "Depots" { "481" "depot.vdf" } }"#;
        let depot = r#""DepotBuild" { "DepotID" "481"
            "FileMapping" { "LocalPath" "*" "DepotPath" "." } }"#;
        let laid_out = [("steam/app_build.vdf", app), ("steam/depot.vdf", depot)];
        for (relative, text) in laid_out.iter().chain(files) {
            let path = root.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let script = root.path().join("steam/app_build.vdf");
        (root, script)
    }

    fn shown(files: &[(&str, &str)]) -> String {
        let (root, script) = game(files);
        let uploads = uploads(Some(root.path()), &script, "1.0.0");
        step(
            "steam/app_build.vdf",
            &uploads,
            "0123abcd",
            "v1.0.0",
            "STEAMSHIP_LOGIN",
        )
    }

    const WITH: &str = "      - name: Upload to Steam\n        \
                        uses: Aureliolo/steamship@0123abcd # v1.0.0\n        \
                        with:\n";

    #[test]
    fn a_game_folder_s_step_gives_no_script_and_no_version_it_can_read() {
        let step = shown(&[
            ("steamship.toml", "released = true\n"),
            ("CHANGES.md", "## 1.2.0\n"),
        ]);
        assert_eq!(
            step,
            format!("{WITH}          login: ${{{{ secrets.STEAMSHIP_LOGIN }}}}\n")
        );
    }

    #[test]
    fn a_game_folder_with_no_version_of_its_own_takes_the_ref_s_name() {
        let step = shown(&[("steamship.toml", "released = true\n")]);
        assert_eq!(
            step,
            format!(
                "{WITH}          version: ${{{{ github.ref_name }}}}\n          \
                 login: ${{{{ secrets.STEAMSHIP_LOGIN }}}}\n"
            )
        );
    }

    #[test]
    fn a_game_whose_upload_needs_the_publisher_key_gets_its_line() {
        let board = (
            "mods/base/data/boards.json",
            r#"[{ "type": "leaderboard", "id": "fastest" }]"#,
        );
        let released = ("steamship.toml", "released = true\n");
        let green = ("steamship.toml", "released = true\ngreen = \"green\"\n");
        for files in [vec![], vec![released, board], vec![green]] {
            let step = shown(&files);
            assert!(
                step.ends_with("web-api-key: ${{ secrets.STEAMSHIP_WEB_API_KEY }}\n"),
                "{step}"
            );
        }
    }

    #[test]
    fn a_script_the_game_folder_does_not_ship_keeps_the_script_form() {
        let other = r#""AppBuild" { "AppID" "480" "SetLive" "testing" }"#;
        let (root, script) = game(&[("tools/app_build.vdf", other)]);
        let beside = root.path().join("tools/app_build.vdf");
        assert_eq!(
            uploads(Some(root.path()), &beside, "1.0.0"),
            Uploads::Script
        );
        assert_eq!(uploads(None, &script, "1.0.0"), Uploads::Script);
        let lone = tempfile::tempdir().unwrap();
        fs::write(lone.path().join("app.vdf"), other).unwrap();
        assert_eq!(
            uploads(Some(lone.path()), &lone.path().join("app.vdf"), "1.0.0"),
            Uploads::Script
        );
    }

    #[test]
    fn a_script_a_game_upload_would_refuse_keeps_the_script_form_and_says_why() {
        for (settings, said) in [
            ("branch = \"beta\"\n", "sets testing live"),
            ("steamship = \"0.9.0\"\n", "0.9.0"),
            ("no_such_setting = 1\n", "no_such_setting"),
        ] {
            let (root, script) = game(&[("steamship.toml", settings)]);
            let uploads = uploads(Some(root.path()), &script, "1.0.0");
            assert!(
                matches!(&uploads, Uploads::Unfit(why) if why.contains(said)),
                "{uploads:?}"
            );
        }
    }

    #[test]
    fn every_input_a_step_gives_is_one_the_action_has() {
        let action = include_str!("../action.yml").replace('\r', "");
        for step in [
            step("a.vdf", &Uploads::Script, "0123abcd", "v1.0.0", "LOGIN"),
            shown(&[]),
        ] {
            let (_, inputs) = step.split_once("with:\n").unwrap();
            for line in inputs.lines() {
                let (name, _) = line.trim().split_once(':').unwrap();
                assert!(action.contains(&format!("\n  {name}:\n")), "{name}");
            }
        }
    }
}
