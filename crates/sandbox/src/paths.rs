//! Paths as the sandbox sees them: `~/` expanded, links resolved.

use std::path::{Component, Path, PathBuf};

/// The home folder (`$HOME`; on Windows `%USERPROFILE%` where `HOME` isn't set).
pub fn home() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    var("HOME")
        .or_else(|| {
            if cfg!(windows) {
                var("USERPROFILE")
            } else {
                None
            }
        })
        .map(PathBuf::from)
}

/// `path` with a leading `~` or `~/` replaced by `home`.
pub fn expand(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

/// `path` with the home folder written as `~` (for settings people read).
pub fn tilde(path: &Path) -> String {
    match home().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// `path` with every link resolved, as the kernel checks it: the part that exists is
/// canonicalized and the rest appended (without `.` and `..`). A link to what doesn't exist yet
/// is followed too: writing to it makes the file there. A relative path stays relative.
pub fn resolve(path: &Path) -> PathBuf {
    let path = lexical(path);
    match path.canonicalize() {
        Ok(real) => plain(real),
        Err(_) => follow(PathBuf::new(), &path, &mut 40),
    }
}

/// `path` from the resolved folder `base`, one part at a time, through at most `links` links to
/// what doesn't exist.
fn follow(mut base: PathBuf, path: &Path, links: &mut u32) -> PathBuf {
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                base.pop();
            }
            Component::Normal(name) => {
                let next = base.join(name);
                base = if let Ok(real) = next.canonicalize() {
                    plain(real)
                } else if *links > 0
                    && let Ok(target) = next.read_link()
                {
                    *links -= 1;
                    follow(base, &target, links)
                } else {
                    next
                };
            }
            root => base.push(root),
        }
    }
    base
}

/// A canonical path on Windows without its `\\?\` prefix (`\\?\C:\x` is `C:\x`, `\\?\UNC\s\x`
/// is `\\s\x`), as other programs and the user write it.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// `path` without `.` and with `..` applied to what comes before it.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_the_home_folder_only_at_the_start() {
        let home = Path::new("/home/ana");
        assert_eq!(expand("~", Some(home)), PathBuf::from("/home/ana"));
        assert_eq!(
            expand("~/.ssh", Some(home)),
            PathBuf::from("/home/ana/.ssh")
        );
        assert_eq!(expand("~bob/x", Some(home)), PathBuf::from("~bob/x"));
        assert_eq!(expand("/etc/~/x", Some(home)), PathBuf::from("/etc/~/x"));
        assert_eq!(expand("~/.ssh", None), PathBuf::from("~/.ssh"));
    }

    #[test]
    fn windows_paths_lose_their_verbatim_prefix() {
        assert_eq!(
            plain(PathBuf::from(r"\\?\C:\Users\ana")),
            PathBuf::from(r"C:\Users\ana")
        );
        assert_eq!(
            plain(PathBuf::from(r"\\?\UNC\nas\share")),
            PathBuf::from(r"\\nas\share")
        );
        assert_eq!(
            plain(PathBuf::from(r"\\?\Volume{x}\a")),
            PathBuf::from(r"\\?\Volume{x}\a")
        );
        assert_eq!(
            plain(PathBuf::from("/home/ana")),
            PathBuf::from("/home/ana")
        );
    }

    #[test]
    fn resolves_links_also_below_missing_folders() {
        let dir = tempfile::tempdir().expect("temp dir");
        let real = plain(dir.path().canonicalize().expect("canonical"));
        std::fs::create_dir(real.join("target")).expect("mkdir");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(real.join("target"), real.join("link")).expect("symlink");
            assert_eq!(
                resolve(&dir.path().join("link/new/file.txt")),
                real.join("target/new/file.txt")
            );
        }
        // A link to what isn't there yet: writing to it would make the file at its target.
        #[cfg(unix)]
        {
            let link = |to: &str, name: &str| {
                std::os::unix::fs::symlink(to, real.join(name)).expect("symlink");
            };
            link("target/later.txt", "dangling");
            link("dangling", "twice");
            link("../outside/x", "target/up");
            link("loop", "loop");
            assert_eq!(
                resolve(&real.join("dangling")),
                real.join("target/later.txt")
            );
            assert_eq!(resolve(&real.join("twice")), real.join("target/later.txt"));
            assert_eq!(resolve(&real.join("link/up/y")), real.join("outside/x/y"));
            assert_eq!(resolve(&real.join("loop")), real.join("loop"));
        }
        assert_eq!(
            resolve(&dir.path().join("missing/../target")),
            real.join("target")
        );
    }
}
