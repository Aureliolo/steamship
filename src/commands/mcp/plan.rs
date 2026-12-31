use std::env;
use std::ffi::OsString;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};

use serde_json::Value;
use steamship::cli;
use steamship::mcp::tools::Tool;
use steamship::mcp::{Call, Outcome, State};
use steamship::project::Project;
use steamship::scripts;

pub(crate) struct Job {
    pub tool: Tool,
    pub args: Vec<OsString>,
    pub directory: PathBuf,
    pub json: bool,
    pub log: Option<PathBuf>,
    pub notes: Vec<String>,
    pub full_access: bool,
}

pub(crate) struct Folders {
    allowed: Vec<PathBuf>,
    allow_build: bool,
    full_access: bool,
}

impl Folders {
    pub(crate) fn new(request: &cli::Mcp) -> Result<Self, String> {
        let mut allowed = Vec::new();
        for folder in &request.folders {
            allowed.push(resolved(folder).ok_or_else(|| {
                format!(
                    "{} is no folder. Name a game's folder after mcp",
                    folder.display()
                )
            })?);
        }
        if allowed.is_empty() {
            let named = env::var_os("CLAUDE_PROJECT_DIR").map(PathBuf::from);
            let candidates = named.into_iter().chain(env::current_dir().ok());
            allowed.extend(
                candidates
                    .filter_map(|folder| resolved(&folder))
                    .find(|folder| holds_a_game(folder)),
            );
        }
        Ok(Self {
            allowed,
            allow_build: request.allow_build || request.full_access,
            full_access: request.full_access,
        })
    }

    pub(crate) fn job(&self, call: &Call, log: PathBuf) -> Result<Job, Box<Outcome>> {
        let text = |key: &str| call.arguments.get(key).and_then(Value::as_str);
        let app = call.arguments.get("app").and_then(Value::as_u64);
        let script = match text("script") {
            Some(script) => Some(self.script(script, text("folder"))?),
            None => None,
        };
        let directory = match (&script, text("folder")) {
            (Some(script), None) => self.around(script),
            (_, folder @ Some(_)) => self.folder(folder)?,
            (None, None) => match (call.tool, app) {
                (Tool::Status | Tool::Command, _) | (_, Some(_)) => self.anywhere(),
                _ => self.folder(None)?,
            },
        };
        let flag = |key: &str| call.arguments.get(key).and_then(Value::as_bool) == Some(true);
        let own_languages = call.tool == Tool::Records
            && text("kind") == Some("languages")
            && app.is_none()
            && !flag("compare");
        let app = if own_languages {
            Some(u64::from(own_app(&directory, flag("demo"))?))
        } else {
            app
        };
        let mut job = Job {
            tool: call.tool,
            args: Vec::new(),
            directory,
            json: false,
            log: None,
            notes: Vec::new(),
            full_access: self.full_access,
        };
        self.fill(&mut job, call, app, script, log);
        Ok(job)
    }

    fn fill(
        &self,
        job: &mut Job,
        call: &Call,
        app: Option<u64>,
        script: Option<PathBuf>,
        build_log: PathBuf,
    ) {
        let text = |key: &str| call.arguments.get(key).and_then(Value::as_str);
        let flag = |key: &str| call.arguments.get(key).and_then(Value::as_bool) == Some(true);
        let mut args: Vec<OsString> = Vec::new();
        let mut put = |arg: &str| args.push(OsString::from(arg));
        match call.tool {
            Tool::Status => {
                put("status");
                job.notes.push(self.mode());
                job.notes.push(self.folders_allowed());
            }
            Tool::Check => {
                put("check");
                if flag("scripts_only") {
                    put("--scripts-only");
                }
                if !flag("scripts_only") && script.is_none() && is_game(&job.directory) {
                    put("--for-upload");
                    if let Some(version) = text("version") {
                        put(&format!("--version={version}"));
                    }
                }
                if flag("demo") {
                    put("--demo");
                }
            }
            Tool::Builds => {
                put("builds");
                if flag("demo") {
                    put("--demo");
                }
                if let Some(count) = call.arguments.get("count").and_then(Value::as_u64) {
                    put(&format!("--count={count}"));
                }
                put("--json");
                job.json = true;
            }
            Tool::Records => {
                put(text("kind").unwrap_or_default());
                if flag("compare") {
                    put("--check");
                    if flag("demo") {
                        put("--demo");
                    }
                } else {
                    put("--json");
                    job.json = true;
                }
            }
            Tool::DryRun | Tool::Upload => {
                put("upload");
                if call.tool == Tool::DryRun {
                    put("--dry-run");
                }
                put("--no-default");
                put("--json");
                job.json = true;
                if !self.full_access {
                    put("--inside");
                }
                if flag("demo") {
                    put("--demo");
                }
                if let Some(version) = text("version") {
                    put(&format!("--version={version}"));
                }
                if script.is_none() {
                    if !self.allow_build {
                        put("--refuse-build");
                    }
                    job.log = Some(build_log);
                }
            }
            Tool::Command => {
                let words = call.arguments.get("args").and_then(Value::as_array);
                for word in words.into_iter().flatten().filter_map(Value::as_str) {
                    put(word);
                }
            }
            Tool::RunWait | Tool::RunCancel => {}
        }
        if let Some(app) = app {
            put(&app.to_string());
        }
        args.extend(script.map(OsString::from));
        if let Some(log) = &job.log {
            let mut arg = OsString::from("--build-log=");
            arg.push(log);
            args.push(arg);
        }
        job.args = args;
    }

