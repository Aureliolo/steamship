//! A game's folder of scripts and content, at a path with spaces and brackets the way a Steam
//! library's or a build worktree's can have.

use std::fs;
use std::path::PathBuf;

#[derive(Debug)]
pub struct Project {
    pub temp: tempfile::TempDir,
    pub root: PathBuf,
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

impl Project {
    /// # Panics
    ///
    /// Fails the test.
    #[must_use]
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("gate (x86) 1a2b");
        fs::create_dir_all(&root).unwrap();
        Self { temp, root }
    }

    /// # Panics
    ///
    /// Fails the test.
    #[must_use]
    pub fn file(&self, relative: &str, contents: &[u8]) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }

    pub fn put(&self, relative: &str, contents: &[u8]) {
        drop(self.file(relative, contents));
    }

    #[must_use]
    pub fn shipping(app_extra: &str) -> (Self, PathBuf) {
        let project = Self::new();
        project.put("export/windows/game.exe", b"MZ");
        project.put("export/windows/game.pck", b"pack");
        project.put("export/windows/game.pdb", b"symbols");
        project.put("export/linux/game.x86_64", b"not really elf");
        project.put("export/linux/data/game.pck", b"pack");
        project.put(
            "steam/depot_windows.vdf",
            br#""DepotBuild"
{
	"DepotID" "1001"
	"FileMapping" { "LocalPath" "windows\*" "DepotPath" "." "Recursive" "1" }
	"FileExclusion" "*.pdb"
}
"#,
        );
        project.put(
            "steam/depot_linux.vdf",
            br#""DepotBuild"
{
	"DepotID" "1002"
	"FileMapping" { "LocalPath" "linux\*" "DepotPath" "." "Recursive" "1" }
}
"#,
        );
        let app = project.file(
            "steam/app_build.vdf",
            format!(
                r#""AppBuild"
{{
	"AppID" "1000"
	"ContentRoot" "..\export\"
	"SetLive" "testing"
	{app_extra}
	"Depots"
	{{
		"1001" "depot_windows.vdf"
		"1002" "depot_linux.vdf"
	}}
}}
"#
            )
            .as_bytes(),
        );
        (project, app)
    }
}
