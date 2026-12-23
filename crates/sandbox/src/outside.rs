//! Programs Pistachio runs outside the sandbox (git, `gh`, `gpg`, `ssh-keygen`), found where
//! commands in it can't have put them: `$PATH` often has folders they may change, like
//! `~/.cargo/bin`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::policy::{Context, Policy};
use crate::settings::Settings;

/// `program`, looked for in [`path`].
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    if let Some(path) = path() {
        command.env("PATH", path);
    }
    command
}

/// This process's `$PATH` without the folders commands may change (as of the first call).
/// `None` when nothing would be left of it.
pub fn path() -> Option<&'static OsStr> {
    static PATH: OnceLock<Option<OsString>> = OnceLock::new();
    PATH.get_or_init(|| {
        let dir = crate::default_dir();
        let mut settings = Settings::load(&dir);
        settings.enabled = true;
        settings.unsandboxed.clear();
        let cx = Context::current();
        // The app itself runs in no project's folder.
        let project = std::env::current_dir()
            .ok()
            .filter(|cwd| cwd.parent().is_some())
            .filter(|cwd| !cx.home.as_ref().is_some_and(|home| home.starts_with(cwd)))
            .unwrap_or(dir);
        let policy = Policy::for_project(&settings, &project, &cx)?;
        without(&cx.path, &policy.writable)
    })
    .as_deref()
}

/// The absolute folders of `path` that are not in one of `writable`.
fn without(path: &[PathBuf], writable: &[PathBuf]) -> Option<OsString> {
    let kept: Vec<&PathBuf> = path
        .iter()
        .filter(|dir| {
            let real = crate::paths::resolve(dir);
            let inside =
                |root: &PathBuf| real.starts_with(root) || Path::new(dir).starts_with(root);
            dir.is_absolute() && !writable.iter().any(inside)
        })
        .collect();
    (!kept.is_empty())
        .then(|| std::env::join_paths(kept).ok())
        .flatten()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn folders_commands_may_change_are_left_out() {
        let list = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        let path = list(&[
            "/h/.cargo/bin",
            "/usr/bin",
            "node_modules/.bin",
            "",
            "/h/.local/bin",
        ]);
        assert_eq!(
            without(&path, &list(&["/h/.cargo"])),
            Some("/usr/bin:/h/.local/bin".into())
        );
        assert_eq!(without(&path, &list(&["/"])), None);
    }
}