    fn mode(&self) -> String {
        if self.full_access {
            "mcp mode: full access".to_owned()
        } else if self.allow_build {
            "mcp mode: the test branch, running build commands".to_owned()
        } else {
            "mcp mode: the test branch, running no build command".to_owned()
        }
    }

    fn holds(&self, path: &Path) -> bool {
        self.full_access || self.allowed.iter().any(|folder| path.starts_with(folder))
    }

    fn names(&self) -> Vec<String> {
        self.allowed
            .iter()
            .map(|folder| folder.display().to_string())
            .collect()
    }

    fn folders_allowed(&self) -> String {
        let named = if self.full_access {
            "any".to_owned()
        } else if self.allowed.is_empty() {
            "none".to_owned()
        } else {
            self.names().join(", ")
        };
        format!("Folders allowed: {named}")
    }

    fn outside(&self, path: &Path, add: &Path) -> Box<Outcome> {
        let mut outcome = Outcome::new(
            State::Refused,
            format!(
                "{} is outside the folders allowed. {}",
                path.display(),
                self.folders_allowed()
            ),
        );
        let args: Vec<String> = iter::once("mcp".to_owned())
            .chain(self.names())
            .chain(iter::once(add.display().to_string()))
            .map(|arg| Value::from(arg).to_string())
            .collect();
        outcome.next = Some(format!(
            "Only the person can change this: add the folder in the app's settings beside those \
             already there, such as \"args\": [{}], and restart the app",
            args.join(", ")
        ));
        Box::new(outcome)
    }

    fn folder(&self, given: Option<&str>) -> Result<PathBuf, Box<Outcome>> {
        let folder = match (given, self.allowed.as_slice()) {
            (Some(given), _) => {
                let path = Path::new(given);
                path.is_absolute()
                    .then(|| resolved(path))
                    .flatten()
                    .ok_or_else(|| {
                        refused(format!(
                            "{given} is no folder. Give folder as an absolute path. {}",
                            self.folders_allowed()
                        ))
                    })?
            }
            (None, [only]) => only.clone(),
            (None, []) if self.full_access => self.anywhere(),
            (None, []) => {
                let mut outcome = refused("No folder is allowed".to_owned());
                outcome.next = Some(
                    "Only the person can change this: add the game's folder after mcp in the app's \
                     settings, such as \"args\": [\"mcp\", \"/path/to/game\"], and restart the app"
                        .to_owned(),
                );
                return Err(outcome);
            }
            (None, _) => {
                return Err(refused(format!(
                    "Several folders are allowed. Give folder, one of {}",
                    self.names().join(", ")
                )));
            }
        };
        if !self.holds(&folder) {
            return Err(self.outside(&folder, &folder));
        }
        if let Ok(Some(game)) = Project::find(&folder) {
            let root = resolved(&game.root).unwrap_or(game.root);
            if !self.holds(&root) {
                return Err(self.outside(&root, &root));
            }
        }
        Ok(folder)
    }

    fn script(&self, given: &str, folder: Option<&str>) -> Result<PathBuf, Box<Outcome>> {
        let mut path = PathBuf::from(given);
        if path.is_relative() {
            path = self.folder(folder)?.join(path);
        }
        let path = fs::canonicalize(&path)
            .ok()
            .filter(|path| path.is_file())
            .map(|path| plain(&path))
            .ok_or_else(|| {
                refused(format!(
                    "{given} is no file. Give script as an app build script"
                ))
            })?;
        if self.holds(&path) {
            Ok(path)
        } else {
            let parent = path.parent().unwrap_or(&path);
            let game = Project::find(parent)
                .ok()
                .flatten()
                .and_then(|game| resolved(&game.root));
            Err(self.outside(&path, game.as_deref().unwrap_or(parent)))
        }
    }

