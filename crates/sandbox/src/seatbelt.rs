//! macOS: the command runs under Seatbelt, the kernel's sandbox, through `sandbox-exec` with a
//! profile made from the [`Policy`]. Everything is allowed except writing outside the writable
//! folders, touching hidden ones, having the system start programs outside the sandbox (`open`,
//! Apple events; launchd refuses sandboxed commands by itself) and, when the network is off,
//! Internet connections.

use std::fmt::Write as _;
use std::path::Path;

use crate::policy::Policy;
use crate::settings::Network;

/// The program that applies a profile and runs the command (part of macOS).
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The Seatbelt profile for `policy`. Later rules win over earlier ones: the private folders
/// are denied except what is open in them, then the folders on the way there may be looked up
/// and listed (macOS finds a working folder that way: `getcwd` fails without), not what is in
/// them, and the hidden paths are denied last, also inside open folders.
pub fn profile(policy: &Policy) -> String {
    let mut out =
        String::from("(version 1)\n(allow default)\n(deny lsopen)\n(deny appleevent-send)\n");
    out.push_str("(deny file-write*\n  (require-all\n    (require-not (subpath \"/dev\"))\n");
    for root in &policy.writable {
        let _ = writeln!(out, "    (require-not (subpath {}))", quote(root));
    }
    out.push_str("  ))\n");
    let open = policy.open_in_private();
    for private in &policy.private {
        let _ = writeln!(
            out,
            // Connecting to a socket there is not reading a file: denied by its own name.
            "(deny file-read* network-outbound\n  (require-all\n    (subpath {})",
            quote(private)
        );
        for root in &open {
            let _ = writeln!(out, "    (require-not (subpath {}))", quote(root));
        }
        out.push_str("  ))\n");
    }
    let passages = policy.passages();
    if !passages.is_empty() {
        out.push_str("(allow file-read-metadata file-read-data\n");
        for passage in &passages {
            let _ = writeln!(out, "  (literal {})", quote(passage));
        }
        out.push_str(")\n");
    }
    if !policy.hidden.is_empty() {
        out.push_str("(deny file-read* file-write* network-outbound\n");
        for hidden in &policy.hidden {
            let _ = writeln!(out, "  (subpath {})", quote(hidden));
        }
        out.push_str(")\n");
    }
    out.push_str(&pins(policy));
    if policy.network != Network::On {
        // Local (Unix) sockets stay allowed: system services answer on them.
        out.push_str("(deny network-outbound (remote ip \"*:*\"))\n");
        out.push_str("(deny network-bind (local ip \"*:*\"))\n");
        // A limited network: only the app's proxy, which lets the allowed sites through.
        if let (Network::Custom, Some(port)) = (policy.network, policy.proxy) {
            let _ = writeln!(
                out,
                "(allow network-outbound (remote ip \"localhost:{port}\"))"
            );
        }
    }
    out
}

/// The rules that keep the paths of `policy` what they are. They are worked out again for each
/// command: one that moved a folder away and put a link there would open, for the next one, where
/// the link leads; one that moved a folder around a hidden path could read it under a new name.
fn pins(policy: &Policy) -> String {
    let mut pinned: Vec<&Path> = policy
        .writable
        .iter()
        .chain(&policy.readable)
        .chain(&policy.hidden)
        .flat_map(|path| path.ancestors())
        .filter(|path| policy.writable.iter().any(|root| path.starts_with(root)))
        .collect();
    pinned.sort_unstable();
    pinned.dedup();
    let list = |paths: &[&Path]| {
        paths.iter().fold(String::new(), |mut list, path| {
            let _ = writeln!(list, "    (literal {})", quote(path));
            list
        })
    };
    let mut out = String::new();
    // Programs save a file by replacing it: a single file that is open stays replaceable.
    let folders: Vec<&Path> = pinned
        .iter()
        .copied()
        .filter(|path| !path.is_file())
        .collect();
    if !folders.is_empty() {
        let _ = writeln!(
            out,
            "(deny file-write-unlink\n  (require-any\n{}  ))",
            list(&folders)
        );
    }
    if !pinned.is_empty() {
        let _ = writeln!(
            out,
            "(deny file-write-create\n  (require-all\n    (vnode-type SYMLINK)\n    (require-any\n{}    )))",
            list(&pinned)
        );
    }
    out
}

