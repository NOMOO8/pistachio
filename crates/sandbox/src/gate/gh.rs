//! GitHub's `gh` for one repository: reading pull requests, issues and runs, and opening,
//! commenting on, closing or merging them, and creating a repository. Its login stays outside
//! the sandbox; `gh api`, logins, secrets and the like are not run.
//!
//! With several accounts on a host (a personal one and a company one), the user picks which one
//! each command acts as; the gate runs `gh` with that account's token for that command only
//! (`GH_TOKEN`), without switching the active account. A repository created for an owner is
//! offered only as accounts that are that owner or members of it.
//!
//! `gh` runs in an empty folder outside any repository, so the git it starts never reads the
//! agent's: the gate names the repository (`-R`), the branch, and reads body files in the
//! sandbox.

use std::fmt::Write as _;
use std::path::Path;

use super::config::{Repo, normalize_url};
use super::relay::Env;
use super::{After, Class, Plan, Request, inside, project_of};

/// Commands that act on the current branch's pull request when none is named.
const BRANCH_SELECTED: &[&str] = &[
    "view", "checks", "diff", "merge", "ready", "edit", "close", "reopen", "comment", "review",
];

/// The options of each command the gate passes on: `name`, `name/s` with its short form, `name=`
/// with a value. Left out is what opens a browser or an editor (`--web`, `--editor`), fills in
/// from the repository (`--fill`) or reads files of its own (`--attach`, `--recover`).
fn options_of(group: &str, command: &str) -> &'static str {
    match (group, command) {
        ("pr" | "issue", "view") => "comments/c jq/q= json= template/t=",
        ("pr", "list") => {
            "app= assignee/a= author/A= base/B= draft/d head/H= jq/q= json= label/l= limit/L= \
             search/S= state/s= template/t="
        }
        ("pr", "status") => "conflict-status/c jq/q= json= template/t=",
        ("pr", "checks") => "fail-fast interval/i= jq/q= json= required template/t= watch",
        ("pr", "diff") => "color= exclude/e= name-only patch",
        ("pr", "create") => {
            "assignee/a= base/B= body/b= body-file/F= draft/d dry-run head/H= label/l= \
             milestone/m= no-maintainer-edit project/p= reviewer/r= title/t="
        }
        ("pr" | "issue", "comment") => {
            "body/b= body-file/F= create-if-none delete-last edit-last yes"
        }
        ("pr", "edit") => {
            "add-assignee= add-label= add-project= add-reviewer= base/B= body/b= body-file/F= \
             milestone/m= remove-assignee= remove-label= remove-milestone remove-project= \
             remove-reviewer= title/t="
        }
        ("pr", "ready") => "undo",
        ("pr", "close") => "comment/c= delete-branch/d",
        ("pr" | "issue", "reopen") => "comment/c=",
        ("pr", "merge") => {
            "admin author-email/A= auto body/b= body-file/F= delete-branch/d disable-auto \
             match-head-commit= merge/m rebase/r squash/s subject/t="
        }
        ("pr", "review") => "approve/a body/b= body-file/F= comment/c request-changes/r",
        ("issue", "list") => {
            "app= assignee/a= author/A= jq/q= json= label/l= limit/L= mention= milestone/m= \
             search/S= state/s= template/t= type="
        }
        ("issue", "status") => "jq/q= json= template/t=",
        ("issue", "create") => {
            "assignee/a= blocked-by= blocking= body/b= body-file/F= label/l= milestone/m= parent= \
             project/p= title/t= type="
        }
        ("issue", "edit") => {
            "add-assignee= add-blocked-by= add-blocking= add-label= add-project= add-sub-issue= \
             body/b= body-file/F= milestone/m= parent= remove-assignee= remove-blocked-by= \
             remove-blocking= remove-label= remove-milestone remove-parent remove-project= \
             remove-sub-issue= remove-type title/t= type="
        }
        ("issue", "close") => "comment/c= duplicate-of= reason/r=",
        ("run", "list") => {
            "all/a branch/b= commit/c= created= event/e= jq/q= json= limit/L= status/s= \
             template/t= user/u= workflow/w="
        }
        ("run", "view") => {
            "attempt/a= exit-status job/j= jq/q= json= log log-failed template/t= verbose/v"
        }
        ("run", "watch") => "compact exit-status interval/i=",
        ("run", "rerun") => "debug/d failed job/j=",
        ("run", "cancel") => "force",
        ("repo", "view") => "branch/b= jq/q= json= template/t=",
        ("repo", "create") => {
            "add-readme description/d= disable-issues disable-wiki gitignore/g= homepage/h= \
             include-all-branches internal license/l= private public remote/r= source/s= team/t= \
             template/p="
        }
        ("repo", "delete") => "yes",
        ("release", "list") => {
            "exclude-drafts exclude-pre-releases jq/q= json= limit/L= order/O= template/t="
        }
        ("release", "view") => "jq/q= json= template/t=",
        ("workflow", "list") => "all/a jq/q= json= limit/L= template/t=",
        ("workflow", "view") => "ref/r= yaml/y",
        ("workflow", "run") => "field/F= raw-field/f= ref/r=",
        ("label", "list") => "jq/q= json= limit/L= order= search/S= sort= template/t=",
        _ => "",
    }
}

/// Options that name other issues and pull requests, which may be links.
const LINKS: &[&str] = &[
    "parent",
    "blocked-by",
    "blocking",
    "duplicate-of",
    "add-blocked-by",
    "add-blocking",
    "add-sub-issue",
    "remove-blocked-by",
    "remove-blocking",
    "remove-sub-issue",
];

/// A `gh` command as gh reads it, with every option by its long name. What runs is written from
/// this ([`Call::args`]), so gh can't read the arguments another way than the gate did.
#[derive(Debug, Clone)]
struct Call {
    group: String,
    command: String,
    /// What comes after the command, besides options: a number, link, branch or name.
    words: Vec<String>,
    /// The options and their values.
    options: Vec<(String, Option<String>)>,
    /// The repositories given with `-R`.
    repos: Vec<String>,
}