    fn around(&self, script: &Path) -> PathBuf {
        let root = Project::find(script.parent().unwrap_or(script))
            .ok()
            .flatten()
            .and_then(|game| resolved(&game.root))
            .filter(|root| self.holds(root));
        root.or_else(|| {
            self.allowed
                .iter()
                .find(|folder| script.starts_with(folder))
                .cloned()
        })
        .unwrap_or_else(|| self.anywhere())
    }

    fn anywhere(&self) -> PathBuf {
        self.allowed
            .first()
            .cloned()
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(env::temp_dir)
    }
}

fn own_app(folder: &Path, demo: bool) -> Result<u32, Box<Outcome>> {
    let game = Project::find(folder).map_err(refused)?.ok_or_else(|| {
        refused(format!(
            "{} holds no game. Give folder as the game's folder, or give app in its place",
            folder.display()
        ))
    })?;
    let game = if demo {
        game.demo().map_err(refused)?
    } else {
        game
    };
    scripts::app_named(&game.script).ok_or_else(|| {
        refused(format!(
            "{} names no app. Set its AppID, or give app in place of folder",
            game.script.display()
        ))
    })
}

fn refused(why: String) -> Box<Outcome> {
    Box::new(Outcome::new(State::Refused, why))
}

fn resolved(folder: &Path) -> Option<PathBuf> {
    fs::canonicalize(folder)
        .ok()
        .filter(|folder| folder.is_dir())
        .map(|folder| plain(&folder))
}

// Windows resolves a link to a \\?\ path, which cmd and many build tools cannot work in.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_str().unwrap_or_default();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.get(1..2) == Some(":") => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

fn is_game(folder: &Path) -> bool {
    !matches!(Project::find(folder), Ok(None))
}

