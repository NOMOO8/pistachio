//! The app crate's structure, checked: which top-level module may use which, what may lie in
//! `src/` itself, and how long a file may get before someone has to look at it.
//!
//! The checks read the sources as text, so they also cover code for other systems (`cfg`). They
//! see `crate::module` paths, which is how the crate's modules name each other. See "App crate
//! layout" in `docs/ARCHITECTURE.md`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The top-level modules, and which others each may name (its tests included).
///
/// `app` is the bottom: every module may use it, and it uses none, except for
/// [`APP_EXCEPTIONS`]. `window` is the top: it may use every module, and only `main.rs` uses it.
/// The modules between are features. Some of them need each other (a host's card lists the
/// projects shared on it, and a project can live on a host), so this is a list of what is
/// allowed, not a strict order.
///
/// Before adding an entry, look for a way around it: the code may belong in the module it wants
/// to use, or both may need something that belongs further down.
const ALLOWED: &[(&str, &[&str])] = &[
    ("app", &[]),
    (
        "chat",
        &["app", "hosts", "models", "pi", "projects", "stt", "ui"],
    ),
    ("demo", &[]),
    ("hosts", &["app", "projects"]),
    ("imaging", &["app", "models", "ui"]),
    ("models", &["app", "hosts", "pi", "ui"]),
    ("naming", &["app", "models", "ui"]),
    ("panels", &["app", "chat", "projects", "ui"]),
    (
        "pi",
        &["app", "hosts", "models", "naming", "projects", "skills"],
    ),
    ("projects", &["app", "hosts", "ui"]),
    (
        "settings",
        &[
            "app", "hosts", "imaging", "models", "naming", "pi", "projects", "stt", "ui",
        ],
    ),
    ("sidebar", &["app", "chat", "hosts", "naming", "projects"]),
    ("skills", &["app", "hosts", "pi"]),
    ("stt", &["app", "models", "ui"]),
    ("ui", &["app"]),
    (
        "window",
        &[
            "app", "chat", "demo", "hosts", "imaging", "models", "naming", "panels", "pi",
            "projects", "settings", "sidebar", "skills", "stt", "ui",
        ],
    ),
];

/// The few types `app` borrows from features, by file.
const APP_EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "app/settings.rs",
        "stt",
        "the saved settings hold speech to text's choices",
    ),
    (
        "app/settings.rs",
        "naming",
        "the saved settings hold who names conversations",
    ),
    (
        "app/config.rs",
        "demo",
        "the start's configuration holds the storyboard to play",
    ),
];

/// Files longer than this fail [`no_file_grows_unnoticed`].
const MAX_LINES: usize = 1500;

/// Files that may be longer, each with the reason it is better in one piece.
const LONG_FILES: &[(&str, &str)] = &[];