impl Call {
    /// Reads `args`, or says why the gate doesn't run them.
    fn read(args: &[String]) -> Result<Self, String> {
        let mut call = Self {
            group: String::new(),
            command: String::new(),
            words: Vec::new(),
            options: Vec::new(),
            repos: Vec::new(),
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if let Some(long) = arg.strip_prefix("--").filter(|long| !long.is_empty()) {
                let (name, inline) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(value.to_owned())),
                    None => (long, None),
                };
                let Some((name, _, valued)) = call.option(|long, _| long == name) else {
                    return Err(call.refused(&format!("--{name}")));
                };
                let value = match inline {
                    None if valued => iter.next().cloned(),
                    inline => inline,
                };
                call.push(name, valued, value)?;
            } else if let Some(cluster) = arg.strip_prefix('-').filter(|rest| !rest.is_empty()) {
                // `-dF file`, `-L5`, `-t=x`: flags, then one with a value takes the rest.
                let mut rest = cluster;
                while let Some(letter) = rest.chars().next() {
                    rest = &rest[letter.len_utf8()..];
                    let Some((name, _, valued)) = call.option(|_, short| short == Some(letter))
                    else {
                        return Err(call.refused(&format!("-{letter}")));
                    };
                    let value = if !valued {
                        None
                    } else if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(rest.strip_prefix('=').unwrap_or(rest).to_owned())
                    };
                    call.push(name, valued, value)?;
                    if valued {
                        break;
                    }
                }
            } else if arg.starts_with('-') {
                return Err(call.refused(arg));
            } else if call.group.is_empty() {
                call.group.clone_from(arg);
            } else if call.command.is_empty() {
                call.command.clone_from(arg);
                if class_of(&call.group, &call.command).is_none() {
                    return Err(format!(
                        "Pistachio doesn't run `gh {} {}` outside the sandbox. It runs reading and \
                         changing pull requests, issues, runs and releases, creating or deleting a \
                         repository, and `gh auth status` (the accounts and git identity); ask the \
                         user for anything else.",
                        call.group, call.command
                    ));
                }
            } else {
                call.words.push(arg.clone());
            }
        }
        if call.command.is_empty() {
            return Err(
                "Pistachio runs `gh` outside the sandbox only for a command like `gh pr create`."
                    .to_owned(),
            );
        }
        if !call.repos.is_empty() && !takes_repo_option(&call.group) {
            return Err(call.refused("--repo"));
        }
        call.check_values()?;
        Ok(call)
    }

    /// The option `is` picks: its long name, short form and whether it takes a value.
    fn option(
        &self,
        is: impl Fn(&str, Option<char>) -> bool,
    ) -> Option<(&'static str, Option<char>, bool)> {
        // `-R` may also stand before the command.
        std::iter::once("repo/R=")
            .chain(options_of(&self.group, &self.command).split_whitespace())
            .map(|option| {
                let (names, valued) = match option.strip_suffix('=') {
                    Some(names) => (names, true),
                    None => (option, false),
                };
                let (name, short) = names.split_once('/').unwrap_or((names, ""));
                (name, short.chars().next(), valued)
            })
            .find(|(name, short, _)| is(name, *short))
    }

    fn push(&mut self, name: &str, valued: bool, value: Option<String>) -> Result<(), String> {
        let option = match (valued, value) {
            (true, Some(value)) if name == "repo" => {
                self.repos.push(value);
                return Ok(());
            }
            (true, Some(value)) => (name.to_owned(), Some(value)),
            (true, None) => return Err(format!("`gh`: --{name} needs a value.")),
            (false, None) => (name.to_owned(), None),
            (false, Some(value)) => match value.as_str() {
                "true" => (name.to_owned(), None),
                "false" => (format!("{name}=false"), None),
                _ => return Err(format!("`gh`: --{name} takes no value.")),
            },
        };
        self.options.push(option);
        Ok(())
    }

    fn refused(&self, option: &str) -> String {
        let (group, command) = (&self.group, &self.command);
        if (group.as_str(), command.as_str()) == ("repo", "create")
            && matches!(option, "--push" | "--clone" | "-c")
        {
            return format!(
                "Pistachio runs `gh repo create` outside the sandbox without `{option}`. Run it \
                 again without that option, then run `git push`: Pistachio shows the user a \
                 question for each, so don't ask them yourself first."
            );
        }
        let mut taken: Vec<String> = options_of(group, command)
            .split_whitespace()
            .map(|option| {
                let name = option.split(['/', '=']).next().unwrap_or(option);
                format!("--{name}")
            })
            .collect();
        if takes_repo_option(group) {
            taken.push("--repo".to_owned());
        }
        if taken.is_empty() {
            return format!(
                "Pistachio runs `gh` outside the sandbox with options after the command, not \
                 `{option}` before it."
            );
        }
        format!(
            "Pistachio runs `gh {group} {command}` outside the sandbox without `{option}`. It takes \
             {}.",
            taken.join(", ")
        )
    }

    /// Values gh would do more with than its question says.
    fn check_values(&self) -> Result<(), String> {
        for (name, value) in &self.options {
            let Some(value) = value else { continue };
            match name.as_str() {
                // jq reads the environment, where the account's token is.
                "jq" if value
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|word| word.eq_ignore_ascii_case("env")) =>
                {
                    return Err(
                        "Pistachio runs `gh --jq` outside the sandbox without `env`: a filter \
                         doesn't read the environment there."
                            .to_owned(),
                    );
                }
                "field"
                    if value
                        .split_once('=')
                        .is_some_and(|(_, v)| v.starts_with('@')) =>
                {
                    return Err(
                        "Pistachio runs `gh workflow run` outside the sandbox without fields read \
                         from a file (`@…`); give the value itself."
                            .to_owned(),
                    );
                }
                "search" => {
                    let value = value.to_lowercase();
                    if let Some(scope) = ["repo:", "org:", "user:", "owner:", "enterprise:"]
                        .into_iter()
                        .find(|scope| value.contains(scope))
                    {
                        return Err(format!(
                            "Pistachio runs `gh` for one repository at a time: search without \
                             `{scope}`, and name the repository with -R owner/name."
                        ));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(given, _)| given == name)
    }

    /// The value of `name`: the last given, as gh takes it.
    fn value(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(given, _)| given == name)
            .and_then(|(_, value)| value.as_deref())
    }

    /// The repository `-R` and links name, all the same one.
    fn repository(&self) -> Result<Option<String>, String> {
        let mut found: Option<String> = None;
        let links = self.words.iter().filter(|word| word.contains("://"));
        let given = self.repos.iter().map(|name| repository(name));
        for next in given.chain(links.map(|link| linked(link))) {
            let next = next?;
            if let Some(found) = &found {
                same(found, &next)?;
            }
            found.get_or_insert(next);
        }
        Ok(found)
    }

    /// That what the options link to is in `target`.
    fn check_links(&self, target: &str) -> Result<(), String> {
        self.options
            .iter()
            .filter(|(name, _)| LINKS.contains(&name.as_str()))
            .filter_map(|(_, value)| value.as_deref())
            .flat_map(|value| value.split(','))
            .filter(|value| value.contains("://"))
            .try_for_each(|link| same(target, &linked(link)?))
    }

    /// The arguments for gh.
    fn args(&self) -> Vec<String> {
        let mut args = vec![self.group.clone(), self.command.clone()];
        args.extend(self.words.iter().cloned());
        for (name, value) in &self.options {
            args.push(format!("--{name}"));
            args.extend(value.clone());
        }
        args
    }
}

