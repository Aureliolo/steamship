use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::platform::Platform;
use crate::steamcmd;

const LOG: &str = "cloud_log.txt";
const RECORD: &str = "cloud-log-read-to";
const KEPT: &str = "saves";
const MARKER: &str = "steam_autocloud.vdf";
const MOVED: &str = "] AutoCloud saved (move) ";
const FOUND: &str = "] AutoCloud found files for previous user ";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PutBack {
    pub files: usize,
    pub left: Vec<String>,
}

fn log(home: &Path) -> PathBuf {
    steamcmd::state_folder(home, Platform::THIS)
        .join("logs")
        .join(LOG)
}

/// # Errors
/// When steamcmd's log cannot be measured or the record of its length cannot be written.
pub fn watch(home: &Path) -> Result<(), String> {
    let log = log(home);
    let length = match fs::metadata(&log) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(format!("{}: {error}", log.display())),
    };
    let record = home.join(RECORD);
    if read_to(&record).is_some() {
        return Ok(());
    }
    recorded(&record, length).map_err(|error| format!("{}: {error}", record.display()))
}

fn read_to(record: &Path) -> Option<usize> {
    fs::read_to_string(record).ok()?.parse().ok()
}

fn recorded(record: &Path, length: u64) -> io::Result<()> {
    let part = record.with_added_extension("part");
    let mut file = fs::File::create(&part)?;
    file.write_all(length.to_string().as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(part, record)
}

#[must_use]
pub fn settle(home: &Path) -> PutBack {
    let record = home.join(RECORD);
    let Ok(text) = fs::read_to_string(&record) else {
        return PutBack::default();
    };
    let log = log(home);
    let done = match (text.parse::<usize>(), fs::read(&log)) {
        (Ok(from), Ok(whole)) => {
            let added = whole.get(from..).unwrap_or(&whole);
            put_back(&String::from_utf8_lossy(added), &home.join(KEPT))
        }
        (Ok(_), Err(error)) if error.kind() != io::ErrorKind::NotFound => {
            return PutBack {
                files: 0,
                left: vec![format!(
                    "{}: {error}. It names any save steamcmd moved. Make it readable, then run \
                     steamship again",
                    log.display()
                )],
            };
        }
        _ => PutBack::default(),
    };
    let _gone: io::Result<()> = fs::remove_file(record);
    done
}

fn put_back(added: &str, kept: &Path) -> PutBack {
    let mut done = PutBack::default();
    let mut owners = Vec::new();
    for line in added.lines() {
        if let Some((file, held)) = moved(line) {
            match returned(&file, &held, kept) {
                Ok(true) => done.files = done.files.saturating_add(1),
                Ok(false) => {}
                Err(why) => done.left.push(why),
            }
        }
        owners.extend(owner(line));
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

fn returned(file: &Path, held: &Path, kept: &Path) -> Result<bool, String> {
    if fs::symlink_metadata(file).is_ok() {
        if fs::symlink_metadata(held).is_err() {
            return Ok(false);
        }
        return Err(format!(
            "{} is there again, so the one steamcmd moved is kept at {}",
            file.display(),
            aside(held, kept).display()
        ));
    }
    carried(file, held).map(|()| true).map_err(|error| {
        format!(
            "{}: {error}. steamcmd moved it, and it is now at {}. Move it back before the game \
             next starts",
            file.display(),
            aside(held, kept).display()
        )
    })
}

fn aside(held: &Path, kept: &Path) -> PathBuf {
    own_folder(held, kept)
        .and_then(|to| fs::rename(held, &to).map(|()| to))
        .unwrap_or_else(|_| held.to_path_buf())
}

fn own_folder(held: &Path, kept: &Path) -> io::Result<PathBuf> {
    let _there: fs::Metadata = fs::symlink_metadata(held)?;
    let name = held.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let own = (1..=u32::MAX)
        .map(|number| kept.join(number.to_string()))
        .find(|folder| fs::symlink_metadata(folder).is_err())
        .ok_or(io::ErrorKind::AlreadyExists)?;
    fs::create_dir_all(&own)?;
    Ok(own.join(name))
}

fn carried(file: &Path, held: &Path) -> io::Result<()> {
    file.parent().map_or(Ok(()), fs::create_dir_all)?;
    // A rename cannot cross drives, and a game's saves may be on another one.
    fs::rename(held, file).or_else(|_| copied(file, held))
}

fn copied(file: &Path, held: &Path) -> io::Result<()> {
    let part = file.with_added_extension("steamship-part");
    let done = fs::copy(held, &part).and_then(|_| fs::rename(&part, file));
    let spare = if done.is_ok() { held } else { &part };
    let _gone: io::Result<()> = fs::remove_file(spare);
    done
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

        fn put_back(&self) -> PutBack {
            put_back(&self.log(), &self.kept())
        }

        fn kept(&self) -> PathBuf {
            self.folder.path().join("home/saves")
        }

        fn log(&self) -> String {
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
            log
        }

        fn save(&self, name: &str) -> String {
            fs::read_to_string(self.saves.join(name)).unwrap()
        }
    }

    #[test]
    fn saves_steamcmd_moved_are_put_back_and_belong_to_their_account_again() {
        let moved = Moved::new();
        assert_eq!(
            moved.put_back(),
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
        let done = moved.put_back();
        assert_eq!(done.files, 1);
        assert_eq!(
            done.left,
            [format!(
                "{} is there again, so the one steamcmd moved is kept at {}",
                moved.saves.join("one.save").display(),
                moved.kept().join("1").join("one.save").display()
            )]
        );
        assert_eq!(moved.save("one.save"), "newer");
        fs::write(moved.held.join("one.save"), "second").unwrap();
        assert_eq!(moved.put_back().left.len(), 1);
        let kept =
            |number: &str| fs::read_to_string(moved.kept().join(number).join("one.save")).unwrap();
        assert_eq!(
            (kept("1"), kept("2")),
            ("one".to_owned(), "second".to_owned())
        );
    }

    #[test]
    fn putting_saves_back_a_second_time_changes_nothing() {
        let moved = Moved::new();
        assert_eq!(moved.put_back().files, 2);
        assert_eq!(moved.put_back(), PutBack::default());
        assert_eq!(moved.save("one.save"), "one");
        assert!(!moved.kept().exists());
    }

    #[test]
    fn a_save_copied_from_another_drive_is_whole_or_not_there() {
        let moved = Moved::new();
        let (file, held) = (moved.saves.join("one.save"), moved.held.join("one.save"));
        copied(&file, &held).unwrap();
        assert_eq!(moved.save("one.save"), "one");
        assert!(!held.exists());
        let (folder, other) = (moved.saves.join("slots"), moved.held.join("slots/two.save"));
        fs::create_dir_all(folder.join("in the way")).unwrap();
        drop(copied(&folder, &other).unwrap_err());
        assert!(other.exists());
        let mut names: Vec<_> = fs::read_dir(&moved.saves)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["one.save", "slots", MARKER]);
    }

    #[test]
    fn a_save_or_marker_that_cannot_be_put_back_is_named_with_what_to_do() {
        let moved = Moved::new();
        fs::remove_file(moved.held.join("one.save")).unwrap();
        fs::remove_file(moved.saves.join(MARKER)).unwrap();
        fs::create_dir_all(moved.saves.join(MARKER)).unwrap();
        let done = moved.put_back();
        assert_eq!(done.files, 1);
        let [save, marker] = done.left.as_slice() else {
            panic!("{:?}", done.left);
        };
        assert!(
            save.ends_with(&format!(
                "steamcmd moved it, and it is now at {}. Move it back before the game next starts",
                moved.held.join("one.save").display()
            )),
            "{save}"
        );
        assert!(
            marker.ends_with("Set its \"accountid\" to \"12345\" before the game next starts"),
            "{marker}"
        );
    }

    fn home(log: &str) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        let path = super::log(home.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, log).unwrap();
        home
    }

    #[test]
    fn only_what_steamcmd_logged_since_the_watch_began_is_put_back() {
        let (earlier, moved) = (Moved::new(), Moved::new());
        let home = home(&earlier.log());
        assert_eq!(settle(home.path()), PutBack::default());
        watch(home.path()).unwrap();
        let log = log(home.path());
        fs::write(&log, format!("{}{}", earlier.log(), moved.log())).unwrap();
        assert_eq!(settle(home.path()).files, 2);
        assert!(earlier.held.join("one.save").exists());
        assert!(!home.path().join(RECORD).exists());
    }

    #[test]
    fn a_log_begun_anew_since_is_read_from_its_start() {
        let moved = Moved::new();
        let home = home(&"x".repeat(9_000));
        watch(home.path()).unwrap();
        fs::write(log(home.path()), moved.log()).unwrap();
        assert_eq!(settle(home.path()).files, 2);
    }

    #[test]
    fn a_record_cut_short_or_with_no_log_is_dropped() {
        let moved = Moved::new();
        let home = home(&moved.log());
        for record in ["", "0"] {
            fs::write(home.path().join(RECORD), record).unwrap();
            if record == "0" {
                fs::remove_file(log(home.path())).unwrap();
            }
            assert_eq!(settle(home.path()), PutBack::default());
            assert!(!home.path().join(RECORD).exists());
        }
        assert!(moved.held.join("one.save").exists());
    }

    #[test]
    fn a_log_that_cannot_be_read_is_named_and_tried_again() {
        let home = tempfile::tempdir().unwrap();
        watch(home.path()).unwrap();
        let log = log(home.path());
        fs::create_dir_all(&log).unwrap();
        let done = settle(home.path());
        let [why] = done.left.as_slice() else {
            panic!("{:?}", done.left);
        };
        assert!(why.starts_with(&log.display().to_string()), "{why}");
        assert!(home.path().join(RECORD).exists());
    }

    #[test]
    fn a_new_watch_keeps_the_saves_an_unread_log_still_names() {
        let moved = Moved::new();
        let home = home("before\r\n");
        watch(home.path()).unwrap();
        fs::write(log(home.path()), format!("before\r\n{}", moved.log())).unwrap();
        watch(home.path()).unwrap();
        assert_eq!(settle(home.path()).files, 2);
        assert!(!home.path().join(RECORD).exists());
    }

    // Windows calls a path through a file "not found", as it does a missing log.
    #[cfg(unix)]
    #[test]
    fn a_log_that_cannot_be_measured_is_named_before_steamcmd_runs() {
        let home = tempfile::tempdir().unwrap();
        let log = log(home.path());
        let logs = log.parent().unwrap();
        fs::create_dir_all(logs.parent().unwrap()).unwrap();
        fs::write(logs, "").unwrap();
        let why = watch(home.path()).unwrap_err();
        assert!(why.starts_with(&log.display().to_string()), "{why}");
        assert!(!home.path().join(RECORD).exists());
    }

    #[test]
    fn a_watch_that_cannot_be_recorded_names_the_record() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join(RECORD)).unwrap();
        let why = watch(home.path()).unwrap_err();
        assert!(why.contains(RECORD), "{why}");
    }
}
