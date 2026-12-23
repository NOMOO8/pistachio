# Sandboxing & Security

What the agent can do on this computer in Code sessions. Sessions on SSH hosts run there,
outside this sandbox. Chats can't reach your files at all: their only tools are web search,
Python in a sealed interpreter and, when you switch it on, [image generation](image-generation.md),
which saves pictures only to Pistachio's own folder.

The settings are saved in `~/.pi/agent/pistachio/sandbox/settings.json` and read by every
command, so changes apply from the next command, also in running sessions.

## Sandbox

```{image} /_static/screenshots/security-sandbox-light.webp
:class: shot only-light
:alt: The Sandbox section
```

```{image} /_static/screenshots/security-sandbox-dark.webp
:class: shot only-dark
:alt: The Sandbox section
```

The top of the page says which sandbox this computer has: **Seatbelt** on macOS, **bubblewrap**
on Linux, or **Landlock** where bubblewrap is missing or not allowed to run (for example
Ubuntu's AppArmor, or containers). Where bubblewrap is missing, it shows the command that
installs it.

On Windows it is **low integrity**: commands run with your rights lowered, so Windows lets them
change only what Pistachio labels for them (the session's folder, the folders that may be
changed in **Files** below, and a temporary folder of their own), and never read the hidden
paths (keys and logins). Pistachio sets those labels on the folders, and takes them away when a
folder is no longer open, so the first command in a large folder can take a moment. Unlike on
macOS and Linux, commands can still read your other files, and they can reach any site: Windows
can't take the network from one program without administrator rights, so
[Internet](#internet) below has no effect there. The page says so. Asking you before
`git push` and watching commands in the background aren't on Windows yet.

Sandbox Code sessions
: On by default. Every `bash` command the agent runs, and every command it
  [watches](tools.md#watching-commands-in-the-background), goes through the sandbox, and pi's file
  tools (`read`, `write`, `edit`, and `grep`, `find`, `ls` when turned on) keep to the same
  rules. Not sandboxed: pi itself, its logins and model requests, MCP servers, other extensions,
  and the commands you run yourself with `!`.

In a session, a shield next to the folder in the message box shows the sandbox ("Some sites",
"No network" or "No sandbox" when that applies). Its menu runs that folder without a sandbox
(or with one again) and opens this page. When the sandbox blocks a call, the chat says so under
it, with a button that allows reading (or changing) the folder it tried to use.

### Asking you for help

When the sandbox blocks something the task needs and there is no reasonable way to do it inside
the sandbox (installing a system tool, say), the model can hand that step to you with
`request_user_help`. A pill slides up above the message box: **Needs your help:** and what to do,
with the command the sandbox blocked and how long it has waited below.
The button on its edge (or a click on the title) opens the details:

- **What the model says:** why it needs this, and a command it suggests, if it has one.
- **What the sandbox blocked:** the command the sandbox stopped last in this turn, the folder it
  ran in and its error, as the sandbox saw them, not as the model tells it.

**Copy command** copies the suggested command (or else the blocked one) for you to run yourself,
if you agree with it. **Done** tells the model you did it; **Dismiss** (or Esc) tells it you
won't, and it is told not to ask again or work around the sandbox. Nothing runs for you, and the
pill never asks for passwords or keys. Stopping the agent removes it.

The tool is offered only while the sandbox is on for the session's folder, and has a switch in
[Settings → Tools → Code](tools.md#code).

## Files

```{image} /_static/screenshots/security-files-light.webp
:class: shot only-light
:alt: The Files section with tool folders
```

```{image} /_static/screenshots/security-files-dark.webp
:class: shot only-dark
:alt: The Files section with tool folders
```

Your home folder is hidden from the agent, except the session's folder (for a subfolder of a
repository, the whole repository) and what you allow here. Programs and system files outside
the home folder stay readable, since commands need them. Changes are allowed only in the
session's folder, temporary folders, the git folder its commits need, and the folders you allow
to change.

Let tools use their folders
: On by default. Commands may use the folders where tools like cargo, npm and git keep their
  programs, settings and caches. The **Tool folders** list starts with what this computer has: caches to
  write (`~/.cargo`, `~/.npm`, `~/.cache`, …), programs and settings to read (`~/.nvm`,
  `~/.local`, `~/.gitconfig`, …) and the `$PATH` folders in your home folder.

Allowed folders
: Folders outside the session's folder the agent may read, or also write.

In both lists, tick **Read** and **Write** per folder, remove a folder with the trash can, and add
one with **+**.

Always hidden, also inside an allowed folder: `~/.ssh`, `~/.aws`, `~/.azure`,
`~/.config/gcloud`, `~/.gnupg`, `~/.config/gh`, `~/.docker/config.json`, `~/.kube`, `~/.netrc`,
`~/.git-credentials`, `~/.npmrc`, `~/.pypirc`, the saved logins of cargo, gem and Hugging Face,
password stores, keychains and pi's `auth.json`.
Environment variables that hold keys and tokens (names ending in `_API_KEY`, `_TOKEN`,
`_SECRET`, …) are removed from commands. pi keeps them for its model requests.

Commands also can't reach programs that would act for them outside the sandbox: the SSH agent,
Docker and Podman, your own `tmux` and `screen` sessions, and on Linux your desktop's services. So
`docker` doesn't work in a sandboxed session. To allow it, add its socket to **Allowed folders**
(`/var/run/docker.sock`, or the one `docker context ls` shows); a container can then read and
change any of your files. On macOS, `open` and AppleScript can't start or control apps either.
Landlock can't close off sockets; bubblewrap and Seatbelt do.

## Internet

```{image} /_static/screenshots/security-internet-light.webp
:class: shot only-light
:alt: The Internet section
```

```{image} /_static/screenshots/security-internet-dark.webp
:class: shot only-dark
:alt: The Internet section
```

Allowed websites
: **None** (the default): a command reaches a website only once you allow it. The first time a
  conversation's commands use a site, you're asked in the conversation: **Allow** (for that
  conversation), **Always** (for this folder), or **Don't allow** (the command gets an HTTP 403).
  Connections made at once share one question.

  **All**: commands can reach every website.

  **Custom**: the websites listed reach through without asking; for others you're asked. The
  list starts with where code and packages come from (GitHub, npm, PyPI, crates.io, Go,
  RubyGems, Maven).

A website is allowed as a whole, since HTTPS doesn't show pages: `github.com`, or
`github.com/*` with its subdomains. The field checks an address as you type it and looks the
name up.

**Allowed when asked** lists the sites you allowed with "Always", per folder,
each removable.

None and Custom work through a proxy in Pistachio. Commands find it through `HTTPS_PROXY` and
the like, which curl, git, npm, pip and cargo use; tools that ignore those get no network. On
Linux, Landlock needs Linux 6.7 to limit the network.

## Git and GitHub

```{image} /_static/screenshots/security-git-light.webp
:class: shot only-light
:alt: The Git and GitHub section
```

```{image} /_static/screenshots/security-git-dark.webp
:class: shot only-dark
:alt: The Git and GitHub section
```

Your git and GitHub logins never enter the sandbox. Local git (commit, branch, merge, rebase,
log, …) runs in the sandbox as usual. When the agent needs your logins, you're asked, and it is
done outside the sandbox; the agent sees only what it prints. That covers:

- git's `clone`, `fetch`, `pull`, `push`, `ls-remote` and `submodule update`, and git-lfs;
- `gh` for a repository: reading pull requests, issues, runs and releases; opening, commenting
  on, closing or merging pull requests and issues; creating a repository, or deleting one
  (asked every time). `gh api`, logins and secrets are not run;
- signing a commit or tag with your GPG or SSH key.

The question is a card above the message box that says exactly what will happen: the commits,
the branch, the remote's real address, and whether it is a force push or a push to the default
branch. Its second line shows the first detail and how long it has waited. Answer **Allow**
(green), **Always** (blue; for that folder, that remote and that kind of action) or **Don't
allow** (red). Its icon is violet for git and GitHub, blue for a website, and amber when something
needs care. With several GitHub accounts, the card offers each, and the
command runs with that account only.

The gate accepts only these commands and a list of their options, and only for remote servers.
git with your keys never works in the agent's repository: Pistachio keeps its own copy of each
remote, per folder, out of the sandbox's reach. Fetches, pulls, clones and LFS downloads come in
through that copy, and pushes go out from it, with hooks off. So nothing the agent writes into its
repository's settings can run a program with your keys. If the repository changes while you're
asked, the command doesn't run. `gh pr create` needs `--title` and `--body` (or `--body-file`).
`gh` runs without options that open a browser or an editor or read other files (`--web`,
`--editor`, `--attach`), and for one repository at a time: the one the question names.

What Pistachio runs outside the sandbox (git, `gh`, `gpg`, `ssh-keygen`) is not looked for in
folders commands may change, such as `~/.cargo/bin`. The git behind the changes panel starts no
program that the repository's settings name, except filters from your own settings, such as
git-lfs.

**Allowed with your keys** lists what you allowed with "Always", per folder,
each removable.

## A folder's own pi files

```{image} /_static/screenshots/security-project-files-light.webp
:class: shot only-light
:alt: The section on a folder's own pi files
```

```{image} /_static/screenshots/security-project-files-dark.webp
:class: shot only-dark
:alt: The section on a folder's own pi files
```

A folder's `.pi` subfolder can bring its own extensions (code that runs inside pi), MCP servers,
skills and settings. pi loads them only for folders you trust (on the Skills page, or `/trust`
in the terminal). `AGENTS.md` and `CLAUDE.md` are always read. Changes apply to sessions started
afterwards.

Without a decision
: pi's `defaultProjectTrust` setting: **Load only after I trust the folder**, **Always load**
  or **Never load**.

Decisions
: The trust decisions saved in pi's `trust.json`, each removable. A decision covers the folder's
  subfolders.
