use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use steamship::cli;
use steamship::mcp::tools::{FULL_ACCESS_HINT, Tool};
use steamship::mcp::{Call, Outcome, State};
use steamship::project::Project;

pub(crate) struct Job {
    pub tool: Tool,
    pub args: Vec<OsString>,
    pub directory: PathBuf,
    pub json: bool,
    pub log: Option<PathBuf>,
    pub notes: Vec<String>,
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
        let mut job = Job {
            tool: call.tool,
            args: Vec::new(),
            directory,
            json: false,
            log: None,
            notes: Vec::new(),
        };
        self.fill(&mut job, call, script, log);
        Ok(job)
    }

    fn fill(&self, job: &mut Job, call: &Call, script: Option<PathBuf>, build_log: PathBuf) {
        let text = |key: &str| call.arguments.get(key).and_then(Value::as_str);
        let flag = |key: &str| call.arguments.get(key).and_then(Value::as_bool) == Some(true);
        let mut args: Vec<OsString> = Vec::new();
        let mut put = |arg: &str| args.push(OsString::from(arg));
        match call.tool {
            Tool::Status => {
                put("status");
                job.notes.push(self.mode());
            }
            Tool::Check => {
                put("check");
                if flag("scripts_only") {
                    put("--scripts-only");
                }
                if !flag("scripts_only") && script.is_none() && is_game(&job.directory) {
                    put("--for-upload");
                }
                if flag("demo") {
                    put("--demo");
                }
            }
            Tool::Builds => {
                put("builds");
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
        if let Some(app) = call.arguments.get("app").and_then(Value::as_u64) {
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

    fn outside(path: &Path) -> Box<Outcome> {
        let mut outcome = Outcome::new(
            State::Refused,
            format!("{} is outside the folders allowed", path.display()),
        );
        outcome.next = Some(format!(
            "Add the game's folder after mcp in the app's settings, such as \"args\": \
             [\"mcp\", {}], and restart the app",
            Value::from(path.display().to_string())
        ));
        outcome.report = vec![FULL_ACCESS_HINT.to_owned()];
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
                            "{given} is no folder. Give folder as an absolute path"
                        ))
                    })?
            }
            (None, [only]) => only.clone(),
            (None, []) if self.full_access => self.anywhere(),
            (None, []) => {
                return Err(refused(
                    "No folder is allowed. Add the game's folder after mcp in the app's \
                     settings, such as \"args\": [\"mcp\", \"/path/to/game\"], and restart the app"
                        .to_owned(),
                ));
            }
            (None, several) => {
                let names: Vec<String> = several
                    .iter()
                    .map(|folder| folder.display().to_string())
                    .collect();
                return Err(refused(format!(
                    "Several folders are allowed. Give folder, one of {}",
                    names.join(", ")
                )));
            }
        };
        if !self.holds(&folder) {
            return Err(Self::outside(&folder));
        }
        if let Ok(Some(game)) = Project::find(&folder) {
            let root = resolved(&game.root).unwrap_or(game.root);
            if !self.holds(&root) {
                return Err(Self::outside(&root));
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
            Err(Self::outside(&path))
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
        assert!(
            refused.summary.starts_with("No folder is allowed"),
            "{}",
            refused.summary
        );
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