fn same(one: &str, other: &str) -> Result<(), String> {
    if one.eq_ignore_ascii_case(other) {
        return Ok(());
    }
    Err(format!(
        "Pistachio runs `gh` for one repository at a time; this names {one} and {other}."
    ))
}

/// `owner/name`, `host/owner/name` or an address as `host/owner/name`.
fn repository(name: &str) -> Result<String, String> {
    let full = if name.contains("://") || name.contains('@') {
        normalize_url(name)
    } else if name.matches('/').count() == 1 {
        format!("github.com/{name}")
    } else {
        name.to_lowercase()
    };
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if full.split('/').count() == 3 && full.split('/').all(part) {
        Ok(full)
    } else {
        Err(format!(
            "`{name}` isn't a repository on GitHub that `gh` can use: name one with -R owner/name."
        ))
    }
}

/// The repository a link to a pull request, issue or run is in.
fn linked(link: &str) -> Result<String, String> {
    let rest = link.split_once("://").map_or("", |(_, rest)| rest);
    let repo: Vec<&str> = rest.split('/').take(3).collect();
    let repo = repo.join("/");
    if repo.contains('@') {
        return Err(format!("`gh`: {link} isn't a link on GitHub."));
    }
    repository(repo.strip_prefix("www.").unwrap_or(&repo))
}

/// Groups whose commands take `-R`.
fn takes_repo_option(group: &str) -> bool {
    matches!(
        group,
        "pr" | "issue" | "run" | "workflow" | "release" | "label"
    )
}

/// What `gh <group> <command>` may do: read, or change things on GitHub.
fn class_of(group: &str, command: &str) -> Option<Class> {
    let read = matches!(
        (group, command),
        ("pr", "view" | "list" | "status" | "checks" | "diff")
            | ("issue", "view" | "list" | "status")
            | ("run", "list" | "view" | "watch")
            | ("repo", "view")
            | ("release" | "workflow", "list" | "view")
            | ("label", "list")
    );
    let write = matches!(
        (group, command),
        (
            "pr",
            "create" | "comment" | "edit" | "ready" | "close" | "reopen" | "merge" | "review"
        ) | ("issue", "create" | "comment" | "edit" | "close" | "reopen")
            | ("repo", "create" | "delete")
            | ("run", "rerun" | "cancel")
            | ("workflow", "run")
    );
    if read {
        Some(Class::GhRead)
    } else if write {
        Some(Class::GhWrite)
    } else {
        None
    }
}

/// The accounts `gh` is logged in to, and the organisations each belongs to.
pub trait Accounts {
    /// The logins on `host`, the active one first.
    fn logins(&self, host: &str) -> Vec<String>;
    /// The organisations `login` on `host` is a member of.
    fn orgs(&self, host: &str, login: &str) -> Vec<String>;
    /// The permissions (OAuth scopes) of `login`'s token on `host`, if gh says.
    fn scopes(&self, _host: &str, _login: &str) -> Option<Vec<String>> {
        None
    }
}

/// The accounts of the `gh` on this computer.
pub struct Installed;

/// `gh auth status` for `host`, as JSON.
fn auth_json(host: &str) -> Option<serde_json::Value> {
    let output = gh_command()
        .args(["auth", "status", "--json", "hosts", "--hostname", host])
        .output()
        .ok()?;
    if let Ok(json) = serde_json::from_slice(&output.stdout) {
        return Some(json);
    }
    // gh before 2.64 (Ubuntu's own package, say) has no `--json`: read what it prints.
    let output = gh_command()
        .args(["auth", "status", "--hostname", host])
        .output()
        .ok()?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Some(auth_from_text(host, &text))
}

/// `gh auth status`'s text as its `--json hosts` would say it: each account's login, whether it
/// works and is the active one, and its token's permissions.
fn auth_from_text(host: &str, text: &str) -> serde_json::Value {
    let mut accounts: Vec<serde_json::Value> = Vec::new();
    for line in text.lines().map(str::trim) {
        let logged_in = format!("Logged in to {host} ");
        let failed_in = format!("Failed to log in to {host} ");
        let found = line
            .find(&logged_in)
            .map(|at| at + logged_in.len())
            .or_else(|| line.find(&failed_in).map(|at| at + failed_in.len()));
        if let Some(at) = found {
            let rest = &line[at..];
            let login = rest
                .strip_prefix("account ")
                .or_else(|| rest.strip_prefix("as "))
                .and_then(|rest| rest.split_whitespace().next())
                .unwrap_or_default();
            let failed = line.contains("Failed");
            accounts.push(serde_json::json!({
                "login": login,
                "state": if failed { "error" } else { "success" },
                "active": false,
                "scopes": "",
            }));
        } else if let Some(account) = accounts.last_mut() {
            if let Some(active) = line.strip_prefix("- Active account: ") {
                account["active"] = serde_json::Value::Bool(active.trim() == "true");
            } else if let Some(scopes) = line.strip_prefix("- Token scopes: ") {
                let scopes: Vec<&str> = scopes
                    .split(',')
                    .map(|scope| scope.trim().trim_matches('\''))
                    .filter(|scope| !scope.is_empty())
                    .collect();
                account["scopes"] = serde_json::Value::String(scopes.join(","));
            }
        }
    }
    // An old gh with one account doesn't say it is the active one.
    if let [only] = accounts.as_mut_slice() {
        only["active"] = serde_json::Value::Bool(true);
    }
    serde_json::json!({ "hosts": { host: accounts } })
}

