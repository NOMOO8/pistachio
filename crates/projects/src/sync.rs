//! Keeping a shared project's copy on this computer and its folder in Google Drive the same.
//!
//! Each round compares three listings of one folder: the files here, the files in Drive, and
//! both as they were after the last round ([`Synced`]). A file changed on one side only is
//! copied over; a file deleted on one side only is deleted on the other; a file changed on
//! both is a [`Action::Conflict`] (nothing is lost: the copy here is kept beside Drive's).
//! Files are told apart by their MD5, which Drive keeps for every file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{self, Read as _};
use std::path::Path;
use std::time::UNIX_EPOCH;

use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};

/// A file here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalFile {
    pub size: u64,
    /// Last change, in milliseconds since 1970.
    pub modified_ms: u64,
    /// Hex, lowercase (as Drive writes it).
    pub md5: String,
}

/// A file in Drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFile {
    pub id: String,
    pub md5: String,
}

/// A file as both sides had it after the last round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Synced {
    /// Its id in Drive.
    pub id: String,
    pub md5: String,
    /// Its size and last change here, to skip reading it again while they stay the same.
    pub size: u64,
    pub modified_ms: u64,
}

/// Which way a folder syncs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Both ways: the shared files, and the user's own conversations.
    Both,
    /// Drive to here only: the other members' conversations, a copy here to read.
    Down,
}

/// One step of a round. Paths are relative to the folder, with `/` between names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Upload the file here: over Drive's file `id`, or as a new file.
    Upload {
        path: String,
        id: Option<String>,
    },
    /// Download Drive's file `id` over the file here (or as a new one).
    Download {
        path: String,
        id: String,
    },
    DeleteLocal {
        path: String,
    },
    /// Move Drive's file `id` to Drive's trash (Drive keeps it 30 days).
    TrashRemote {
        path: String,
        id: String,
    },
    /// Changed on both sides since the last round: keep the file here under another name
    /// (uploaded as a new file), then download Drive's file `id` in its place.
    Conflict {
        path: String,
        id: String,
    },
    /// The same on both sides already: remember it as synced.
    Record {
        path: String,
        synced: Synced,
    },
    /// Gone from both sides: forget it.
    Forget {
        path: String,
    },
}

/// What to do to make `local` and `remote` the same, given `synced`, the last round's result.
pub fn plan(
    local: &BTreeMap<String, LocalFile>,
    remote: &BTreeMap<String, RemoteFile>,
    synced: &BTreeMap<String, Synced>,
    direction: Direction,
) -> Vec<Action> {
    let paths: BTreeSet<&String> = local
        .keys()
        .chain(remote.keys())
        .chain(synced.keys())
        .collect();
    let mut actions = Vec::new();
    for path in paths {
        let (here, there, last) = (local.get(path), remote.get(path), synced.get(path));
        let path = path.clone();
        let record = |here: &LocalFile, there: &RemoteFile| Action::Record {
            path: path.clone(),
            synced: Synced {
                id: there.id.clone(),
                md5: there.md5.clone(),
                size: here.size,
                modified_ms: here.modified_ms,
            },
        };
        let changed_here = |here: &LocalFile| last.is_none_or(|last| last.md5 != here.md5);
        let changed_there = |there: &RemoteFile| {
            last.is_none_or(|last| last.id != there.id || last.md5 != there.md5)
        };
        let action = match (here, there) {
            (Some(here), Some(there)) if here.md5 == there.md5 => {
                let current = last.is_some_and(|last| {
                    last.id == there.id
                        && last.md5 == there.md5
                        && last.size == here.size
                        && last.modified_ms == here.modified_ms
                });
                (!current).then(|| record(here, there))
            }
            (Some(_), Some(there)) if direction == Direction::Down => Some(Action::Download {
                path,
                id: there.id.clone(),
            }),
            (Some(here), Some(there)) => match (changed_here(here), changed_there(there)) {
                (true, false) => Some(Action::Upload {
                    path,
                    id: Some(there.id.clone()),
                }),
                (false, true) => Some(Action::Download {
                    path,
                    id: there.id.clone(),
                }),
                _ => Some(Action::Conflict {
                    path,
                    id: there.id.clone(),
                }),
            },
            (Some(_), None) if direction == Direction::Down => Some(Action::DeleteLocal { path }),
            (Some(here), None) => {
                // Deleted in Drive: delete it here too, unless it changed here since (then the
                // change wins, and goes back up as a new file).
                if last.is_some() && !changed_here(here) {
                    Some(Action::DeleteLocal { path })
                } else {
                    Some(Action::Upload { path, id: None })
                }
            }
            (None, Some(there)) => {
                if direction == Direction::Both && last.is_some() && !changed_there(there) {
                    Some(Action::TrashRemote {
                        path,
                        id: there.id.clone(),
                    })
                } else {
                    Some(Action::Download {
                        path,
                        id: there.id.clone(),
                    })
                }
            }
            (None, None) => Some(Action::Forget { path }),
        };
        actions.extend(action);
    }
    actions
}

