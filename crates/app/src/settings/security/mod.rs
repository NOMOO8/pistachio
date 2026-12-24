//! Settings → Sandboxing & Security: the sandbox the agent's tools run in (local Code sessions),
//! what it may use (folders, the network) and which project files pi loads (its project trust).
//! The state is [`crate::pi::security::Security`].

mod files;
mod gate;
mod internet;
mod lists;
mod project_trust;

use std::path::Path;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use sandbox::{Backend, Network};

use crate::pi::security::{Security, TrustDefault, security, tilde};
use widgets::AppIcon;
use widgets::theme::palette;

use files::{allowed_folders, tool_folders};
use gate::{allowed_when_asked, gate_diagram};
pub(super) use internet::add_site;
use internet::{network_choice, sites};
use project_trust::trusted;

/// `site_input` is the allowlist's field (the view keeps it, with its text).
pub(super) fn page(site_input: Entity<InputState>) -> SettingPage {
    SettingPage::new(widgets::i18n::t("Sandboxing & Security"))
        .icon(AppIcon::ShieldCheck).topics(["permission", "privacy", "private", "safe", "safety", "protect", "protection", "access", "restrict", "block", "danger", "hacker", "malware", "virus", "secure", "confidential", "secrets", "sensitive", "GDPR", "antivirus", "hack", "attack", "ransomware", "damage", "harm", "dangerous", "trust", "untrusted", "protect my computer", "steal", "jail"])
        .description(widgets::i18n::t(
            "What the agent can do on this computer in Code sessions. Sessions on SSH hosts run \
             there. Chats can't reach your files: their only tools are web search and Python in \
             a sealed interpreter (no files, network or programs).",
        ))
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Sandbox")).topics(["isolate", "protection", "safe", "container", "Docker", "lock", "isolation", "isolated", "jail", "VM", "virtual machine", "contained", "shell", "commands"])
                .item(
                    SettingItem::render(|_, _, cx| status(cx))
                        .keywords(["sandbox", "Seatbelt", "bubblewrap", "Landlock"]),
                )
                .item(
                    SettingItem::new(
                        widgets::i18n::t("Sandbox Code sessions"),
                        super::view::hover_switch(
                            "sandbox-enabled", "Sandbox Code sessions",
                            |cx| read(cx, |s| s.settings.enabled),
                            |on, cx| change(cx, |settings| settings.enabled = on),
                        ),
                    )
                    .description(widgets::i18n::t(
                        "The agent's commands run in a sandbox, and its file tools keep to the same \
                         rules. Changes apply from the next command, also in running sessions. \
                         pi itself, its logins and model requests, MCP servers and the commands you \
                         run yourself with ! are not sandboxed.",
                    )).topics(["isolate", "protection", "safe", "container", "shell", "terminal", "permission", "VM", "virtual machine", "isolation", "commands", "dangerous", "jail"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Files")).topics(["folder", "permission", "access", "privacy", "read", "write", "delete", "documents", "disk", "directory", "path", "secret", "secrets", "env file", "dotfiles", "desktop", "downloads", "read only", "writable", "denied", "hide", "overwrite", "remove"])
                .description(widgets::i18n::t(
                    "Your home folder is hidden from the agent, except the session's folder and \
                     what you allow here. Programs and system files outside it stay readable, \
                     since commands need them. Changes are allowed only in the session's \
                     folder, temporary files and the git folder its commits need, plus what you \
                     allow to change.",
                ))
                .item(
                    SettingItem::new(
                        widgets::i18n::t("Let tools use their folders"),
                        super::view::hover_switch(
                            "sandbox-tool-folders", "Let tools use their folders",
                            |cx| read(cx, |s| s.settings.tool_folders),
                            |on, cx| change(cx, |settings| settings.tool_folders = on),
                        ),
                    )
                    .description(widgets::i18n::t(
                        "Commands may use the folders where tools like cargo, npm and git keep \
                         their programs, settings and caches.",
                    )).topics(["permission", "access", "node", "python", "rust", "package manager", "build", "pip", "Homebrew", "brew", "yarn", "pnpm", "uv", "conda", "go", "gradle", "packages", "dependencies", "package cache", "install fails", "compiler"]),
                )
                .item(SettingItem::render(|_, _, cx| tool_folders(cx)).keywords([
                    "tools", "cargo", "npm", "nvm", "cache",
                ]))
                .item(SettingItem::render(|_, _, cx| allowed_folders(cx)).keywords([
                    "allow", "folder", "read", "write", "hidden", "home",
                ])),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Internet")).about("Which websites the agent's commands may reach: the ones you allow, or all.").topics(["website", "online", "firewall", "block", "download", "wifi", "connection", "permission", "network access", "whitelist", "blacklist", "denylist", "domain", "hosts", "curl", "offline", "exfiltrate", "traffic", "ports", "packages"])
                .item(
                    SettingItem::render(|_, _, cx| network_choice(cx))
                        .keywords(["network", "internet", "sites", "proxy"]),
                )
                .item(
                    SettingItem::render(move |_, window, cx| sites(&site_input, window, cx))
                        .keywords(["allowlist", "sites", "domains", "url"]),
                )
                .item(
                    SettingItem::render(|_, _, cx| allowed_when_asked(true, cx))
                        .keywords(["sites", "allowed", "always", "asked"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("Git and GitHub")).about("Also signing commits and tags with your SSH key.").topics(["ssh", "repository", "branch", "fork", "pull request", "version control", "GitLab", "login", "password", "token", "credentials", "GPG", "merge", "rebase", "commit", "commits", "signing", "signature", "force push", "main branch", "remote", "SSH agent", "Bitbucket", "PR", "pull requests", "checkout", "stash", "deploy key", "protected branch", "release"])
                .description(widgets::i18n::t(
                    "Your git and GitHub logins never enter the sandbox. When the agent needs them \
                     (push, pull, clone, gh, signing commits), you're asked, and it's done outside \
                     the sandbox; the agent sees only what it prints.",
                ))
                .item(SettingItem::render(|_, _, cx| gate_diagram(cx)))
                .item(SettingItem::render(|_, _, cx| allowed_when_asked(false, cx)).keywords([
                    "git", "push", "pull", "clone", "github", "gh", "sign", "keys", "approve",
                ])),
        )
        .group(
            SettingGroup::new()
                .title(widgets::i18n::t("A folder's own pi files")).topics(["trust", "plugin", "addon", "MCP", "skill", "AGENTS.md", "repository", "permission", "trusted folder", "cloned", "unknown", "untrusted", "malicious", "project extensions", "hooks", "local settings", "prompts", ".pi"])
                .description(widgets::i18n::t(
                    "A folder's .pi subfolder can bring its own extensions (code that runs inside \
                     pi), MCP servers, skills and settings. pi loads them only for folders you \
                     trust (on the Skills page, or /trust in the terminal). AGENTS.md and \
                     CLAUDE.md are always read. Changes apply to sessions started afterwards.",
                ))
                .item(
                    SettingItem::new(
                        widgets::i18n::t("Without a decision"),
                        SettingField::dropdown(
                            TrustDefault::ALL
                                .into_iter()
                                .map(|value| (value.id().into(), value.label().into()))
                                .collect(),
                            |cx| read(cx, |s| s.trust_default).id().into(),
                            |value, cx| {
                                let value = TrustDefault::from_id(value.as_ref());
                                security(cx).update(cx, |s, cx| s.set_trust_default(value, cx));
                            },
                        ),
                    )
                    .description(widgets::i18n::t("pi's defaultProjectTrust setting."))
                    .keywords(["trust", "folder", "project", "defaultProjectTrust", "extensions"]).topics(["plugin", "addon", "MCP", "skill", "permission", "safe", "allow", "untrusted", "unknown", "cloned", "default", "ask", "never"]),
                )
                .item(SettingItem::render(|_, _, cx| trusted(cx)).keywords(["trusted"])),
        )
}

/// Reads the state (made when the Settings page opened).
fn read<T: Default>(cx: &App, f: impl FnOnce(&Security) -> T) -> T {
    crate::pi::security::existing(cx).map_or_else(T::default, |state| f(state.read(cx)))
}

fn change(cx: &mut App, f: impl FnOnce(&mut sandbox::Settings)) {
    security(cx).update(cx, |s, cx| s.update(cx, f));
}

/// Which sandbox this computer has, and what to do when it has none.
fn status(cx: &mut App) -> AnyElement {
    let state = security(cx).read(cx);
    let theme = cx.theme();
    let (warning, success) = (palette(cx).warning, palette(cx).success);
    let enabled = state.settings.enabled;
    let (line, color, problem, fix) = match &state.status {
        None => (
            widgets::i18n::t("Checking the sandbox…"),
            theme.muted_foreground,
            None,
            None,
        ),
        Some(status) => match &status.backend {
            Some(backend) if enabled => (
                widgets::i18n::tf("Commands run in a sandbox ({}).", &[&backend.label()]),
                success,
                match backend {
                    // Why not bubblewrap; on Windows, what it leaves (reading files, the network).
                    Backend::Landlock | Backend::LowIntegrity => status
                        .problem
                        .clone()
                        .map(|problem| capitalize(&problem) + "."),
                    _ => None,
                },
                status.fix.clone(),
            ),
            Some(backend) => (
                widgets::i18n::tf(
                    "The sandbox is off. This computer has {}.",
                    &[&backend.label()],
                ),
                warning,
                None,
                None,
            ),
            None => (
                widgets::i18n::t("Commands are not sandboxed on this computer."),
                warning,
                status
                    .problem
                    .clone()
                    .map(|problem| capitalize(&problem) + "."),
                status.fix.clone(),
            ),
        },
    };
    v_flex()
        .w_full()
        .gap_1()
        .py_1()
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .debug_selector(|| "sandbox-status".into())
                        .child(line),
                )
                .child(
                    Button::new("sandbox-check-again")
                        .label(widgets::i18n::t("Check again"))
                        .xsmall()
                        .ghost()
                        .disabled(state.status.is_none())
                        .on_click(|_, _, cx| security(cx).update(cx, Security::check)),
                ),
        )
        .when_some(problem, |this, problem| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(problem),
            )
        })
        .when_some(fix, |this, fix| {
            this.child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(widgets::i18n::t("To use bubblewrap:"))
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.foreground)
                            .child(fix.clone()),
                    )
                    .child(
                        Button::new("sandbox-copy-fix")
                            .label(widgets::i18n::t("Copy"))
                            .xsmall()
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(fix.clone()));
                            }),
                    ),
            )
        })
        .into_any_element()
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