/// A path as a profile string.
fn quote(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn policy(network: Network) -> Policy {
        Policy {
            project: PathBuf::from("/Users/ana/code/app"),
            private: vec![PathBuf::from("/Users/ana")],
            readable: vec![PathBuf::from("/Users/ana/.gitconfig")],
            writable: vec![PathBuf::from("/Users/ana/code/app"), PathBuf::from("/tmp")],
            hidden: vec![PathBuf::from("/Users/ana/.ssh"), PathBuf::from("/x/\"q\"")],
            network,
            proxy: None,
        }
    }

    #[test]
    fn the_home_folder_is_private_except_what_is_open() {
        let profile = profile(&policy(Network::On));
        pretty_assertions::assert_eq!(
            profile,
            r#"(version 1)
(allow default)
(deny lsopen)
(deny appleevent-send)
(deny file-write*
  (require-all
    (require-not (subpath "/dev"))
    (require-not (subpath "/Users/ana/code/app"))
    (require-not (subpath "/tmp"))
  ))
(deny file-read* network-outbound
  (require-all
    (subpath "/Users/ana")
    (require-not (subpath "/Users/ana/.gitconfig"))
    (require-not (subpath "/Users/ana/code/app"))
  ))
(allow file-read-metadata file-read-data
  (literal "/Users/ana")
  (literal "/Users/ana/code")
)
(deny file-read* file-write* network-outbound
  (subpath "/Users/ana/.ssh")
  (subpath "/x/\"q\"")
)
(deny file-write-unlink
  (require-any
    (literal "/Users/ana/code/app")
    (literal "/tmp")
  ))
(deny file-write-create
  (require-all
    (vnode-type SYMLINK)
    (require-any
    (literal "/Users/ana/code/app")
    (literal "/tmp")
    )))
"#
        );
    }

    #[test]
    fn a_limited_network_reaches_only_the_proxy() {
        let mut limited = policy(Network::Custom);
        limited.proxy = Some(8123);
        let profile = profile(&limited);
        assert!(profile.contains("(deny network-outbound (remote ip \"*:*\"))"));
        assert!(profile.contains("(allow network-outbound (remote ip \"localhost:8123\"))"));
    }

    #[test]
    fn network_off_denies_internet_connections() {
        let profile = profile(&policy(Network::Off));
        assert!(profile.contains("(deny network-outbound (remote ip \"*:*\"))"));
        assert!(profile.contains("(deny network-bind (local ip \"*:*\"))"));
    }

    /// The real thing: macOS applies the profile.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_enforces_the_profile() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical");
        let home = root.join("home");
        let project = home.join("code/app");
        let other = home.join("code/other");
        let keys = home.join("allowed/.keys");
        for folder in [&project, &other, &keys] {
            std::fs::create_dir_all(folder).expect("mkdir");
        }
        std::fs::write(other.join("secret.txt"), "s").expect("write");
        std::fs::write(keys.join("key"), "k").expect("write");
        std::fs::write(home.join("allowed/notes.txt"), "n").expect("write");
        let policy = Policy {
            project: project.clone(),
            private: vec![home.clone()],
            readable: vec![home.join("allowed")],
            writable: vec![project.clone()],
            hidden: vec![keys.clone()],
            network: Network::Off,
            proxy: None,
        };
        let sh = |script: String| {
            std::process::Command::new(SANDBOX_EXEC)
                .arg("-p")
                .arg(profile(&policy))
                .args(["/bin/sh", "-c", &script])
                .current_dir(&project)
                .output()
                .expect("sandbox-exec runs")
                .status
                .success()
        };
        assert!(sh("echo ok > inside && pwd && git --version".to_owned()));
        assert!(!sh(format!("echo no > '{}/outside'", root.display())));
        assert!(!sh(format!("cat '{}/secret.txt'", other.display())));
        // The way to the project can be listed (getcwd needs it), nothing else in it read.
        assert!(sh("/bin/pwd -P".to_owned()));
        assert!(!sh(format!("ls '{}/code/other'", home.display())));
        assert!(sh(format!("cat '{}/allowed/notes.txt'", home.display())));
        assert!(!sh(format!(
            "echo x > '{}/allowed/notes.txt'",
            home.display()
        )));
        assert!(!sh(format!("cat '{}/key'", keys.display())));
        assert!(sh("cat /etc/hosts > /dev/null".to_owned()));
    }

    /// What the rules are made from can't be swapped for a link by a command.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keeps_open_and_hidden_folders_in_place() {
        let dir = tempfile::tempdir().expect("temp dir");
        let home = dir.path().canonicalize().expect("canonical");
        let project = home.join("app");
        let cache = home.join("cache");
        for folder in ["app/src", "cache/logins/deep", "other"] {
            std::fs::create_dir_all(home.join(folder)).expect("mkdir");
        }
        let notes = home.join("notes.md");
        std::fs::write(&notes, "old").expect("write");
        let policy = Policy {
            project: project.clone(),
            private: vec![home.clone()],
            readable: Vec::new(),
            writable: vec![
                project.clone(),
                cache.clone(),
                home.join("later"),
                notes.clone(),
            ],
            hidden: vec![cache.join("logins/deep")],
            network: Network::Off,
            proxy: None,
        };
        let sh = |script: &str| {
            std::process::Command::new(SANDBOX_EXEC)
                .arg("-p")
                .arg(profile(&policy))
                .args(["/bin/sh", "-c", script])
                .current_dir(&project)
                .output()
                .expect("sandbox-exec runs")
                .status
                .success()
        };
        for script in [
            "mv ../cache ./moved",
            "rmdir ../app",
            "mv ../cache/logins ../cache/renamed",
            "ln -s ../other ../later",
            "ln -s ../other ./link && mv ./link ../later",
            "mv -f ./link ../notes.md",
        ] {
            assert!(!sh(script), "{script}");
        }
        for script in [
            "mv src lib && ln -s lib src && rm src",
            "mkdir ../later && touch ../later/x",
            "echo new > n && mv n ../notes.md",
            "touch ../cache/logins/x && rm ../cache/logins/x",
        ] {
            assert!(sh(script), "{script}");
        }
    }

    /// Sockets in the home folder and hidden ones can't be connected to, others can.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keeps_commands_from_hidden_sockets() {
        use std::os::unix::net::UnixListener;
        // A socket's path must be short.
        let dir = tempfile::tempdir_in("/tmp").expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical");
        for folder in ["home/app", "run"] {
            std::fs::create_dir_all(root.join(folder)).expect("mkdir");
        }
        let sockets = ["home/s", "home/app/s", "run/hidden", "run/s"];
        let listeners: Vec<UnixListener> = sockets
            .iter()
            .map(|path| UnixListener::bind(root.join(path)).expect("bind"))
            .collect();
        let policy = Policy {
            project: root.join("home/app"),
            private: vec![root.join("home")],
            readable: Vec::new(),
            writable: vec![root.join("home/app")],
            hidden: vec![root.join("run/hidden")],
            network: Network::Off,
            proxy: None,
        };
        let reached = sockets.map(|path| {
            std::process::Command::new(SANDBOX_EXEC)
                .arg("-p")
                .arg(profile(&policy))
                .args(["/usr/bin/nc", "-U", "-w", "1"])
                .arg(root.join(path))
                .stdin(std::process::Stdio::null())
                .output()
                .expect("sandbox-exec runs")
                .status
                .success()
        });
        drop(listeners);
        assert_eq!(reached, [false, true, false, true]);
    }

    /// `open` would start a program outside the sandbox.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_starts_no_apps_for_commands() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().canonicalize().expect("canonical");
        let app = root.join("Test.app/Contents");
        std::fs::create_dir_all(app.join("MacOS")).expect("mkdir");
        std::fs::write(
            app.join("Info.plist"),
            "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>run</string>\
             <key>CFBundleIdentifier</key><string>local.pistachio.sandbox-test</string>\
             <key>LSBackgroundOnly</key><true/></dict></plist>",
        )
        .expect("write");
        let program = app.join("MacOS/run");
        std::fs::write(
            &program,
            format!("#!/bin/sh\ntouch '{}/started'\n", root.display()),
        )
        .expect("write");
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .expect("chmod");
        let policy = Policy {
            project: root.clone(),
            private: Vec::new(),
            readable: Vec::new(),
            writable: vec![root.clone()],
            hidden: Vec::new(),
            network: Network::On,
            proxy: None,
        };
        let output = std::process::Command::new(SANDBOX_EXEC)
            .arg("-p")
            .arg(profile(&policy))
            .args(["/usr/bin/open", "-g", "-j", "-W"])
            .arg(root.join("Test.app"))
            .output()
            .expect("sandbox-exec runs");
        assert!(!output.status.success());
        assert!(!root.join("started").exists());
    }
}