/// The files under `dir` (not hidden ones, nor in hidden folders), by path relative to it.
/// A file whose size and last change match `synced` keeps its MD5 from there instead of
/// being read again.
pub fn scan(
    dir: &Path,
    synced: &BTreeMap<String, Synced>,
) -> io::Result<BTreeMap<String, LocalFile>> {
    let mut files = BTreeMap::new();
    if dir.is_dir() {
        scan_into(dir, "", synced, &mut files)?;
    }
    Ok(files)
}

fn scan_into(
    dir: &Path,
    prefix: &str,
    synced: &BTreeMap<String, Synced>,
    files: &mut BTreeMap<String, LocalFile>,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            scan_into(&entry.path(), &format!("{path}/"), synced, files)?;
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let meta = entry.metadata()?;
        let size = meta.len();
        let modified_ms = modified_ms(&meta);
        let md5 = match synced.get(&path) {
            Some(last) if last.size == size && last.modified_ms == modified_ms => last.md5.clone(),
            _ => md5_of(&entry.path())?,
        };
        files.insert(
            path,
            LocalFile {
                size,
                modified_ms,
                md5,
            },
        );
    }
    Ok(())
}

/// A file's last change, in milliseconds since 1970 (0 when the system doesn't say).
pub fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The file's MD5, lowercase hex.
pub fn md5_of(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(32), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }))
}

