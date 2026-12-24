use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const LOG: &str = "cloud_log.txt";
const MARKER: &str = "steam_autocloud.vdf";
const MOVED: &str = "] AutoCloud saved (move) ";
const FOUND: &str = "] AutoCloud found files for previous user ";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PutBack {
    pub files: usize,
    pub left: Vec<String>,
}

#[must_use]
pub fn put_back(added: &[(String, Vec<u8>)]) -> PutBack {
    let mut done = PutBack::default();
    let mut owners = Vec::new();
    for (_, log) in added.iter().filter(|(name, _)| name == LOG) {
        for line in String::from_utf8_lossy(log).lines() {
            if let Some((file, held)) = moved(line) {
                match returned(&file, &held) {
                    Ok(()) => done.files = done.files.saturating_add(1),
                    Err(why) => done.left.push(why),
                }
            }
            owners.extend(owner(line));
        }
    }
    for (account, folder) in owners {
        let marker = folder.join(MARKER);
        let text = format!("\"{MARKER}\"\n{{\n\t\"accountid\"\t\t\"{account}\"\n}}\n");
        if let Err(error) = fs::write(&marker, text) {
            done.left.push(format!(
                "{}: {error}. Set its \"accountid\" to \"{account}\" before the game next starts",
                marker.display()
            ));
        }
    }
    done
}

fn moved(line: &str) -> Option<(PathBuf, PathBuf)> {
    let (_, paths) = line.split_once(MOVED)?;
    paths
        .match_indices(" to ")
        .filter_map(|(at, between)| {
            let file = paths.get(..at)?;
            let held = paths.get(at..)?.strip_prefix(between)?;
            Some((PathBuf::from(file), PathBuf::from(held)))
        })
        .find(|(_, held)| held.is_absolute())
}

fn owner(line: &str) -> Option<(u32, PathBuf)> {
    let (account, folder) = line.split_once(FOUND)?.1.split_once(" in root ")?;
    Some((account.parse().ok()?, PathBuf::from(folder)))
}

fn returned(file: &Path, held: &Path) -> Result<(), String> {
    if fs::symlink_metadata(file).is_ok() {
        return Err(format!(
            "{} is there again, so the one steamcmd moved stays at {}",
            file.display(),
            held.display()
        ));
    }
    carried(file, held).map_err(|error| {
        format!(
            "{}: {error}. steamcmd moved it to {}. Move it back before the game next starts",
            file.display(),
            held.display()
        )
    })
}

fn carried(file: &Path, held: &Path) -> io::Result<()> {
    file.parent().map_or(Ok(()), fs::create_dir_all)?;
    // A rename cannot cross drives, and a game's saves may be on another one.
    fs::rename(held, file).or_else(|_| {
        let _: u64 = fs::copy(held, file)?;
        fs::remove_file(held)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::{self, Write as _};

    const AT: &str = "[2026-12-24 07:00:07] [AppID 480]";

    struct Moved {
        folder: tempfile::TempDir,
        saves: PathBuf,
        held: PathBuf,
    }

    impl Moved {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let saves = folder.path().join("Back to Space");
            let held = folder.path().join("userdata/12345/480/ac");
            fs::create_dir_all(&saves).unwrap();
            fs::create_dir_all(held.join("slots")).unwrap();
            fs::write(saves.join(MARKER), "the build account's").unwrap();
            fs::write(held.join("one.save"), "one").unwrap();
            fs::write(held.join("slots/two.save"), "two").unwrap();
            Self {
                folder,
                saves,
                held,
            }
        }

        fn log(&self) -> Vec<(String, Vec<u8>)> {
            let saves = self.saves.display();
            let mut log = format!(
                "{AT} AutoCloud checking local state for user 67890\r\n\
                 {AT} AutoCloud found files for previous user 12345 in root {saves}\r\n"
            );
            for name in ["one.save", "slots/two.save"] {
                let _said: fmt::Result = write!(
                    log,
                    "{AT} AutoCloud saved (move) {} to {}\r\n",
                    self.saves.join(name).display(),
                    self.held.join(name).display()
                );
            }
            vec![(LOG.to_owned(), log.into_bytes())]
        }

        fn save(&self, name: &str) -> String {
            fs::read_to_string(self.saves.join(name)).unwrap()
        }
    }

    #[test]
    fn saves_steamcmd_moved_are_put_back_and_belong_to_their_account_again() {
        let moved = Moved::new();
        assert_eq!(
            put_back(&moved.log()),
            PutBack {
                files: 2,
                left: Vec::new()
            }
        );
        assert_eq!(moved.save("one.save"), "one");
        assert_eq!(moved.save("slots/two.save"), "two");
        assert_eq!(
            moved.save(MARKER),
            "\"steam_autocloud.vdf\"\n{\n\t\"accountid\"\t\t\"12345\"\n}\n"
        );
        assert!(!moved.held.join("one.save").exists());
    }

    #[test]
    fn a_save_written_since_is_never_replaced() {
        let moved = Moved::new();
        fs::write(moved.saves.join("one.save"), "newer").unwrap();
        let done = put_back(&moved.log());
        assert_eq!(done.files, 1);
        assert_eq!(
            done.left,
            [format!(
                "{} is there again, so the one steamcmd moved stays at {}",
                moved.saves.join("one.save").display(),
                moved.held.join("one.save").display()
            )]
        );
        assert_eq!(moved.save("one.save"), "newer");
        assert_eq!(
            fs::read_to_string(moved.held.join("one.save")).unwrap(),
            "one"
        );
    }

    #[test]
    fn a_save_or_marker_that_cannot_be_put_back_is_named_with_what_to_do() {
        let moved = Moved::new();
        fs::remove_file(moved.held.join("one.save")).unwrap();
        fs::remove_file(moved.saves.join(MARKER)).unwrap();
        fs::create_dir_all(moved.saves.join(MARKER)).unwrap();
        let done = put_back(&moved.log());
        assert_eq!(done.files, 1);
        let [save, marker] = done.left.as_slice() else {
            panic!("{:?}", done.left);
        };
        assert!(
            save.ends_with(&format!(
                "steamcmd moved it to {}. Move it back before the game next starts",
                moved.held.join("one.save").display()
            )),
            "{save}"
        );
        assert!(
            marker.ends_with("Set its \"accountid\" to \"12345\" before the game next starts"),
            "{marker}"
        );
    }

    #[test]
    fn only_steams_cloud_log_is_read_for_moves() {
        let moved = Moved::new();
        let mut log = moved.log();
        for (name, _) in &mut log {
            "console_log.txt".clone_into(name);
        }
        assert_eq!(put_back(&log), PutBack::default());
        assert!(moved.held.join("one.save").exists());
        drop(moved.folder);
    }
}