impl Accounts for Installed {
    fn scopes(&self, host: &str, login: &str) -> Option<Vec<String>> {
        let status = auth_json(host)?;
        let account = status["hosts"][host]
            .as_array()?
            .iter()
            .find(|account| account["login"].as_str() == Some(login))?;
        Some(
            account["scopes"]
                .as_str()?
                .split(',')
                .map(|scope| scope.trim().to_owned())
                .filter(|scope| !scope.is_empty())
                .collect(),
        )
    }

    fn logins(&self, host: &str) -> Vec<String> {
        let Some(status) = auth_json(host) else {
            return Vec::new();
        };
        let mut accounts: Vec<(bool, String)> =
            status["hosts"][host].as_array().map_or_default(|list| {
                list.iter()
                    .filter(|account| account["state"].as_str() == Some("success"))
                    .filter_map(|account| {
                        let login = account["login"].as_str()?.to_owned();
                        Some((account["active"].as_bool() != Some(true), login))
                    })
                    .collect()
            });
        accounts.sort();
        accounts.into_iter().map(|(_, login)| login).collect()
    }

    fn orgs(&self, host: &str, login: &str) -> Vec<String> {
        let Some(token) = token(host, login) else {
            return Vec::new();
        };
        let mut command = gh_command();
        command.args(["api", "--hostname", host, "user/orgs", "--jq", ".[].login"]);
        if host == "github.com" {
            command.env("GH_TOKEN", token);
        } else {
            command.env("GH_ENTERPRISE_TOKEN", token);
        }
        command.output().map_or_else(
            |_| Vec::new(),
            |output| {
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect()
            },
        )
    }
}

/// `gh` outside any repository, without prompts.
fn gh_command() -> std::process::Command {
    let mut command = crate::outside::command("gh");
    without_secrets(&mut command);
    command
        .current_dir(crate::default_dir())
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null());
    command
}

/// Takes the user's keys and tokens out of `command`'s environment: gh gets the chosen account's
/// token, and needs no other.
pub fn without_secrets(command: &mut std::process::Command) {
    for (name, _) in std::env::vars_os() {
        if crate::secrets::is_secret(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
}

/// The token of `login` on `host`, from gh's own store.
pub fn token(host: &str, login: &str) -> Option<String> {
    let output = gh_command()
        .args(["auth", "token", "--hostname", host, "--user", login])
        .output()
        .ok()?;
    let token = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !token.is_empty()).then_some(token)
}

/// Whether `args` asks `gh auth status`, which the gate answers itself ([`auth_status`]).
pub fn is_auth_status(args: &[String]) -> bool {
    let words: Vec<&str> = args
        .iter()
        .filter(|arg| !arg.starts_with('-'))
        .map(String::as_str)
        .take(2)
        .collect();
    words == ["auth", "status"]
}

/// The answer to `gh auth status`: which accounts are logged in to github.com (never a token),
/// and the identity git's commits use (`user.name` and `user.email`, if set).
pub fn auth_status(accounts: &dyn Accounts, identity: (Option<String>, Option<String>)) -> String {
    let logins = accounts.logins("github.com");
    let mut text = String::from("github.com\n");
    if logins.is_empty() {
        text.push_str("  Not logged in (the user can run `gh auth login`).\n");
    }
    for (index, login) in logins.iter().enumerate() {
        let active = if index == 0 { " (active)" } else { "" };
        let _ = writeln!(text, "  Logged in as {login}{active}");
    }
    if logins.len() > 1 {
        text.push_str(
            "  For each command the user picks the account it acts as; the active one stays.\n",
        );
    }
    match identity {
        (Some(name), Some(email)) => {
            let _ = writeln!(text, "\nGit commits are made as {name} <{email}>.");
        }
        _ => text.push_str(
            "\nGit has no user.name and user.email set: ask the user what commits should be made \
             as; don't make one up.\n",
        ),
    }
    text.push_str("Tokens are never shown here; they stay outside the sandbox.\n");
    text
}

/// The plan for a `gh` request, `None` for help and version (run in the sandbox), or why it is
/// refused.
pub fn plan(request: &Request, env: &Env) -> Result<Option<Plan>, String> {
    plan_with(request, &Installed, env)
}

/// [`plan`], with the accounts from `accounts`.
pub fn plan_with(
    request: &Request,
    accounts: &dyn Accounts,
    env: &Env,
) -> Result<Option<Plan>, String> {
    let args = &request.args;
    if args.is_empty()
        || args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--help" | "-h" | "--version"))
        || matches!(args[0].as_str(), "help" | "version" | "completion")
    {
        return Ok(None);
    }
    let mut call = Call::read(args)?;
    let mut plan = plan_in_place(request, &mut call, accounts)?;
    away_from_the_repository(&mut plan, &mut call, request, env)?;
    Ok(Some(plan))
}

/// gh moved to an empty folder: what it would have read in the repository, named.
fn away_from_the_repository(
    plan: &mut Plan,
    call: &mut Call,
    request: &Request,
    env: &Env,
) -> Result<(), String> {
    let project = project_of(request);
    let branch = || {
        env.sandboxed_output(
            &project,
            &request.cwd,
            &["symbolic-ref", "--short", "-q", "HEAD"],
            None,
        )
        .filter(|branch| !branch.is_empty())
    };
    // A body file is read in the sandbox and given on standard input.
    for (name, value) in &mut call.options {
        let Some(path) = value.as_mut().filter(|_| name == "body-file") else {
            continue;
        };
        let mut cat = std::process::Command::new(&env.exe);
        cat.arg(crate::cli::FLAG)
            .args(["run", "--cwd"])
            .arg(&project)
            .args(["--", "cat", "--"])
            .arg(request.cwd.join(&path))
            .stdin(std::process::Stdio::null());
        let output = cat.output().map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!("`gh`: the body file {path} couldn't be read."));
        }
        plan.stdin = Some(String::from_utf8_lossy(&output.stdout).into_owned());
        "-".clone_into(path);
    }
    let (group, command) = (call.group.as_str(), call.command.as_str());
    if group == "pr" && BRANCH_SELECTED.contains(&command) && call.words.is_empty() {
        let branch = branch().ok_or_else(|| {
            format!(
                "`gh pr {command}`: name the pull request (its number), or check out its branch."
            )
        })?;
        call.words.push(branch);
    } else if (group, command) == ("pr", "create") && !call.has("head") {
        let branch = branch().ok_or("`gh pr create` needs a branch checked out, or --head.")?;
        call.options.push(("head".to_owned(), Some(branch)));
    }
    plan.args = call.args();
    // Always named, and the one the question names.
    if takes_repo_option(&call.group) {
        plan.args.extend(["-R".to_owned(), plan.target.clone()]);
    }
    plan.cwd = env.nowhere();
    Ok(())
}