/// The name a conflicting file here is kept under: `report.md` → `report (conflict, Sebastian).md`.
pub fn conflict_name(path: &str, who: &str) -> String {
    let (dir, name) = path
        .rsplit_once('/')
        .map_or(("", path), |(dir, name)| (dir, name));
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    let renamed = format!("{stem} (conflict, {who}){ext}");
    if dir.is_empty() {
        renamed
    } else {
        format!("{dir}/{renamed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn here(md5: &str) -> LocalFile {
        LocalFile {
            size: 1,
            modified_ms: 10,
            md5: md5.into(),
        }
    }

    fn there(id: &str, md5: &str) -> RemoteFile {
        RemoteFile {
            id: id.into(),
            md5: md5.into(),
        }
    }

    fn last(id: &str, md5: &str) -> Synced {
        Synced {
            id: id.into(),
            md5: md5.into(),
            size: 1,
            modified_ms: 10,
        }
    }

    fn one<T>(value: Option<T>) -> BTreeMap<String, T> {
        value
            .into_iter()
            .map(|value| ("a.txt".to_owned(), value))
            .collect()
    }

    fn plan_one(
        local: Option<LocalFile>,
        remote: Option<RemoteFile>,
        synced: Option<Synced>,
        direction: Direction,
    ) -> Vec<Action> {
        plan(&one(local), &one(remote), &one(synced), direction)
    }

    fn path() -> String {
        "a.txt".into()
    }

    #[test]
    fn leaves_what_is_in_step() {
        let actions = plan_one(
            Some(here("x")),
            Some(there("1", "x")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(actions, vec![]);
    }

    #[test]
    fn records_what_matches_without_a_record() {
        let actions = plan_one(
            Some(here("x")),
            Some(there("1", "x")),
            None,
            Direction::Both,
        );
        assert_eq!(
            actions,
            vec![Action::Record {
                path: path(),
                synced: last("1", "x")
            }]
        );
    }

    #[test]
    fn copies_a_change_from_either_side() {
        let up = plan_one(
            Some(here("y")),
            Some(there("1", "x")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(
            up,
            vec![Action::Upload {
                path: path(),
                id: Some("1".into())
            }]
        );
        let down = plan_one(
            Some(here("x")),
            Some(there("1", "y")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(
            down,
            vec![Action::Download {
                path: path(),
                id: "1".into()
            }]
        );
    }

    #[test]
    fn a_change_on_both_sides_is_a_conflict() {
        let both = plan_one(
            Some(here("y")),
            Some(there("1", "z")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(
            both,
            vec![Action::Conflict {
                path: path(),
                id: "1".into()
            }]
        );
        // Never synced, and different: a conflict too, so neither is lost.
        let new = plan_one(
            Some(here("y")),
            Some(there("1", "z")),
            None,
            Direction::Both,
        );
        assert_eq!(
            new,
            vec![Action::Conflict {
                path: path(),
                id: "1".into()
            }]
        );
    }

    #[test]
    fn new_files_go_across() {
        let up = plan_one(Some(here("x")), None, None, Direction::Both);
        assert_eq!(
            up,
            vec![Action::Upload {
                path: path(),
                id: None
            }]
        );
        let down = plan_one(None, Some(there("1", "x")), None, Direction::Both);
        assert_eq!(
            down,
            vec![Action::Download {
                path: path(),
                id: "1".into()
            }]
        );
    }

    #[test]
    fn deletions_go_across_unless_the_other_side_changed() {
        let deleted_there = plan_one(Some(here("x")), None, Some(last("1", "x")), Direction::Both);
        assert_eq!(deleted_there, vec![Action::DeleteLocal { path: path() }]);
        let deleted_here = plan_one(
            None,
            Some(there("1", "x")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(
            deleted_here,
            vec![Action::TrashRemote {
                path: path(),
                id: "1".into()
            }]
        );
        let changed_here = plan_one(Some(here("y")), None, Some(last("1", "x")), Direction::Both);
        assert_eq!(
            changed_here,
            vec![Action::Upload {
                path: path(),
                id: None
            }]
        );
        let changed_there = plan_one(
            None,
            Some(there("1", "y")),
            Some(last("1", "x")),
            Direction::Both,
        );
        assert_eq!(
            changed_there,
            vec![Action::Download {
                path: path(),
                id: "1".into()
            }]
        );
        let gone = plan_one(None, None, Some(last("1", "x")), Direction::Both);
        assert_eq!(gone, vec![Action::Forget { path: path() }]);
    }

    #[test]
    fn down_makes_this_side_a_copy() {
        let changed_here = plan_one(
            Some(here("y")),
            Some(there("1", "x")),
            Some(last("1", "x")),
            Direction::Down,
        );
        assert_eq!(
            changed_here,
            vec![Action::Download {
                path: path(),
                id: "1".into()
            }]
        );
        let only_here = plan_one(Some(here("y")), None, None, Direction::Down);
        assert_eq!(only_here, vec![Action::DeleteLocal { path: path() }]);
        let deleted_here = plan_one(
            None,
            Some(there("1", "x")),
            Some(last("1", "x")),
            Direction::Down,
        );
        assert_eq!(
            deleted_here,
            vec![Action::Download {
                path: path(),
                id: "1".into()
            }]
        );
    }

    #[test]
    fn scans_files_and_reuses_known_hashes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub/.hidden")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        std::fs::write(dir.path().join("sub/b.txt"), "").unwrap();
        std::fs::write(dir.path().join("sub/.hidden/c.txt"), "x").unwrap();
        std::fs::write(dir.path().join(".DS_Store"), "x").unwrap();
        let files = scan(dir.path(), &BTreeMap::new()).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["a.txt", "sub/b.txt"]);
        assert_eq!(files["a.txt"].md5, "5d41402abc4b2a76b9719d911017c592");
        assert_eq!(files["sub/b.txt"].md5, "d41d8cd98f00b204e9800998ecf8427e");
        let known = Synced {
            id: "1".into(),
            md5: "remembered".into(),
            size: files["a.txt"].size,
            modified_ms: files["a.txt"].modified_ms,
        };
        let again = scan(dir.path(), &BTreeMap::from([("a.txt".to_owned(), known)])).unwrap();
        assert_eq!(again["a.txt"].md5, "remembered");
        assert!(
            scan(&dir.path().join("missing"), &BTreeMap::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn names_conflicting_copies() {
        assert_eq!(
            conflict_name("report.md", "Ann"),
            "report (conflict, Ann).md"
        );
        assert_eq!(
            conflict_name("a/b/notes", "Ann"),
            "a/b/notes (conflict, Ann)"
        );
        assert_eq!(conflict_name(".env", "Ann"), ".env (conflict, Ann)");
        assert_eq!(
            conflict_name("a/x.tar.gz", "Ann"),
            "a/x.tar (conflict, Ann).gz"
        );
    }
}
