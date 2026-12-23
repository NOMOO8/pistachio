//! One sync round of a folder here with a folder in Drive: listing both sides, planning
//! ([`crate::sync::plan`]) and doing the plan. Drive is behind [`Remote`], so the round can be
//! tested against a stand-in.

use crate::sync::{self, Action, Direction, LocalFile, RemoteFile, Synced};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// A file or folder in Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub id: String,
    pub name: String,
    pub folder: bool,
    /// `None` for files Drive keeps no content of (Google Docs): those aren't synced.
    pub md5: Option<String>,
}

/// What a round needs of Drive.
pub trait Remote {
    /// What is directly in `folder`, not counting the trash.
    fn list(&self, folder: &str) -> anyhow::Result<Vec<RemoteEntry>>;
    fn create_folder(&self, name: &str, parent: &str) -> anyhow::Result<RemoteEntry>;
    /// Uploads the file at `path` as a new file `name` in `parent`.
    fn upload(&self, name: &str, parent: &str, path: &Path) -> anyhow::Result<RemoteEntry>;
    /// Uploads the file at `path` over the file `id`.
    fn update(&self, id: &str, path: &Path) -> anyhow::Result<RemoteEntry>;
    /// Downloads the file `id` to `dest` (never half-written).
    fn download(&self, id: &str, dest: &Path) -> anyhow::Result<()>;
    /// Moves the file `id` to Drive's trash.
    fn trash(&self, id: &str) -> anyhow::Result<()>;
}

/// What a round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Round {
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted: usize,
    pub conflicts: usize,
    /// Files that failed, with why; the rest of the round went on.
    pub errors: Vec<String>,
}

impl Round {
    pub fn changed(&self) -> bool {
        self.uploaded + self.downloaded + self.deleted + self.conflicts > 0
    }
}

/// Every file under the Drive folder `root`, by path, and every folder's id by path (`""` is
/// `root`). Hidden names are skipped, like here; of two files with one name, the first counts.
pub fn list_tree(
    remote: &dyn Remote,
    root: &str,
) -> anyhow::Result<(BTreeMap<String, RemoteFile>, BTreeMap<String, String>)> {
    let mut files = BTreeMap::new();
    let mut folders = BTreeMap::from([(String::new(), root.to_owned())]);
    let mut pending = vec![(String::new(), root.to_owned())];
    while let Some((prefix, id)) = pending.pop() {
        for entry in remote.list(&id)? {
            if !is_plain_name(&entry.name) {
                continue;
            }
            let path = format!("{prefix}{}", entry.name);
            if entry.folder {
                if !folders.contains_key(&path) {
                    folders.insert(path.clone(), entry.id.clone());
                    pending.push((format!("{path}/"), entry.id));
                }
            } else if let Some(md5) = entry.md5 {
                files
                    .entry(path)
                    .or_insert(RemoteFile { id: entry.id, md5 });
            }
        }
    }
    Ok((files, folders))
}

/// Whether a name from Drive is one file or folder here, inside its folder: not hidden (as here),
/// and no separator or drive letter of this system's (Windows: `..\x`, `C:\x`, `C:x`).
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !(cfg!(windows) && (name.contains('\\') || name.contains(':')))
}

/// The state saved after the last round, or none.
pub fn load_state(path: &Path) -> BTreeMap<String, Synced> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_state(path: &Path, state: &BTreeMap<String, Synced>) -> io::Result<()> {
    let bytes = serde_json::to_vec(state).map_err(io::Error::other)?;
    crate::write_atomically(path, &bytes)
}