fn plan_in_place(
    request: &Request,
    call: &mut Call,
    accounts: &dyn Accounts,
) -> Result<Plan, String> {
    for (name, value) in &call.options {
        if name == "body-file" {
            check_file(value.as_deref(), request)?;
        }
    }
    let project = project_of(request);
    if !inside(&request.cwd, &project) {
        return Err(format!(
            "Pistachio runs `gh` outside the sandbox only in the session's folder ({}).",
            project.display()
        ));
    }
    // The repository's remotes, read as data.
    let repo = Repo::find(&request.cwd);
    match (call.group.as_str(), call.command.as_str()) {
        ("repo", "create") => return repo_create(request, call, &project, accounts),
        ("repo", "delete") => return repo_delete(request, call, repo.as_ref(), accounts),
        _ => {}
    }
    let named = if call.group == "repo" {
        match call.words.as_slice() {
            [] => None,
            [name] => Some(repository(name)?),
            _ => return Err("`gh repo view` takes one repository.".to_owned()),
        }
    } else {
        call.repository()?
    };
    let target = match named {
        Some(target) => target,
        None => repo
            .as_ref()
            .and_then(|repo| {
                repo.get("remote", Some("upstream"), "url")
                    .or_else(|| repo.get("remote", Some("origin"), "url"))
            })
            .ok_or_else(|| {
                "`gh` needs a GitHub repository: run it in a clone, or name one with -R owner/name."
                    .to_owned()
            })
            .and_then(|url| repository(&normalize_url(&url)))?,
    };
    call.check_links(&target)?;
    if call.group == "repo" {
        call.words = vec![target.clone()];
    }
    let (group, command) = (call.group.as_str(), call.command.as_str());
    let class = class_of(group, command).unwrap_or(Class::GhWrite);
    let title = match (group, command) {
        ("pr", "create") => format!("Open a pull request on {target}"),
        ("pr", "merge") => format!("Merge a pull request on {target}"),
        ("pr" | "issue", "comment") => format!("Comment on {target}"),
        ("pr", "close") => format!("Close a pull request on {target}"),
        ("issue", "create") => format!("Open an issue on {target}"),
        ("issue", "close") => format!("Close an issue on {target}"),
        ("run", "rerun") => format!("Run a workflow again on {target}"),
        ("workflow", "run") => format!("Start a workflow on {target}"),
        _ if class == Class::GhRead => format!("Read {group}s on {target} (gh {group} {command})"),
        _ => format!("gh {group} {command} on {target}"),
    };
    let mut plan = gh_plan(request, title, class, target);
    if let Some(title) = call.value("title") {
        // One line of the question, whatever is in it.
        let title = title.replace(char::is_control, " ");
        plan.details.push(format!("Title: {title}"));
    }
    if (group, command) == ("pr", "merge") {
        plan.warnings
            .push("Merges into the pull request's base branch on GitHub.".to_owned());
        if call.has("admin") {
            plan.warnings
                .push("--admin: also when its checks or reviews are missing.".to_owned());
        }
    }
    let host = plan
        .target
        .split('/')
        .next()
        .unwrap_or("github.com")
        .to_owned();
    plan.accounts = logged_in(accounts, &host)?;
    name_the_account(&mut plan);
    Ok(plan)
}

/// The accounts on `host`, or why there are none.
fn logged_in(accounts: &dyn Accounts, host: &str) -> Result<Vec<String>, String> {
    let logins = accounts.logins(host);
    if logins.is_empty() {
        return Err(format!(
            "gh isn't logged in to {host} on this computer; ask the user to run `gh auth login`."
        ));
    }
    Ok(logins)
}

/// With one account, the question says which (with several, each answer does).
fn name_the_account(plan: &mut Plan) {
    if let [account] = plan.accounts.as_slice() {
        plan.title = format!("{} as {account}", plan.title);
    }
}

fn gh_plan(request: &Request, title: String, class: Class, target: String) -> Plan {
    Plan {
        title,
        details: Vec::new(),
        warnings: Vec::new(),
        class,
        target,
        rememberable: true,
        program: "gh".to_owned(),
        args: request.args.clone(),
        cwd: request.cwd.clone(),
        stdin: None,
        accounts: Vec::new(),
        account: None,
        job: None,
        after: None,
    }
}