fn holds_a_game(folder: &Path) -> bool {
    match Project::find(folder) {
        Ok(Some(game)) => resolved(&game.root).is_some_and(|root| root == folder),
        Ok(None) => false,
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use steamship::mcp::tools::Tool;
    use steamship::mcp::{Call, Era, Outcome, State};

    use super::{Folders, Job, holds_a_game, plain, resolved};

    fn game() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = resolved(temp.path()).unwrap();
        fs::create_dir_all(root.join("steam")).unwrap();
        fs::write(root.join("steam").join("app_build.vdf"), "").unwrap();
        (temp, root)
    }

    fn planned(
        allowed: &[&Path],
        full_access: bool,
        tool: Tool,
        arguments: &Value,
    ) -> Result<Job, Box<Outcome>> {
        let folders = Folders {
            allowed: allowed.iter().map(|folder| folder.to_path_buf()).collect(),
            allow_build: false,
            full_access,
        };
        let call = Call {
            id: Value::Null,
            era: Era::Modern,
            tool,
            arguments: arguments.as_object().unwrap().clone(),
            progress: None,
        };
        folders.job(&call, PathBuf::from("build.log"))
    }

    #[test]
    fn a_check_asks_what_an_upload_would_only_in_a_games_folder_and_for_the_whole_game() {
        let (_temp, root) = game();
        let empty = tempfile::tempdir().unwrap();
        let elsewhere = resolved(empty.path()).unwrap();
        let checked = |folder: &Path, arguments: &Value| {
            planned(&[folder], false, Tool::Check, arguments)
                .ok()
                .unwrap()
                .args
        };
        assert_eq!(checked(&root, &json!({})), ["check", "--for-upload"]);
        assert_eq!(
            checked(&root, &json!({"scripts_only": true})),
            ["check", "--scripts-only"]
        );
        let script = root.join("steam").join("app_build.vdf");
        assert_eq!(
            checked(&root, &json!({"script": script})),
            ["check".as_ref(), script.as_os_str()]
        );
        assert_eq!(checked(&elsewhere, &json!({})), ["check"]);
    }

    #[test]
    fn a_games_own_languages_are_asked_of_steam_for_its_app_or_its_demos() {
        let (_temp, root) = game();
        let steam = root.join("steam");
        fs::write(
            steam.join("app_build.vdf"),
            "\"AppBuild\" { \"AppID\" \"1000\" }",
        )
        .unwrap();
        fs::create_dir_all(steam.join("demo")).unwrap();
        let demo = steam.join("demo").join("app_build.vdf");
        fs::write(demo, "\"AppBuild\" { \"AppID\" \"2000\" }").unwrap();
        let args = |arguments: Value| {
            planned(&[&root], false, Tool::Records, &arguments)
                .ok()
                .unwrap()
                .args
        };
        assert_eq!(
            args(json!({"kind": "languages"})),
            ["languages", "--json", "1000"]
        );
        assert_eq!(
            args(json!({"kind": "languages", "demo": true})),
            ["languages", "--json", "2000"]
        );
        assert_eq!(
            args(json!({"kind": "languages", "demo": true, "compare": true})),
            ["languages", "--check", "--demo"]
        );
        assert_eq!(
            args(json!({"kind": "languages", "compare": true})),
            ["languages", "--check"]
        );
        assert_eq!(
            args(json!({"kind": "achievements"})),
            ["achievements", "--json"]
        );
    }

    #[test]
    fn languages_of_a_game_that_names_no_app_are_refused_with_what_to_do() {
        let (_temp, root) = game();
        let empty = tempfile::tempdir().unwrap();
        let elsewhere = resolved(empty.path()).unwrap();
        for (folder, said) in [
            (&root, "names no app. Set its AppID"),
            (
                &elsewhere,
                "holds no game. Give folder as the game's folder",
            ),
        ] {
            let refused = planned(
                &[folder],
                false,
                Tool::Records,
                &json!({"kind": "languages"}),
            )
            .err()
            .unwrap();
            assert_eq!(refused.state, State::Refused);
            assert!(refused.summary.contains(said), "{}", refused.summary);
        }
    }

    #[test]
    fn a_demo_and_a_version_reach_the_command_that_takes_them() {
        let (_temp, root) = game();
        let args = |tool, arguments: Value| {
            planned(&[&root], false, tool, &arguments)
                .ok()
                .unwrap()
                .args
        };
        assert_eq!(
            args(Tool::Builds, json!({"demo": true})),
            ["builds", "--demo", "--json"]
        );
        assert_eq!(
            args(Tool::Check, json!({"version": "1.2.0"})),
            ["check", "--for-upload", "--version=1.2.0"]
        );
    }

    #[test]
    fn with_no_folder_allowed_only_what_needs_none_runs_until_full_access() {
        let state = |full_access, tool, arguments: &Value| {
            planned(&[], full_access, tool, arguments)
                .err()
                .map(|refused| refused.state)
        };
        assert_eq!(state(false, Tool::Status, &json!({})), None);
        assert_eq!(state(false, Tool::Builds, &json!({"app": 480_u32})), None);
        assert_eq!(state(false, Tool::Upload, &json!({})), Some(State::Refused));
        assert_eq!(state(true, Tool::Upload, &json!({})), None);
        let refused = planned(&[], false, Tool::Upload, &json!({})).err().unwrap();
        assert_eq!(refused.summary, "No folder is allowed");
        let next = refused.next.unwrap();
        assert!(
            next.starts_with("Only the person can change this"),
            "{next}"
        );
    }

    #[test]
    fn a_script_outside_is_refused_naming_its_games_folder_or_else_its_own() {
        let (_temp, root) = game();
        let loose = tempfile::tempdir().unwrap();
        let lone = resolved(loose.path()).unwrap();
        fs::write(lone.join("app_build.vdf"), "").unwrap();
        let allowed = tempfile::tempdir().unwrap();
        let allowed = resolved(allowed.path()).unwrap();
        for (script, add) in [
            (root.join("steam").join("app_build.vdf"), &root),
            (lone.join("app_build.vdf"), &lone),
        ] {
            let arguments = json!({"script": script});
            let refused = planned(&[&allowed], false, Tool::Check, &arguments)
                .err()
                .unwrap();
            let next = refused.next.unwrap();
            let args = format!(
                "[\"mcp\", {}, {}]",
                Value::from(allowed.to_str().unwrap()),
                Value::from(add.to_str().unwrap())
            );
            assert!(next.contains(&args), "{next}");
        }
    }

    #[test]
    fn only_a_folder_with_a_game_of_its_own_is_allowed_unasked() {
        let (_temp, root) = game();
        assert!(holds_a_game(&root));
        assert!(!holds_a_game(&root.join("steam")));
        let empty = tempfile::tempdir().unwrap();
        assert!(!holds_a_game(&resolved(empty.path()).unwrap()));
    }

    #[test]
    fn a_drives_path_loses_the_prefix_windows_adds_and_a_shares_path_keeps_it() {
        assert_eq!(plain(Path::new(r"\\?\C:\game")), Path::new(r"C:\game"));
        let share = Path::new(r"\\?\UNC\server\game");
        assert_eq!(plain(share), share);
    }
}