/// Makes the folder `dir` and `local` the same as Drive's folder `root`, and saves what both
/// had at the end in `state`. `who` names conflicting copies kept from here.
pub fn run_round(
    remote: &dyn Remote,
    dir: &Path,
    root: &str,
    state: &Path,
    direction: Direction,
    who: &str,
) -> anyhow::Result<Round> {
    std::fs::create_dir_all(dir)?;
    let mut synced = load_state(state);
    let (remote_files, mut folders) = list_tree(remote, root)?;
    let local = sync::scan(dir, &synced)?;
    let mut round = Round::default();
    for action in sync::plan(&local, &remote_files, &synced, direction) {
        let path = path_of(&action).to_owned();
        let result = apply(
            remote,
            dir,
            &mut folders,
            &remote_files,
            &local,
            direction,
            &mut synced,
            &mut round,
            action,
            who,
        );
        if let Err(error) = result {
            log::warn!("syncing {path}: {error:#}");
            round.errors.push(format!("{path}: {error:#}"));
        }
        save_state(state, &synced)?;
    }
    Ok(round)
}

fn path_of(action: &Action) -> &str {
    match action {
        Action::Upload { path, .. }
        | Action::Download { path, .. }
        | Action::DeleteLocal { path }
        | Action::TrashRemote { path, .. }
        | Action::Conflict { path, .. }
        | Action::Record { path, .. }
        | Action::Forget { path } => path,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply(
    remote: &dyn Remote,
    dir: &Path,
    folders: &mut BTreeMap<String, String>,
    remote_files: &BTreeMap<String, RemoteFile>,
    local: &BTreeMap<String, LocalFile>,
    direction: Direction,
    synced: &mut BTreeMap<String, Synced>,
    round: &mut Round,
    action: Action,
    who: &str,
) -> anyhow::Result<()> {
    // The plan was made from the scan at the start of the round, which can take minutes: a file
    // here changed since is neither deleted nor overwritten (the next round sees the change).
    // Both ways only: the other way, the files here are a copy.
    let changed_since_scan = |path: &str| -> io::Result<bool> {
        Ok(direction == Direction::Both && !as_scanned(dir, path, local.get(path))?)
    };
    match action {
        Action::Upload { path, id } => {
            // Its size and last change from before it goes up: one made meanwhile is new.
            let before = stat(&dir.join(&path))?;
            let entry = match id {
                Some(id) => remote.update(&id, &dir.join(&path))?,
                None => upload_new(remote, dir, folders, &path)?,
            };
            synced.insert(path.clone(), record(dir, &path, entry, before)?);
            round.uploaded += 1;
        }
        Action::Download { path, .. } | Action::DeleteLocal { path }
            if changed_since_scan(&path)? =>
        {
            log::info!("syncing {path}: changed here during the round, left for the next one");
        }
        Action::Download { path, id } => {
            remote.download(&id, &dir.join(&path))?;
            let md5 = remote_files
                .get(&path)
                .map_or_default(|file| file.md5.clone());
            let entry = RemoteEntry {
                id,
                name: String::new(),
                folder: false,
                md5: Some(md5),
            };
            let now = stat(&dir.join(&path))?;
            synced.insert(path.clone(), record(dir, &path, entry, now)?);
            round.downloaded += 1;
        }
        Action::DeleteLocal { path } => {
            match std::fs::remove_file(dir.join(&path)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
            synced.remove(&path);
            round.deleted += 1;
        }
        Action::TrashRemote { path, id } => {
            remote.trash(&id)?;
            synced.remove(&path);
            round.deleted += 1;
        }
        Action::Conflict { path, id } => {
            // Keep the copy here under another name, send it up, then take Drive's.
            let kept = free_name(dir, &sync::conflict_name(&path, who));
            std::fs::rename(dir.join(&path), dir.join(&kept))?;
            let before = stat(&dir.join(&kept))?;
            let entry = upload_new(remote, dir, folders, &kept)?;
            synced.insert(kept.clone(), record(dir, &kept, entry, before)?);
            remote.download(&id, &dir.join(&path))?;
            let md5 = remote_files
                .get(&path)
                .map_or_default(|file| file.md5.clone());
            let entry = RemoteEntry {
                id,
                name: String::new(),
                folder: false,
                md5: Some(md5),
            };
            let now = stat(&dir.join(&path))?;
            synced.insert(path.clone(), record(dir, &path, entry, now)?);
            round.conflicts += 1;
        }
        Action::Record {
            path,
            synced: entry,
        } => {
            synced.insert(path, entry);
        }
        Action::Forget { path } => {
            synced.remove(&path);
        }
    }
    Ok(())
}

/// Uploads the file `path` here as a new file, making its folders in Drive as needed.
fn upload_new(
    remote: &dyn Remote,
    dir: &Path,
    folders: &mut BTreeMap<String, String>,
    path: &str,
) -> anyhow::Result<RemoteEntry> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let parent = folder_id(remote, folders, parent)?;
    remote.upload(name, &parent, &dir.join(path))
}

/// The id of the folder `path` in Drive, made (with its parents) if it isn't there yet.
fn folder_id(
    remote: &dyn Remote,
    folders: &mut BTreeMap<String, String>,
    path: &str,
) -> anyhow::Result<String> {
    if let Some(id) = folders.get(path) {
        return Ok(id.clone());
    }
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let parent = folder_id(remote, folders, parent)?;
    let folder = remote.create_folder(name, &parent)?;
    folders.insert(path.to_owned(), folder.id.clone());
    Ok(folder.id)
}

/// A file's size and last change, in milliseconds since 1970.
fn stat(path: &Path) -> io::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), sync::modified_ms(&meta)))
}

