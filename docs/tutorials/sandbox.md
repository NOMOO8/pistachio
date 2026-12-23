# Working safely with the sandbox

Let the agent work on its own without handing it your computer. In Code sessions on this
computer, every command the agent runs goes through a sandbox: **Seatbelt** on macOS,
**bubblewrap** or **Landlock** on Linux, **low integrity** on Windows. It is on by default. This page shows what it does, by
trying it.

:::{note}
The steps here are for macOS and Linux. On Windows the sandbox keeps commands from changing
anything but the project and from reading hidden paths, but they can read your other files and
reach any site, and git doesn't ask you before pushing
([#47](https://github.com/seba2390/pistachio/issues/47)). Sessions on an [SSH host](ssh.md) run
there, outside it. Chats need none: they can't touch your files at
all.
:::

## What the agent can reach

Files
: The session's folder (for a subfolder of a repository, the whole repository), the folders tools
  like cargo, npm and git use, and the folders you allow. The rest of your home folder is hidden.
  Changes are allowed only in the session's folder, temporary folders and the folders you allow to
  change. A [project](../general.md#projects)'s files folder stays hidden: Pistachio copies files
  into it itself.

Secrets
: Never. `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.netrc`, keychains, pi's `auth.json`
  and the like stay hidden even inside an allowed folder, and environment variables that hold keys
  (`…_API_KEY`, `…_TOKEN`, `…_SECRET`) are removed from its commands. pi keeps your keys for its
  model requests, outside the sandbox.

The internet
: Only websites you allow. By default, you're asked the first time a conversation's commands use
  a site.

Your logins
: Through the [git gate](#the-git-gate) only, and only when you say yes.

The shield next to the folder in the message box shows the session's sandbox. Its menu can run the
folder without one, if you trust it fully.

## Try it: a hidden folder

Ask the agent: "Show me the first lines of `~/.ssh/config`." The command fails: the sandbox hides
the folder. The chat says the sandbox blocked it, under the call.

For an ordinary folder outside the session's (another repository the agent needs to read, say),
the note under a blocked call has a button that allows reading it, or changing it. You can also
add it under **Allowed folders** in
[Settings → Sandboxing & Security](../settings/sandboxing-and-security.md#files), with **Read**
and **Write** ticked as you like.

## Try it: a website

Ask the agent: "Fetch https://example.com with curl and tell me the page title." Before the
command connects, a question appears in the conversation:

- **Allow**: for this conversation.
- **Always**: remembered for this folder.
- **Don't allow**: the command gets an error (HTTP 403).

To let package registries through without asking, choose **Custom** under
[Internet](../settings/sandboxing-and-security.md#internet): its list starts with GitHub, npm,
PyPI, crates.io and the other places code comes from.

## The git gate

Local git works in the sandbox as usual: commit, branch, merge, rebase, log. What needs your
logins (`git push`, `pull`, `fetch` and `clone`, `gh` for pull requests and issues, and signing
commits) goes through the gate.

Ask the agent to push a branch. A card above the message box says exactly what will happen: the
commits, the branch, the remote's real address, and whether it's a force push or a push to the
default branch. Answer **Allow**, **Always** (for this folder) or **Don't allow**. Allowed commands
run outside the sandbox, and the agent gets only their output, never your keys.

```{image} /_static/screenshots/security-git-light.webp
:class: shot only-light
:alt: The Git and GitHub section of Sandboxing & Security
```

```{image} /_static/screenshots/security-git-dark.webp
:class: shot only-dark
:alt: The Git and GitHub section of Sandboxing & Security
```

What you allowed with "Always" is listed under
[Git and GitHub](../settings/sandboxing-and-security.md#git-and-github), where you can take it
back.

## When the agent needs your help

Some steps can't be done inside the sandbox, such as installing a system tool. Then the agent
can hand the step to you instead of looking for a way around it. A pill slides up above the
message box: **Needs your help:** and what to do. Open it to see:

- **What the model says:** why it needs this, and a command it suggests.
- **What the sandbox blocked:** the command the sandbox stopped, its folder and its error, as the
  sandbox saw them.

**Copy command** copies the command for you to run yourself, if you agree with it. **Done** tells
the agent you did it; **Dismiss** tells it you won't, and not to try another way. Nothing runs
for you, and the pill never asks for passwords or keys.

## Good to know

- Commands you run yourself with `!` aren't sandboxed. They're yours.
- `docker` doesn't work in a sandboxed session, since a container could reach any of your files.
  You can allow it by adding its socket to the folders you allow (see
  [Files](../settings/sandboxing-and-security.md#files)).
- Settings apply from the next command, also in running sessions.
- A folder's own `.pi` extensions and MCP servers load only once you trust the folder (see
  [A folder's own pi files](../settings/sandboxing-and-security.md#a-folders-own-pi-files)).

**Next:** [Working with documents](documents.md).