/// `gh repo create`: a new repository, asked about each time, as an account that may create it
/// for its owner.
fn repo_create(
    request: &Request,
    call: &mut Call,
    project: &Path,
    accounts: &dyn Accounts,
) -> Result<Plan, String> {
    let source = call.value("source").map(str::to_owned);
    if let Some(source) = &source
        && !inside(&request.cwd.join(source), project)
    {
        return Err(
            "`gh repo create --source` must be the session's folder or inside it.".to_owned(),
        );
    }
    let name = match call.words.as_slice() {
        [] => project.file_name().map_or_else(
            || "repository".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        [name] => name.clone(),
        _ => return Err("`gh repo create` takes one name.".to_owned()),
    };
    // Only on github.com, as the question says.
    let full = if name.contains('/') {
        name.clone()
    } else {
        format!("owner/{name}")
    };
    if full.matches('/').count() != 1 || repository(&full).is_err() {
        return Err(format!(
            "`{name}` can't be a repository's name on GitHub: give `name` or `owner/name`."
        ));
    }
    call.words = vec![name.clone()];
    let visibility = if call.has("public") {
        "public"
    } else if call.has("internal") {
        "internal"
    } else {
        "private"
    };
    let target = format!("github.com/{name}");
    let mut plan = gh_plan(
        request,
        format!("Create the {visibility} repository {name} on GitHub"),
        Class::GhWrite,
        target,
    );
    plan.rememberable = false;
    if visibility == "public" {
        plan.warnings.push("Public: anyone can see it.".to_owned());
    }
    // gh would add the remote itself, in the folder; that happens in the sandbox instead.
    if let Some(source) = source {
        let remote = call.value("remote").unwrap_or("origin").to_owned();
        plan.details
            .push(format!("Adds it as the remote {remote}."));
        plan.after = Some(After::AddRemote {
            dir: request.cwd.join(&source),
            remote,
            name: name.clone(),
        });
    }
    call.options
        .retain(|(option, _)| option != "source" && option != "remote");
    if let Some(template) = call.value("template") {
        plan.details
            .push(format!("With the files of the template {template}."));
    }
    // Who may create it: for `owner/name`, that owner or its members; else any account (the
    // repository is then that account's).
    let logins = logged_in(accounts, "github.com")?;
    plan.accounts = match name.split_once('/') {
        Some((owner, _)) => {
            let owner = owner.to_lowercase();
            let allowed: Vec<String> = logins
                .iter()
                .filter(|login| {
                    login.to_lowercase() == owner
                        || accounts
                            .orgs("github.com", login)
                            .iter()
                            .any(|org| org.to_lowercase() == owner)
                })
                .cloned()
                .collect();
            if allowed.is_empty() {
                return Err(format!(
                    "None of the user's GitHub accounts ({}) can create repositories in {owner}: \
                     none of them is {owner} or a member of it. Ask the user.",
                    logins.join(", ")
                ));
            }
            allowed
        }
        None => {
            for login in &logins {
                plan.details
                    .push(format!("As {login}: github.com/{login}/{name}"));
            }
            logins
        }
    };
    name_the_account(&mut plan);
    Ok(plan)
}

/// `gh repo delete`: asked about each time (never "always"), with the repository named in full;
/// the question is the confirmation, so `--yes` is added.
fn repo_delete(
    request: &Request,
    call: &mut Call,
    repo: Option<&Repo>,
    accounts: &dyn Accounts,
) -> Result<Plan, String> {
    let target = match call.words.as_slice() {
        [name] if name.contains('/') => repository(name)?.to_lowercase(),
        [name] => {
            return Err(format!(
                "Name the repository to delete in full: `gh repo delete <owner>/{name}`."
            ));
        }
        [] => repo
            .and_then(|repo| repo.get("remote", Some("origin"), "url"))
            .ok_or_else(|| {
                "Name the repository to delete: `gh repo delete <owner>/<name>`.".to_owned()
            })
            .and_then(|url| repository(&normalize_url(&url)))?,
        _ => return Err("`gh repo delete` takes one repository.".to_owned()),
    };
    let (host, name) = target.split_once('/').unwrap_or(("github.com", &target));
    let shown = if host == "github.com" {
        name.to_owned()
    } else {
        target.clone()
    };
    let mut plan = gh_plan(
        request,
        format!("Delete the repository {target}"),
        Class::GhWrite,
        target.clone(),
    );
    plan.rememberable = false;
    call.words = vec![shown];
    call.options = vec![("yes".to_owned(), None)];
    plan.warnings.push(
        "Deletes it on GitHub for good, with its issues, pull requests and releases. This can't \
         be undone."
            .to_owned(),
    );
    plan.details
        .push("The files in this folder stay as they are.".to_owned());
    // GitHub deletes only with the delete_repo permission: without it the user would allow it
    // for nothing. An account whose permissions gh doesn't say is offered.
    let logins = logged_in(accounts, host)?;
    plan.accounts = logins
        .iter()
        .filter(|login| {
            accounts
                .scopes(host, login)
                .is_none_or(|scopes| scopes.iter().any(|scope| scope == "delete_repo"))
        })
        .cloned()
        .collect();
    if plan.accounts.is_empty() {
        let (who, lacks) = if logins.len() == 1 {
            ("login", "doesn't")
        } else {
            ("logins", "don't")
        };
        return Err(format!(
            "The user's GitHub {who} ({}) {lacks} have the permission to delete repositories, so \
             GitHub would refuse. Tell the user they can add it once by running \
             `gh auth refresh -h {host} -s delete_repo` in their own terminal (it opens the \
             browser), then ask again.",
            logins.join(", ")
        ));
    }
    name_the_account(&mut plan);
    Ok(plan)
}

/// A file `gh` would read and send: only one in the session's folder.
fn check_file(value: Option<&str>, request: &Request) -> Result<(), String> {
    let project = project_of(request);
    match value {
        Some(path) if path != "-" && inside(&request.cwd.join(path), &project) => Ok(()),
        _ => Err(format!(
            "Pistachio runs `gh` outside the sandbox only with a body file in the session's folder \
             ({}); write the text there, or give it with --body.",
            project.display()
        )),
    }
}

#[cfg(test)]
#[cfg(unix)] // The gate is not used on Windows (no wrappers there yet).
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Two accounts; the company one is a member of `acme`.
    struct Fake;

    impl Accounts for Fake {
        fn logins(&self, _host: &str) -> Vec<String> {
            vec!["me".into(), "me-at-work".into()]
        }
        fn orgs(&self, _host: &str, login: &str) -> Vec<String> {
            if login == "me-at-work" {
                vec!["Acme".into()]
            } else {
                Vec::new()
            }
        }
    }

    /// One account.
    struct Single;

    impl Accounts for Single {
        fn logins(&self, _host: &str) -> Vec<String> {
            vec!["me".into()]
        }
        fn orgs(&self, _host: &str, _login: &str) -> Vec<String> {
            Vec::new()
        }
    }

    fn plan(request: &Request) -> Result<Option<Plan>, String> {
        plan_with(request, &Fake, &super::super::relay::test_env(&request.cwd))
    }

    fn plan_as(request: &Request, accounts: &dyn Accounts) -> Result<Option<Plan>, String> {
        plan_with(
            request,
            accounts,
            &super::super::relay::test_env(&request.cwd),
        )
    }

    #[test]
    fn deleting_a_repository_is_asked_each_time_and_named_in_full() {
        let (_dir, work) = work();
        let deleted = plan(&request(&work, &["repo", "delete", "A/App"]))
            .expect("allowed")
            .expect("gated");
        assert_eq!(deleted.target, "github.com/a/app");
        assert_eq!(deleted.class, Class::GhWrite);
        assert!(!deleted.rememberable);
        assert_eq!(deleted.args, ["repo", "delete", "a/app", "--yes"]);
        assert!(deleted.warnings[0].contains("can't be undone"));
        // This folder's repository, from its remote.
        let here = plan(&request(&work, &["repo", "delete", "--yes"]))
            .expect("allowed")
            .expect("gated");
        assert_eq!(here.target, "github.com/a/app");
        assert!(plan(&request(&work, &["repo", "delete", "app"])).is_err());
        assert!(plan(&request(&work, &["repo", "delete", "a/app", "--force"])).is_err());
    }

    /// Logins whose tokens may (`me-at-work`) or may not (`me`) delete repositories.
    struct Scoped(bool);

    impl Accounts for Scoped {
        fn logins(&self, _host: &str) -> Vec<String> {
            vec!["me".into(), "me-at-work".into()]
        }
        fn orgs(&self, _host: &str, _login: &str) -> Vec<String> {
            Vec::new()
        }
        fn scopes(&self, _host: &str, login: &str) -> Option<Vec<String>> {
            let mut scopes = vec!["repo".to_owned()];
            if self.0 && login == "me-at-work" {
                scopes.push("delete_repo".into());
            }
            Some(scopes)
        }
    }

    #[test]
    fn deleting_needs_the_permission_before_the_user_is_asked() {
        let (_dir, work) = work();
        let delete = request(&work, &["repo", "delete", "a/app"]);
        let only = plan_as(&delete, &Scoped(true))
            .expect("allowed")
            .expect("gated");
        assert_eq!(only.accounts, ["me-at-work"]);
        assert_eq!(
            only.title,
            "Delete the repository github.com/a/app as me-at-work"
        );
        let refused = plan_as(&delete, &Scoped(false)).unwrap_err();
        assert!(
            refused.contains("gh auth refresh -h github.com -s delete_repo"),
            "{refused}"
        );
        assert!(refused.contains("me, me-at-work"), "{refused}");
    }

    #[test]
    fn an_old_gh_is_read_from_its_text() {
        let text = "github.com\n  ✓ Logged in to github.com account seba2390 (/home/a/.config/gh/hosts.yml)\n  - Active account: true\n  - Git operations protocol: https\n  - Token: gho_****\n  - Token scopes: 'gist', 'read:org', 'repo', 'workflow'\n\n  ✓ Logged in to github.com account work (keyring)\n  - Active account: false\n  X Failed to log in to github.com account gone (keyring)\n";
        let json = auth_from_text("github.com", text);
        let accounts = json["hosts"]["github.com"].as_array().unwrap();
        assert_eq!(accounts.len(), 3);
        assert_eq!(accounts[0]["login"], "seba2390");
        assert_eq!(accounts[0]["active"], true);
        assert_eq!(accounts[0]["scopes"], "gist,read:org,repo,workflow");
        assert_eq!(accounts[1]["active"], false);
        assert_eq!(accounts[2]["state"], "error");
        let older = auth_from_text(
            "github.com",
            "github.com\n  ✓ Logged in to github.com as ana (oauth_token)\n",
        );
        assert_eq!(older["hosts"]["github.com"][0]["login"], "ana");
        assert_eq!(older["hosts"]["github.com"][0]["active"], true);
    }

    #[test]
    fn auth_status_names_accounts_and_identity_but_no_token() {
        let args = |list: &[&str]| list.iter().map(|&arg| arg.to_owned()).collect::<Vec<_>>();
        assert!(is_auth_status(&args(&["auth", "status"])));
        assert!(is_auth_status(&args(&["auth", "status", "--show-token"])));
        assert!(!is_auth_status(&args(&["auth", "token"])));
        assert!(!is_auth_status(&args(&["pr", "status"])));
        let text = auth_status(&Fake, (Some("Ana".into()), Some("ana@example.com".into())));
        assert!(text.contains("Logged in as me (active)"), "{text}");
        assert!(text.contains("Logged in as me-at-work\n"), "{text}");
        assert!(text.contains("Ana <ana@example.com>"), "{text}");
        let text = auth_status(&Single, (None, None));
        assert!(text.contains("don't make one up"), "{text}");
    }

    fn request(cwd: &Path, args: &[&str]) -> Request {
        Request {
            tool: "gh".into(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            cwd: cwd.to_path_buf(),
            project: Some(cwd.to_path_buf()),
            stdin: None,
            account: None,
            approved: None,
        }
    }

    fn work() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let work = dir.path().canonicalize().expect("canonical");
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["remote", "add", "origin", "git@github.com:a/app.git"],
        ] {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&work)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .status()
                .expect("git");
            assert!(status.success());
        }
        (dir, work)
    }

    #[test]
    fn reading_and_changing_on_github() {
        let (_dir, work) = work();
        let view = plan(&request(&work, &["pr", "view", "12"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            (view.class, view.target.as_str()),
            (Class::GhRead, "github.com/a/app")
        );
        let create = plan(&request(
            &work,
            &["pr", "create", "--title", "Fix it", "--body", "x"],
        ))
        .unwrap()
        .unwrap();
        assert_eq!(create.title, "Open a pull request on github.com/a/app");
        assert_eq!(create.details, ["Title: Fix it"]);
        assert_eq!(create.class, Class::GhWrite);
        let other = plan(&request(&work, &["-R", "b/lib", "issue", "list"]))
            .unwrap()
            .unwrap();
        assert_eq!(other.target, "github.com/b/lib");
        assert_eq!(plan(&request(&work, &["--version"])), Ok(None));
    }

    #[test]
    fn logins_api_and_files_elsewhere_are_refused() {
        let (_dir, work) = work();
        for args in [
            &["auth", "token"][..],
            &["api", "user"],
            &["secret", "list"],
            &["pr", "create", "--body-file", "/Users/a/.ssh/id_rsa"],
            &["issue", "create", "-F", "-"],
            &["repo", "create", "x", "--push"],
            &["repo", "create", "x", "--clone"],
        ] {
            assert!(plan(&request(&work, args)).is_err(), "{args:?}");
        }
        // A body file is read in the sandbox and given on standard input.
        std::fs::write(work.join("notes.md"), "The notes").expect("write");
        let create = plan(&request(
            &work,
            &["pr", "create", "--title", "T", "--body-file=notes.md"],
        ))
        .unwrap()
        .unwrap();
        assert_eq!(create.stdin.as_deref(), Some("The notes"));
        assert!(
            create
                .args
                .windows(2)
                .any(|pair| pair == ["--body-file", "-"])
        );
        assert!(plan(&request(&work, &["pr", "create", "--title", "T", "--fill"])).is_err());
    }

    #[test]
    fn options_are_read_the_way_gh_reads_them() {
        let (_dir, work) = work();
        std::fs::write(work.join("notes.md"), "The notes").expect("write");
        let args = |list: &[&str]| plan(&request(&work, list)).unwrap().unwrap().args;
        // Short, glued and in one word: written out.
        assert_eq!(
            args(&["pr", "list", "-L5", "-dsopen"]),
            [
                "pr",
                "list",
                "--limit",
                "5",
                "--draft",
                "--state",
                "open",
                "-R",
                "github.com/a/app"
            ]
        );
        let create = plan(&request(&work, &["pr", "create", "-tT", "-dFnotes.md"]))
            .unwrap()
            .unwrap();
        assert_eq!(create.stdin.as_deref(), Some("The notes"));
        assert_eq!(create.details, ["Title: T"]);
        // A file elsewhere, however it is given; what isn't on the list; what reads more than
        // the question says.
        for list in [
            &["pr", "create", "-tT", "-F/etc/hosts"][..],
            &["pr", "create", "-tT", "-dF", "/etc/hosts"],
            &["pr", "create", "-tT", "-bB", "--attach", "/etc/hosts"],
            &["issue", "create", "--recover=/etc/hosts"],
            &["pr", "view", "1", "--web"],
            &["pr", "comment", "1", "-e"],
            &["pr", "list", "--json", "title", "--jq", "env.HOME"],
            &["pr", "list", "--json", "title", "-q$ENV.HOME"],
            &["pr", "list", "-S", "repo:b/lib secret"],
            &["workflow", "run", "ci.yml", "-Fkey=@/etc/hosts"],
            &["workflow", "run", "ci.yml", "--json"],
            &["pr", "view", "1", "--", "--web"],
        ] {
            assert!(plan(&request(&work, list)).is_err(), "{list:?}");
        }
        assert_eq!(
            args(&["workflow", "run", "ci.yml", "-F", "key=value"])[3..5],
            ["--field", "key=value"]
        );
    }

    #[test]
    fn the_question_names_the_repository_gh_uses() {
        let (_dir, work) = work();
        let target = |list: &[&str]| plan(&request(&work, list)).map(|plan| plan.unwrap().target);
        let lib = Ok("github.com/b/lib".to_owned());
        assert_eq!(target(&["pr", "list", "-Rb/lib"]), lib);
        assert_eq!(target(&["pr", "list", "-R=b/lib"]), lib);
        assert_eq!(
            target(&["pr", "view", "https://github.com/b/lib/pull/3"]),
            lib
        );
        assert_eq!(target(&["repo", "view", "b/lib"]), lib);
        assert_eq!(target(&["repo", "view", "https://github.com/b/lib"]), lib);
        for list in [
            &[
                "-R",
                "a/app",
                "pr",
                "close",
                "https://github.com/b/lib/pull/3",
            ][..],
            &["pr", "list", "-R", "a/app", "--repo", "b/lib"],
            &["pr", "view", "https://github.com@other.host/b/lib/pull/3"],
            &["pr", "list", "-R", "a/app?x"],
            &["repo", "view", "lib"],
            &[
                "issue",
                "edit",
                "1",
                "--parent",
                "https://github.com/b/lib/issues/3",
            ],
        ] {
            assert!(target(list).is_err(), "{list:?}");
        }
        // A value isn't taken for the new repository's name.
        let create = plan(&request(&work, &["repo", "create", "-d", "about", "tool"]))
            .unwrap()
            .unwrap();
        assert_eq!(create.target, "github.com/tool");
        assert!(plan(&request(&work, &["repo", "create", "other.host/b/tool"])).is_err());
    }

    #[test]
    fn gh_runs_away_from_the_repository() {
        let (_dir, work) = work();
        let view = plan(&request(&work, &["pr", "view", "--comments"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            view.args,
            ["pr", "view", "main", "--comments", "-R", "github.com/a/app"]
        );
        assert!(view.cwd.ends_with("gate-empty"), "{}", view.cwd.display());
        let numbered = plan(&request(&work, &["pr", "merge", "12", "--squash"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            numbered.args,
            ["pr", "merge", "12", "--squash", "-R", "github.com/a/app"]
        );
        let create = plan(&request(
            &work,
            &["pr", "create", "--title", "T", "--body", "B"],
        ))
        .unwrap()
        .unwrap();
        assert!(create.args.ends_with(&[
            "--head".to_owned(),
            "main".to_owned(),
            "-R".to_owned(),
            "github.com/a/app".to_owned()
        ]));
        let repo = plan(&request(&work, &["repo", "view"])).unwrap().unwrap();
        assert_eq!(repo.args, ["repo", "view", "github.com/a/app"]);
    }

    #[test]
    fn creating_a_repository_is_asked_each_time() {
        let (_dir, work) = work();
        let create = plan(&request(
            &work,
            &[
                "repo",
                "create",
                "tool",
                "--public",
                "--source=.",
                "--remote=origin",
            ],
        ))
        .unwrap()
        .unwrap();
        assert_eq!(create.title, "Create the public repository tool on GitHub");
        assert!(!create.rememberable);
        assert_eq!(create.warnings, ["Public: anyone can see it."]);
        assert_eq!(create.accounts, ["me", "me-at-work"]);
        assert!(
            create
                .details
                .contains(&"As me-at-work: github.com/me-at-work/tool".to_owned())
        );
        // The remote is added in the sandbox afterwards, not by gh.
        assert_eq!(create.args, ["repo", "create", "tool", "--public"]);
        assert_eq!(
            create.after,
            Some(After::AddRemote {
                dir: work.join("."),
                remote: "origin".to_owned(),
                name: "tool".to_owned(),
            })
        );
    }

    #[test]
    fn a_company_repository_only_as_a_member() {
        let (_dir, work) = work();
        let create = plan(&request(
            &work,
            &["repo", "create", "acme/tool", "--private"],
        ))
        .unwrap()
        .unwrap();
        assert_eq!(create.accounts, ["me-at-work"]);
        assert_eq!(
            create.title,
            "Create the private repository acme/tool on GitHub as me-at-work"
        );
        let refused = plan(&request(
            &work,
            &["repo", "create", "other-co/tool", "--private"],
        ))
        .unwrap_err();
        assert!(refused.contains("me, me-at-work"), "{refused}");
    }

    #[test]
    fn the_account_is_named_or_chosen() {
        let (_dir, work) = work();
        let both = plan(&request(&work, &["pr", "list"])).unwrap().unwrap();
        assert_eq!(both.accounts, ["me", "me-at-work"]);
        assert_eq!(both.title, "Read prs on github.com/a/app (gh pr list)");
        let one = plan_as(&request(&work, &["pr", "list"]), &Single)
            .unwrap()
            .unwrap();
        assert_eq!(one.title, "Read prs on github.com/a/app (gh pr list) as me");
    }
}