/// Whether the file `path` here is as the round's scan found it (`None`: not there).
fn as_scanned(dir: &Path, path: &str, scanned: Option<&LocalFile>) -> io::Result<bool> {
    let full = dir.join(path);
    let now = match stat(&full) {
        Ok(now) => Some(now),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    Ok(match (now, scanned) {
        (None, None) => true,
        (Some(now), Some(file)) => {
            now == (file.size, file.modified_ms) || sync::md5_of(&full)? == file.md5
        }
        _ => false,
    })
}

/// The file `path` here as synced with Drive's `entry`, with the size and last change `stat`
/// had (for an upload, from before it: a change made meanwhile is a change).
fn record(
    dir: &Path,
    path: &str,
    entry: RemoteEntry,
    (size, modified_ms): (u64, u64),
) -> anyhow::Result<Synced> {
    let md5 = match entry.md5 {
        Some(md5) if !md5.is_empty() => md5,
        _ => sync::md5_of(&dir.join(path))?,
    };
    Ok(Synced {
        id: entry.id,
        md5,
        size,
        modified_ms,
    })
}

/// `path`, or with a number added when a file of that name is already here.
fn free_name(dir: &Path, path: &str) -> String {
    if !dir.join(path).exists() {
        return path.to_owned();
    }
    let (stem, ext) = match path.rfind('.') {
        Some(dot) if dot > path.rfind('/').map_or(0, |slash| slash + 1) => {
            (&path[..dot], &path[dot..])
        }
        _ => (path, ""),
    };
    (2..u32::MAX)
        .map(|n| format!("{stem} {n}{ext}"))
        .find(|candidate| !dir.join(candidate).exists())
        .unwrap_or_else(|| format!("{stem} {}{ext}", fastrand::u64(..)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::cell::RefCell;

    /// A file in memory: name, parent, whether it is a folder, content.
    type FakeFile = (String, String, bool, Vec<u8>);

    /// What a test runs while a file uploads.
    type Hook = Box<dyn FnMut(&str)>;

    /// Drive in memory, by id.
    #[derive(Default)]
    struct Fake {
        files: RefCell<BTreeMap<String, FakeFile>>,
        next: RefCell<u32>,
        /// Run with the file's name while it uploads: what changes here meanwhile.
        meanwhile: RefCell<Option<Hook>>,
    }

    impl Fake {
        fn add(&self, name: &str, parent: &str, folder: bool, bytes: &[u8]) -> String {
            let mut next = self.next.borrow_mut();
            *next += 1;
            let id = format!("id{next}");
            self.files.borrow_mut().insert(
                id.clone(),
                (name.into(), parent.into(), folder, bytes.to_vec()),
            );
            id
        }

        fn entry(&self, id: &str) -> RemoteEntry {
            let files = self.files.borrow();
            let (name, _, folder, bytes) = &files[id];
            RemoteEntry {
                id: id.into(),
                name: name.clone(),
                folder: *folder,
                md5: (!folder).then(|| md5_hex(bytes)),
            }
        }

        fn content(&self, name: &str) -> Option<Vec<u8>> {
            let files = self.files.borrow();
            files
                .values()
                .find(|(n, ..)| n == name)
                .map(|(.., bytes)| bytes.clone())
        }

        fn meanwhile(&self, name: &str) {
            if let Some(hook) = self.meanwhile.borrow_mut().as_mut() {
                hook(name);
            }
        }

        fn set(&self, name: &str, bytes: &[u8]) {
            let mut files = self.files.borrow_mut();
            let file = files.values_mut().find(|(n, ..)| n == name).unwrap();
            file.3 = bytes.to_vec();
        }
    }

    fn md5_hex(bytes: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, bytes).unwrap();
        sync::md5_of(&path).unwrap()
    }

    impl Remote for Fake {
        fn list(&self, folder: &str) -> anyhow::Result<Vec<RemoteEntry>> {
            let ids: Vec<String> = self
                .files
                .borrow()
                .iter()
                .filter(|(_, (_, parent, ..))| parent == folder)
                .map(|(id, _)| id.clone())
                .collect();
            Ok(ids.iter().map(|id| self.entry(id)).collect())
        }
        fn create_folder(&self, name: &str, parent: &str) -> anyhow::Result<RemoteEntry> {
            let id = self.add(name, parent, true, b"");
            Ok(self.entry(&id))
        }
        fn upload(&self, name: &str, parent: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
            let id = self.add(name, parent, false, &std::fs::read(path)?);
            self.meanwhile(name);
            Ok(self.entry(&id))
        }
        fn update(&self, id: &str, path: &Path) -> anyhow::Result<RemoteEntry> {
            self.files.borrow_mut().get_mut(id).unwrap().3 = std::fs::read(path)?;
            let name = self.files.borrow()[id].0.clone();
            self.meanwhile(&name);
            Ok(self.entry(id))
        }
        fn download(&self, id: &str, dest: &Path) -> anyhow::Result<()> {
            std::fs::create_dir_all(dest.parent().unwrap())?;
            std::fs::write(dest, &self.files.borrow()[id].3)?;
            Ok(())
        }
        fn trash(&self, id: &str) -> anyhow::Result<()> {
            // A folder goes with what is in it.
            let children: Vec<String> = self
                .files
                .borrow()
                .iter()
                .filter(|(_, (_, parent, ..))| parent == id)
                .map(|(child, _)| child.clone())
                .collect();
            for child in children {
                self.trash(&child)?;
            }
            self.files.borrow_mut().remove(id);
            Ok(())
        }
    }

    struct Setup {
        _tmp: tempfile::TempDir,
        dir: std::path::PathBuf,
        state: std::path::PathBuf,
        fake: Fake,
        root: String,
    }

    fn setup() -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("artifacts");
        std::fs::create_dir_all(&dir).unwrap();
        let state = tmp.path().join("sync.json");
        let fake = Fake::default();
        let root = fake.add("artifacts", "", true, b"");
        Setup {
            _tmp: tmp,
            dir,
            state,
            fake,
            root,
        }
    }

    fn round(s: &Setup) -> Round {
        run_round(&s.fake, &s.dir, &s.root, &s.state, Direction::Both, "Ann").unwrap()
    }

    #[test]
    fn uploads_then_rests() {
        let s = setup();
        std::fs::create_dir_all(s.dir.join("sub/deep")).unwrap();
        std::fs::write(s.dir.join("a.txt"), "a").unwrap();
        std::fs::write(s.dir.join("sub/deep/b.txt"), "b").unwrap();
        let first = round(&s);
        assert_eq!(first.uploaded, 2);
        assert_eq!(s.fake.content("b.txt").unwrap(), b"b");
        let (files, folders) = list_tree(&s.fake, &s.root).unwrap();
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            ["a.txt", "sub/deep/b.txt"]
        );
        assert!(folders.contains_key("sub/deep"));
        assert_eq!(round(&s), Round::default());
    }

    #[test]
    fn takes_changes_and_deletions_from_drive() {
        let s = setup();
        std::fs::write(s.dir.join("a.txt"), "a").unwrap();
        std::fs::write(s.dir.join("gone.txt"), "x").unwrap();
        round(&s);
        s.fake.set("a.txt", b"changed");
        let gone = s
            .fake
            .files
            .borrow()
            .iter()
            .find(|(_, f)| f.0 == "gone.txt")
            .unwrap()
            .0
            .clone();
        s.fake.trash(&gone).unwrap();
        s.fake.add("new.txt", &s.root, false, b"new");
        let second = round(&s);
        assert_eq!((second.downloaded, second.deleted), (2, 1));
        assert_eq!(std::fs::read(s.dir.join("a.txt")).unwrap(), b"changed");
        assert_eq!(std::fs::read(s.dir.join("new.txt")).unwrap(), b"new");
        assert!(!s.dir.join("gone.txt").exists());
        assert_eq!(round(&s), Round::default());
    }

    #[test]
    fn keeps_both_sides_of_a_conflict() {
        let s = setup();
        std::fs::write(s.dir.join("a.txt"), "a").unwrap();
        round(&s);
        s.fake.set("a.txt", b"theirs");
        std::fs::write(s.dir.join("a.txt"), "mine, longer").unwrap();
        let third = round(&s);
        assert_eq!(third.conflicts, 1);
        assert_eq!(std::fs::read(s.dir.join("a.txt")).unwrap(), b"theirs");
        assert_eq!(
            std::fs::read(s.dir.join("a (conflict, Ann).txt")).unwrap(),
            b"mine, longer"
        );
        assert_eq!(
            s.fake.content("a (conflict, Ann).txt").unwrap(),
            b"mine, longer"
        );
        assert_eq!(round(&s), Round::default());
    }

    #[test]
    fn deletes_in_drive_what_was_deleted_here() {
        let s = setup();
        std::fs::write(s.dir.join("a.txt"), "a").unwrap();
        round(&s);
        std::fs::remove_file(s.dir.join("a.txt")).unwrap();
        assert_eq!(round(&s).deleted, 1);
        assert_eq!(s.fake.content("a.txt"), None);
    }

    #[test]
    fn finds_free_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a (c).txt"), "").unwrap();
        assert_eq!(free_name(dir.path(), "a (c).txt"), "a (c) 2.txt");
        assert_eq!(free_name(dir.path(), "b.txt"), "b.txt");
    }

    #[test]
    fn conversations_go_up_for_their_member_and_down_for_the_others() {
        use crate::conversations;
        let fake = Fake::default();
        let project = fake.add("Project", "", true, b"");
        let tmp = tempfile::tempdir().unwrap();
        let (ann, bo) = (tmp.path().join("ann"), tmp.path().join("bo"));
        let sessions = tmp.path().join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let chat = sessions.join("2026_a.jsonl");
        std::fs::write(&chat, "{\"type\":\"session\"}\n").unwrap();
        // Bo shares nothing yet: no folder appears.
        conversations::sync(&fake, &bo, &project, "bo@x.dk", None, true, "Bo").unwrap();
        assert_eq!(fake.list(&project).unwrap().len(), 0);
        // Ann shares hers; Bo gets it, read only.
        let mine = [chat.clone()];
        let round =
            conversations::sync(&fake, &ann, &project, "Ann@x.dk", Some(&mine), true, "Ann")
                .unwrap();
        assert_eq!(round.uploaded, 1);
        conversations::sync(&fake, &bo, &project, "bo@x.dk", None, true, "Bo").unwrap();
        let theirs = conversations::theirs(&bo, "bo@x.dk");
        assert_eq!(theirs.len(), 1);
        assert_eq!(theirs[0].email, "ann@x.dk");
        assert_eq!(conversations::theirs(&ann, "ann@x.dk"), []);
        // Ann stops sharing: it leaves Drive, and Bo's copy goes.
        conversations::sync(&fake, &ann, &project, "ann@x.dk", None, true, "Ann").unwrap();
        assert!(fake.content("2026_a.jsonl").is_none());
        conversations::sync(&fake, &bo, &project, "bo@x.dk", None, true, "Bo").unwrap();
        assert_eq!(conversations::theirs(&bo, "bo@x.dk"), []);
    }

    #[test]
    fn a_change_made_during_its_upload_goes_up_next_round() {
        let s = setup();
        std::fs::write(s.dir.join("a.txt"), "a").unwrap();
        round(&s);
        std::fs::write(s.dir.join("a.txt"), "second").unwrap();
        let file = s.dir.join("a.txt");
        *s.fake.meanwhile.borrow_mut() = Some(Box::new(move |_| {
            std::fs::write(&file, "third, typed while it uploaded").unwrap();
        }));
        assert_eq!(round(&s).uploaded, 1);
        *s.fake.meanwhile.borrow_mut() = None;
        round(&s);
        assert_eq!(
            s.fake.content("a.txt").unwrap(),
            b"third, typed while it uploaded"
        );
    }

    #[test]
    fn a_change_made_during_the_round_is_neither_deleted_nor_overwritten() {
        let s = setup();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(s.dir.join(name), name).unwrap();
        }
        round(&s);
        // Drive deletes b and changes c; while a uploads, b and c are edited here.
        let b = s
            .fake
            .files
            .borrow()
            .iter()
            .find(|(_, f)| f.0 == "b.txt")
            .unwrap()
            .0
            .clone();
        s.fake.trash(&b).unwrap();
        s.fake.set("c.txt", b"theirs");
        std::fs::write(s.dir.join("a.txt"), "a, changed").unwrap();
        let dir = s.dir.clone();
        *s.fake.meanwhile.borrow_mut() = Some(Box::new(move |_| {
            std::fs::write(dir.join("b.txt"), "b, edited meanwhile").unwrap();
            std::fs::write(dir.join("c.txt"), "c, edited meanwhile").unwrap();
        }));
        round(&s);
        *s.fake.meanwhile.borrow_mut() = None;
        assert_eq!(
            std::fs::read(s.dir.join("b.txt")).unwrap(),
            b"b, edited meanwhile"
        );
        assert_eq!(
            std::fs::read(s.dir.join("c.txt")).unwrap(),
            b"c, edited meanwhile"
        );
        // The next round keeps both: b goes back up, c is a conflict.
        let next = round(&s);
        assert_eq!(next.conflicts, 1);
        assert_eq!(s.fake.content("b.txt").unwrap(), b"b, edited meanwhile");
        assert_eq!(
            std::fs::read(s.dir.join("c (conflict, Ann).txt")).unwrap(),
            b"c, edited meanwhile"
        );
    }

    #[test]
    fn names_from_drive_stay_in_the_folder() {
        let s = setup();
        let sub = s.fake.add("sub", &s.root, true, b"");
        for name in ["..", "a/b", "", ".hidden"] {
            s.fake.add(name, &s.root, false, b"x");
        }
        #[cfg(windows)]
        for name in [r"..\..\evil.txt", r"C:\evil.txt", "C:evil.txt", r"x\y.txt"] {
            s.fake.add(name, &sub, false, b"x");
        }
        s.fake.add("ok.txt", &sub, false, b"x");
        let (files, _) = list_tree(&s.fake, &s.root).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["sub/ok.txt"]);
    }
}