#[test]
fn src_holds_only_main_and_module_folders() {
    let known: BTreeSet<&str> = ALLOWED.iter().map(|(module, _)| *module).collect();
    let mut folders = BTreeSet::new();
    let mut problems = Vec::new();
    for entry in fs::read_dir(src()).expect("src") {
        let entry = entry.expect("an entry of src");
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().expect("its type").is_dir() {
            if !known.contains(name.as_str()) {
                problems.push(format!(
                    "src/{name}/ is new: add it to ALLOWED in tests/layers.rs, with the modules \
                     it may use"
                ));
            }
            folders.insert(name);
        } else if name != "main.rs" && !name.starts_with('.') {
            problems.push(format!(
                "src/{name}: only main.rs lies in src/ itself; put the file in the folder of the \
                 feature it serves"
            ));
        }
    }
    for module in known {
        if !folders.contains(module) {
            problems.push(format!("src/{module}/ is gone: remove it from ALLOWED"));
        }
    }
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn modules_use_only_what_they_may() {
    let mut problems = Vec::new();
    for (path, text) in sources() {
        // main.rs starts everything, so it may name every module.
        let Some((module, _)) = path.split_once('/') else {
            continue;
        };
        let Some((_, allowed)) = ALLOWED.iter().find(|(name, _)| *name == module) else {
            continue; // src_holds_only_main_and_module_folders says so
        };
        for used in crate_paths(&code_only(&text)) {
            let excepted = APP_EXCEPTIONS
                .iter()
                .any(|(file, target, _)| *file == path && *target == used);
            if used == "{" {
                problems.push(format!(
                    "src/{path}: write one `use crate::module::…` per module, not `crate::{{…}}`, \
                     so this check can read it"
                ));
            } else if used != module && !allowed.contains(&used.as_str()) && !excepted {
                problems.push(format!("src/{path}: {module}/ may not use crate::{used}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "\n{}\n\nWhat each module may use is ALLOWED in crates/app/tests/layers.rs: move the code \
         to where it belongs, or allow it there on purpose, in review.\n",
        problems.join("\n")
    );
}

/// The two ends of the order hold in the table itself, whatever is added to it later.
#[test]
fn app_is_the_bottom_and_window_the_top() {
    for (module, allowed) in ALLOWED {
        assert!(
            !allowed.contains(&"window"),
            "nothing below window/ may use it, but ALLOWED lets {module}/"
        );
        assert!(
            *module != "app" || allowed.is_empty(),
            "app/ is the bottom: list a type it must borrow in APP_EXCEPTIONS, by file"
        );
    }
}

#[test]
fn no_file_grows_unnoticed() {
    let mut problems = Vec::new();
    for (path, text) in sources() {
        let name = path.rsplit('/').next().unwrap_or(&path);
        let lines = text.lines().count();
        if lines > MAX_LINES
            && !name.contains("tests")
            && !LONG_FILES.iter().any(|(file, _)| *file == path)
        {
            problems.push(format!("src/{path}: {lines} lines"));
        }
    }
    assert!(
        problems.is_empty(),
        "\n{}\n\nA file of more than {MAX_LINES} lines usually does several jobs, which makes it \
         hard to find things in and easy to break. If it does, split it by job (not just to get \
         under the number). If it is one job, add it to LONG_FILES in crates/app/tests/layers.rs \
         with the reason, so that it is a decision made in review.\n",
        problems.join("\n")
    );
}

#[test]
fn comments_and_strings_are_not_code() {
    let text = r##"
        //! [`crate::window`]
        /* crate::a /* crate::b */ crate::c */
        use crate::pi::session; // crate::d
        let (quote, tick, life) = ('"', '\'', "crate::e \" crate::f");
        let raw = r#"crate::g " crate::h"#;
        fn f<'a>(x: &'a str) -> crate :: stt::Size { $crate::i!(x); my_crate::j(x) }
        use crate::{chat, ui};
    "##;
    assert_eq!(crate_paths(&code_only(text)), ["pi", "stt", "i", "{"]);
}

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` file in `src/`: its path there, with `/` on every system, and its text.
fn sources() -> Vec<(String, String)> {
    fn collect(folder: &Path, prefix: &str, files: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).expect("a folder of src") {
            let path = entry.expect("its entry").path();
            let name = path
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                collect(&path, &format!("{prefix}{name}/"), files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).expect("a source file");
                files.push((format!("{prefix}{name}"), text));
            }
        }
    }
    let mut files = Vec::new();
    collect(&src(), "", &mut files);
    files.sort();
    assert!(files.len() > 100, "only {} source files", files.len());
    files
}

/// What follows each `crate::` in `code`: a module's name, or `{` for a group.
fn crate_paths(code: &str) -> Vec<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    for (at, word) in code.match_indices("crate") {
        if code[..at].ends_with(is_word) {
            continue;
        }
        let Some(rest) = code[at + word.len()..].trim_start().strip_prefix("::") else {
            continue;
        };
        let rest = rest.trim_start();
        if rest.starts_with('{') {
            found.push("{".to_owned());
        } else {
            found.push(rest.chars().take_while(|c| is_word(*c)).collect());
        }
    }
    found
}

/// `text` without its comments, strings and character literals.
fn code_only(text: &str) -> String {
    let mut code = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            block_comment(rest)
        } else if c == '"' {
            string(rest)
        } else if c == 'r' && !code.ends_with(|c: char| c.is_alphanumeric() && c != 'b') {
            raw_string(rest)
        } else if c == '\'' {
            character(rest)
        } else {
            0
        };
        if skip == 0 {
            code.push(c);
            rest = &rest[c.len_utf8()..];
        } else {
            code.push(' ');
            rest = &rest[skip..];
        }
    }
    code
}

/// The length of the block comment `text` starts with (they nest).
fn block_comment(text: &str) -> usize {
    let (mut depth, mut at) = (0usize, 0);
    while at < text.len() {
        if text[at..].starts_with("/*") {
            depth += 1;
            at += 2;
        } else if text[at..].starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    at
}

/// The length of the string `text` starts with.
fn string(text: &str) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

/// The length of the raw string `text` starts with, 0 when it starts with none (a name in `r`).
fn raw_string(text: &str) -> usize {
    let hashes = text[1..].chars().take_while(|c| *c == '#').count();
    let open = 1 + hashes;
    if !text[open..].starts_with('"') {
        return 0;
    }
    let close = format!("\"{}", "#".repeat(hashes));
    text[open + 1..]
        .find(&close)
        .map_or(text.len(), |at| open + 1 + at + close.len())
}

/// The length of the character literal `text` starts with, 0 for a lifetime.
fn character(text: &str) -> usize {
    let mut chars = text.char_indices().skip(1);
    match chars.next() {
        Some((_, '\\')) => {
            chars.next(); // the escaped character, which may be a quote
            chars.find(|(_, c)| *c == '\'').map_or(0, |(at, _)| at + 1)
        }
        Some(_) => match chars.next() {
            Some((at, '\'')) => at + 1,
            _ => 0,
        },
        None => 0,
    }
}
