# General

What each part of Pistachio does and how to use it. The settings of a feature are described on
its page under Settings in the menu.

## Chat and Code

The switch at the top of the sidebar picks the mode (⌘1 / ⌘2); its third tab, [Projects](#projects) (⌘3), lists your projects.

Code
: The coding agent in a folder, with pi's tools (read, write, edit, bash). Sessions are
  grouped under their folder in the sidebar, including ones started from pi in the terminal. A
  new session (⌘N) asks for the folder: a recent one, another folder, or one on an
  [SSH host](settings/ssh-connections.md). It never picks one by itself.

Chat
: Plain conversation with **no file or shell tools**: the model can't read, write or run
  anything on your computer. Its only tools are [web search](#web-search) (while it is on),
  [Python](#python-in-chats) and, once you switch it on, [image generation](#image-generation).
  Attached files go along as text, and `!` commands are off.

Both modes list their conversations in the sidebar, where you can search, rename and move them
to the trash. Opening one shows its history at once, read from pi's session file, without
waiting for pi to start. If pi stops (a crash or a failed start), the chat offers
**Restart pi** on the same session, and anything not yet sent goes back into the message box.

pi gets your login shell's environment (API keys, proxies, cloud settings), also when
Pistachio is started from the Dock or a desktop launcher.

## Projects

A project keeps the chats, Code sessions and files about one thing together. It stays on this
computer, or you share it with other people, through a device of your own or Google Drive
([shared projects](#shared-projects)).

### Make a project

1. Click **Projects** (⌘3) at the top of the sidebar, then **New project**.
2. Pick **Local** or **Shared** and type a name. Local: click **Create project**. Shared: click
   **Host file sharing locally** (on a device of yours) or **Share files with Google**.
3. On the project's start screen, **New session** starts a Code session (pick its folder) and
   **New chat** starts a chat. Both belong to the project.

### Work in a project

In the sidebar, a project folds open to show its **Files** and its conversations. A conversation
in a project is listed there only, not under Chat or Code. Pointing at a project shows buttons
for a new chat, a new Code session, renaming it, its settings and moving it to the trash.

- **Move a conversation** into a project, to another one or out of it with the box button on its
  row. Its side chats go with it.
- **Open a file** by clicking it under **Files**: pictures, PDFs and text open in Pistachio (← and
  → go through a project's pictures); Office documents open in their own app. **Open in Finder**
  on a file, or **All files**, opens the folder.
- **Add a file** with the share button beside a file link in an answer or a picture the agent
  made, or beside a file in the **Files** tab of the side panel. **Share all files**, under that tab, adds the whole folder
  (except what git ignores) after showing how many files and how big.
- **Added files stay up to date**: when you change or rename the original, the project's copy
  follows. If you delete the original, the project keeps its copy, marked "deleted here". To
  take a file out, click the trash can on its row (**Remove from the project**).
- **Let files join by themselves** in the project's settings (the gear): **Agent's files** adds
  what the agent writes or edits, and documents its commands make (a PDF from LaTeX, a chart),
  when it finishes. **Only what I add** is the default.

The agent is only told which project it is in. It works in its folder as usual, and Pistachio
looks after the project's files.

**Delete project**, in the project's settings, moves the project and its files to the trash.
Its conversations stay, outside any project. Projects are kept in
`~/.pi/agent/pistachio/projects/`.

### Shared projects

A shared project's files, and if you like its conversations, are shared with the people you
invite, and Pistachio keeps everyone's copy the same. They are kept in one of two places, which
you pick when you make the project:

- **On a device of your own** (**Host file sharing locally**): this computer, or another one you
  reach over SSH, such as a home server. Nobody needs a Google account
  ([how](#shared-projects-on-a-device-of-your-own)).
- **In your Google Drive** (**Share files with Google**). Everyone needs a Google account, but
  not the Google Drive app.

Sharing modes, sharing one conversation and syncing work the same for both. Inviting and
joining differ: for a device of your own, see [below](#shared-projects-on-a-device-of-your-own).

**Sign in.** The first time you make a shared project with Google, click **Share files with
Google**, then **Sign in with Google**. Google's
page opens in your browser: allow Pistachio to use your Google Drive. Pistachio then stays
signed in. Your account is shown at the bottom of the sidebar, above Settings, on the Projects
tab (Chat and Code show only Settings there).

**Choose what is shared.** After **Create shared project**, pick one (you can change it later
in the project's settings):

- **Everything**: your conversations in the project and the files they make. The others can
  read your conversations, and **Copy to continue** gives them their own copy to carry on in.
- **Files only**: the files the agent makes. Your conversations stay on your computer.
- **Only what I share**: nothing, until you share a file or a conversation yourself.

**Share one conversation.** With **Files only** or **Only what I share**, point at a chat or
Code session in the sidebar and click the share icon, or click **Share** at the top right of
the window. A shared conversation has a green people icon; **Shared** → **Stop sharing** takes
it out of Drive.

**Invite people (Google).** Under a shared project, a face shows each member (an outlined face has been
invited but hasn't joined). Click **+**, type the email addresses and pick **Can edit**
or **Can view** (they get the files but share nothing). Pistachio emails each person an invitation
from your Gmail. The first time, Google asks whether Pistachio may send email for you; if you
say no, or the person has no Google account, Google Drive sends the invitation instead. The
project's owner can change someone's access or remove them in the project's settings.

**Join a project (Google).** Click **Open in Pistachio** in the invitation. Pistachio shows who shared
the project and asks before joining, because joining downloads its files to your computer. It
joins with the Google account signed in to Pistachio; if that's someone else's, log out first
and open the invitation again.

**Syncing.** While Pistachio is open, it syncs shared projects every 30 seconds, so changes
arrive even when the others are offline. Each file shows a spinner while it uploads, a green
light once it is shared and a red one if it failed (point at it to see why). A file deleted by
one member is deleted for everyone (Google Drive keeps it in its trash for 30 days; a device of
your own, as long as you set). If two
people change the same file at once, both versions are kept, the second as
`name (conflict, who).ext`. When a project can't sync (no network, signed out, its folder gone),
a warning sign appears by its name, with the reason and **Try again** or **Sign in**.

**Accounts (Google).** While you are in a project shared through Google Drive (its start
screen or one of its conversations), your Google account shows at the bottom of the sidebar,
above Settings: point at it to see your address and a log-out icon. Logging out hides that
account's shared projects until you sign in again; nothing is deleted. Signed out, a **Sign in
with Google** button takes its place. **Settings → Projects & file sharing** has **Sign out** and **Use
another account**. Each account sees only its own shared projects.

**Deleting** a shared project removes it from this computer. Its folder in Google Drive stays
there for you to keep or delete.

### Shared projects on a device of your own

Pistachio sets up a small file server on the device you choose, and the files stay there and
on the members' computers. The members' Pistachios reach it directly, end to end encrypted
(through [iroh](https://iroh.computer)): no open port, VPN or account is needed.

**Set it up.** On **New project**, pick **Shared**, type a name and click **Host file sharing
locally**. Pick **This device**, or **Another device** and one of your SSH devices (or **Add
device**). Then choose:

- **Keep the files in**: the folder on that device (`~/.pistachio/fileshare/data` unless you
  pick another).
- **Largest file** (GB) and **Keep deleted files for** (days).
- **Start when the device starts**, so the files stay reachable after a restart.

**Set up file sharing** installs the server in `~/.pistachio/fileshare` on the device, without
administrator rights, and starts it; the project is made once it answers. On this device,
Pistachio runs it apart from itself, so it answers even when Pistachio is closed. Another device
needs Linux, macOS, or Windows with Git Bash as its SSH shell. The device must be on for others
to get changes.

**Invite people.** Click **+** under the project, type the person's name, pick **Can edit** or
**Can view** and click **Create link**. The link is copied and shown, for that person only: send
it to them any way you like. It works once, on one device, for 7 days. Under **People**, waiting
invitations are listed with the days they have left, where you can copy the link again or
**Cancel** it. The people in the project are listed by name; the owner can change their access
or remove them from the menu by their access, which takes effect at once.

**You in the project.** While you are in a shared project (its start screen or one of its
conversations), your name shows at the bottom of the sidebar, above Settings. Point at it for
a log-out icon: a member **leaves** the project (its files stop coming, and it goes to the
trash on this computer; your conversations are kept), and the owner **stops sharing** it (it is
deleted from its device for everyone, and stays on this computer as a local project). Both ask
first.

**Where it runs.** **Settings → Projects & file sharing** lists this computer and your SSH devices, with
whether file sharing runs there, where its files are kept and the projects you share from each.
Click a device to pause file sharing there, start it with the device, stop sharing one project,
or remove file sharing from the device (see
[Projects & file sharing](settings/file-sharing.md)).

**Join.** Open the link: it opens Pistachio, which shows the project and who shared it and asks
before joining. If nothing opens, paste the link in **New project** → **Shared** → **Have an
invite link?**.

**Safety.** The server can only reach its own folder: every file is opened through a handle to
the project's folder, and the operating system's sandbox (as for the agent's tools) keeps it
there. It answers only the members' Pistachios, each known by a key of its own, and only within
their access.

## The conversation

- Answers stream in as Markdown. Thinking is collapsed ("Thought for 4s"), and each turn ends
  with how long it took.
- Tool calls sit on a thin rail on the left, in a quieter style than the model's text. Shell
  commands are labelled by what they do ("Read Cargo.toml", "Ran cargo test"); click one to see
  the command and its output. A command that isn't fully understood (loops, `$(…)`, flags that
  could change files) is shown as written, so a label never hides a change.
- Runs of calls that only look around (reading, listing, searching) fold into one
  "Explored · N steps" row.
- Edits show as inline diffs with syntax colors.
- LaTeX math is drawn: `$…$` and `\(…\)` inline, `$$…$$` and `\[…\]` as blocks. Prices like
  "$5 and $10" stay text.
- Pictures the agent reads show as thumbnails; click one for the picture viewer. Its bar zooms
  (also ⌘ + / ⌘ − / ⌘ 0, a pinch, or ⌘ and the scroll wheel), shows actual size (1:1), rotates,
  crops (drag over the part to keep), shows black and white and undoes, and **Save to…** saves
  the picture as shown. Drag or use two fingers to move a zoomed picture; a double click
  switches between fitted and actual size. ← / → browse, Esc closes it. Edits never change the
  file the picture came from.
- In Code mode, a file of the folder that an answer names (`main.rs`, `src/main.rs:12`) is a
  link that opens it in the [Files panel](#side-panels-and-terminal), at the line if one is
  given.
- From two prompts on, dots at the left edge mark each prompt. Hover one to preview it, click
  it to jump there.
- **Find in chat** (⌘F) searches prompts, replies, thinking and tool output, collapsed rows
  included. Enter / Shift+Enter (or ⌘G / ⌘⇧G) go to the next / previous match, Esc closes it.
- Esc closes the picture, PDF and text viewers.
- Ctrl+T expands all thinking, Ctrl+O all tool output.
- **Tokens per second.** While a reply streams, a pill slides down under the top bar: a line of
  the model's speed over the last seconds and its speed now ("~31 tok/s"). When the reply ends it
  turns gray with the reply's exact average ("avg. 30 tok/s"), which stays while the model works
  on (between the replies of a deep search, say), and slides away a few seconds after it is done.
  The live figure is an estimate from the streamed text; Pistachio calibrates it for each model
  against the exact token counts of its finished replies, and hovering the pill says how far off
  it has been for that model on average (usually a few percent). A model that thinks without
  streaming its thinking, or streams only a summary, gets no live figure, since the tokens it
  writes can't be seen; a new model shows only the exact average until one of its replies has
  been checked. Replies that call a tool (a web search, say) aren't used for that check, since a
  tool call costs tokens that never stream. A local server that reports no token counts at all
  gets estimates throughout, also for the average ("avg. ~30 tok/s").

## The message box

The message box works like pi's terminal.

- **Enter** sends; while the agent works it steers the current turn. **Alt+Enter** queues a
  follow-up instead. **Esc** interrupts (queued messages come back to the box). Shift+Enter
  is a new line.
- `/` completes commands, `@` mentions a file (paths with spaces are quoted), `!command` runs a
  shell command with live output (Esc stops it). ↑ / ↓ in an empty box go through earlier
  prompts.
- The paperclip attaches files. Each shows as a card with a small picture of it. When the model
  can't see pictures, the box says it gets only the text.
  [Documents](settings/document-parsing.md) (PDF, Word, Excel, …) are read as Markdown in
  chats.
- Below the text: the working folder and machine (Code), the model and thinking level
  (Shift+Tab cycles thinking), and a wheel that shows how much of the context window is used.
  In chats, the globe sets [web search](#web-search). In Code sessions on this computer, a
  shield shows the [sandbox](#sandbox-and-the-git-gate).
- Messages typed while pi is starting or busy are listed above the box as "Waiting to send"
  ("Starting <model> on this computer" while a local model loads), each with a cancel button. A draft you haven't sent stays with its session.
- The microphone button [dictates](settings/speech-to-text.md).

pi's own commands work: `/new`, `/compact`, `/name`, `/model`, `/thinking`, `/session`,
`/copy`, `/settings`, `/reload` (restarts pi on the conversation), `/login` and `/logout`
(pi's sign-in, in a terminal), `/quit`. Extension commands, prompt templates and
`/skill:…` go to pi unchanged.

## Branches and side chats

- Hover a prompt for **Copy** and **Edit**. Hover the end of a turn for **Copy reply**,
  **Retry** (newest turn) and **Branch from here**. Edit, Retry and branching continue in a new
  session, like pi's `/fork`; the original stays in the sidebar.
- `/fork` picks a message to branch from, `/clone` copies the session, `/resume` opens an
  earlier one, `/export [path]` writes HTML and opens it (a chat's goes to Downloads, named after
  the chat), and `/share` makes a secret GitHub gist (with `gh`).
- **Side chat** (⌘⇧N, `/side`, or the tab on the chat column's right edge) opens a second
  conversation in a column to the right, with everything the conversation has so far, also
  while its agent is working. The original keeps going. The side chat is a session of its own,
  with the same model, folder and machine, listed under its conversation in the sidebar. Its
  top bar moves it to the main column or closes it.

## Background sessions

Switching away from a conversation that is working keeps it running. Its sidebar row shows a
spinner, then a green dot when it finishes, and a notification says so. One whose agent
[watches a command](settings/tools.md#watching-commands-in-the-background) keeps running too,
until its watchers have ended. Questions from
extensions in a background conversation wait until you open it (amber dot), so they are never
answered in the wrong one. Notifications and the Dock bounce can be turned off under
[Settings → General](#settings-general).

## Side panels and terminal

Right panel (⌘⌥B)
: **Diff** (⌘⇧D) shows the working folder's git changes with syntax colors. **Files** (⌘⇧E)
  is a file tree. Click a file to read it in the panel, with line numbers (← goes back).
  **Mention**, the **+** on a row, or ⌥-click puts an `@path` mention in the message box.
  **Watchers** shows while the agent watches commands in the background (the
  [`monitor` tool](settings/tools.md#watching-commands-in-the-background)); it opens by itself
  for a session's first watcher, and **N watching** in the header opens it again.

Terminal (Ctrl+`)
: An integrated terminal at the bottom, in the session's folder. Drag its top edge to resize
  it. Each folder keeps its own shell, so a dev server keeps running when you switch sessions.

For sessions on an SSH host, both panels and the terminal work on the host.

## SSH remotes

In Code mode, the device button next to the folder ("This computer") runs pi on another
machine. **Add SSH connection…** lists the hosts in your `~/.ssh/config` or takes a custom one.
pi runs on the host, through your system `ssh` (your config, keys and agent apply), and is
installed there automatically if it is missing. The models you have on this computer work on
every host, and your keys never leave this computer. See
[SSH connections](settings/ssh-connections.md).

## Web search

In chats, the globe next to the paperclip chooses how the model uses the web, per chat
(`/websearch off|search|deep` works too):

- **Search**: a few searches and pages, then a concise answer with links.
- **Deep search**: a researched, sourced report. The model splits the question, searches from
  several angles, reads many pages, and its report is checked against the sources before it is
  shown. A slider sets the effort, from Light to Max.

The search service and limits are on [Web search](settings/web-search.md).

## Python in chats

Chats work numbers out in Python instead of estimating them (sums, logarithms, series,
statistics), and use it for small jobs a program does more reliably than reasoning: counting
words, sorting or reformatting text, regular expressions, JSON, dates. The code runs in
[Monty](https://github.com/pydantic/monty), a Python interpreter with no files, network,
environment or programs, stopped after 5 seconds or 256 MB. The chat shows the call as
"Computed" with its result; expand it for the code, which shows as the model writes it.

Turn it off under [Settings → General](#settings-general) → Chat mode or on
[Tools](settings/tools.md).

## Image generation

With the `generate_image` tool the model makes pictures on this computer, in chats, Code
sessions or both. It is off until you switch it on in [Settings → Tools](settings/tools.md) and
needs a model from [Settings → Image generation](settings/image-generation.md); switching it on
without one offers one. In the conversation the picture forms in a card in the middle: each
step's preview sharpens out of large pixels, with a progress bar and **Stop**. Click the finished
picture to open it in the picture viewer, or the card's line to see the prompt the model sent.
In a conversation in a project, a share button beside the picture's corner button adds it to
the project (shares it, in a shared one).

## Sandbox and the git gate

In Code sessions on this computer, the agent's commands run in a sandbox (Seatbelt on macOS,
bubblewrap or Landlock on Linux, low integrity on Windows), and pi's file tools keep to
the same rules. Commands see the session's folder and the folders you allow, never your keys, and reach only the
websites you allow. On Windows the sandbox is weaker: commands can read your other files (not
the hidden ones) and reach any website.

When the agent needs your logins (`git push` and `pull`, `gh`, signing a commit), a card above
the message box says exactly what will happen and asks: **Allow**, **Always** (for this
folder) or **Don't allow**. Allowed commands run outside the sandbox, and the agent gets only
their output.

The shield next to the folder shows the session's sandbox; its menu runs the folder without
one (or with one again). Everything is set on
[Sandboxing & Security](settings/sandboxing-and-security.md).

## Skills

In Code mode, the **Skills** button at the top of the sidebar lists every skill: the ones that come with
Pistachio, your own (`~/.pi/agent/skills`, `~/.agents/skills`) and your folders'
(`.pi/skills`, `.agents/skills`), on this computer or the SSH host.

- **+** writes a new `SKILL.md` into your skills or a folder's `.pi/skills`. Optionally it is
  used only when you call it.
- Click a skill to edit it, turn it off or move it to the trash.
- pi loads a folder's skills only if the folder is trusted. The page shows whether it is and
  can trust it (saved in pi's `trust.json`, like `/trust`).

pi reads skills when it starts, so a change restarts it on the same session.

## Models

**Add or change models…** in the model menu (or [pi & models](settings/pi-and-models.md))
connects a locally hosted model (Ollama, LM Studio, llama.cpp, vLLM and others, on this device
or another) or an API provider. It can also deploy a new model, on this device or on another one
saved as an SSH connection: it scans that device's hardware, suggests models that run well on
it, and downloads and runs one there on request. The startup model and thinking level are set there too.

In the model menu, a model you host yourself (on this computer or another device of yours) has
a light before its name: yellow while Pistachio checks whether its server answers, then green
when it does or red when it doesn't. The picked model shows its light beside its name under the
message box too. Opening the menu checks again, as does picking another model. For a session on
an SSH host, the check runs from that host.

## Searching Settings

Type in the field at the top of Settings. The results are listed across all pages, the best match
first: pages, sections and settings whose title, description or keywords have your words (a small
typo is fine). Below them, **Related** lists what is about the same thing without saying so:
"ssh" also finds **Connected models**, and "geometry" finds **Compute with Python**. A small label
next to a title is the keyword it was found by, when the row doesn't show why otherwise. The
numbers in the list on the left count the results on each page.

Click a result to open its page at that place; **← 10 results** above the page goes back to the
list. The search works offline and nothing you type leaves your computer.

## Settings → General

```{image} /_static/screenshots/general-appearance-light.webp
:class: shot only-light
:alt: Settings → General: Appearance
```

```{image} /_static/screenshots/general-appearance-dark.webp
:class: shot only-dark
:alt: Settings → General: Appearance
```

Settings opens with ⌘, or the button at the bottom of the sidebar. Every change is saved at
once.

Appearance
: **Theme** (follow the system, light or dark), **Code colors** (the syntax palette, with a
  preview), **Working indicator** (how a working agent is shown) and **Text size** (scales
  the whole interface).

Start
: Pistachio starts in Chat, on its start screen. **Reopen the last session** opens the last
  session instead, also for sessions on SSH hosts.

Chat mode
: **Compute with Python** turns [Python in chats](#python-in-chats) on or off. Applies from the
  next message, also in open chats.

Background chats
: **Notifications** when a chat working in the background finishes or asks something.
  **Bounce the Dock icon** (macOS) or **Flash the window** when that happens while Pistachio is
  not in front.

Updates
: **Check for updates when Pistachio opens**, and **Check now**.

Log file
: **Keep a log file** (on by default) and **Show in Finder** (**Show in Folder** on Linux and
  Windows); see [Log file](#log-file).

## Finding pi

When Pistachio opens, it checks that it can start pi: the program set in
[Settings → pi & models](settings/pi-and-models.md), or `pi` on your `PATH` (the login shell's
too). If pi is elsewhere, in Pistachio's own install or where npm, nvm, fnm, Volta, asdf, mise,
n, nvm-windows, Scoop, pnpm, Bun, Yarn or Homebrew put it, Pistachio uses that one and sets it as
the pi program. If pi is nowhere, a card says so:

- **Install pi** installs it from npm into `~/.pistachio/server` (`%USERPROFILE%\.pistachio\server`
  on Windows), with Node.js 22 from nodejs.org (checked against its checksum) when the computer
  has no recent one. No administrator rights are needed, nothing outside that folder changes, and
  deleting the folder undoes it. It shows each step; if it fails, it says why.
- **Find pi…** asks for the `pi` program (or the folder it is in), checks that it runs and uses it.
- **Not now** closes the card; sessions can't start until pi is found.

## Updates

When Pistachio opens, it asks GitHub for the latest release (no personal data is sent). If
there is a newer one, a card shows what's new in it, by section (New, Changed, Fixed, Security),
with a link to the full release notes:

- **Update to …** installs it the way Pistachio was installed (Homebrew, the app bundle, the
  `.deb` or `.rpm`, the tarball's binary, or `pistachio.exe` on Windows), checked against GitHub's checksum, and opens the
  new version. If anything fails, the old version stays.
- **Later** asks again next time, and **Skip this version** waits for the one after it.
- If installing fails, **Download instead** opens the download in your browser.

Nothing is downloaded without a yes. After an update, the same card shows what changed since the
version you had, and **Continue** closes it.

If a speech or image model you have downloaded has a better one in its place, a second card then
offers to swap them. **Replace** downloads the new model and deletes the old one once the new one is
ready. **Not now** keeps the old model, which goes on working.

Every download in Pistachio (updates, local models, document parsers, speech, naming and image
models, SearXNG) first checks that the internet can be reached. When it can't, its button shows a
crossed-out Wi-Fi icon and says **No internet**; clicking it checks again.

While a download runs, it shows what it is doing and the percent, a bar, how much of how much has
arrived, the speed and the time left. The × beside the bar cancels it (an app update has none).

## Crash reports

If Pistachio crashes, it keeps a report in `~/.pi/agent/pistachio/crashes/`, and the next time it
opens a card says so, with the start of the report: what went wrong and where.

- **Report on GitHub** opens a new issue in your browser with everything filled in: what
  happened, your system, computer and pi version, where in the code, and the log's last lines.
  You only press Submit (and may add what you were doing).
- **Show the full report** shows all of it.
- **Not now** closes the card. Either way, a report is offered only once.

Every kind of crash is caught: an error in Pistachio's own code, a crash in native code (a graphics
driver, say), running out of memory or stack, and a freeze you ended with Force Quit (the report
then says where Pistachio was stuck). A run that was simply killed, or a computer that lost
power, leaves only a line in the log.

Nothing is sent by the app. The report holds the version, the system, where the crash happened,
its message and the steps that led there, and the log's last lines when the log is kept, with your
home folder written as `~`; nothing from your conversations is in it.

## Log file

An error in a chat says what went wrong in a few words, then the server's own message (in plain
words for known cases, such as a model that can't use tools). **Details** shows the text pi gave,
and **Copy** copies it, to paste into an issue.

Pistachio keeps a log of events and errors in `~/.pi/agent/pistachio/logs/pistachio.log`, so a
problem can be looked into after it happened: pi starting and stopping (when pi stops on its own,
how it exited and the last of what it wrote), SSH connections connecting, failing or dropping,
downloads and settings that failed, and crashes. If something goes wrong, **Help → Show Log File**
(or **Show in Finder** under Settings → General → Log file) shows the file, to attach to an issue
or send to whoever helps you.

It never holds your messages, prompts, answers or the contents of files. Home folders are written
as `~` (also an SSH host's), and anything that looks like a key, token or password is hidden. It
stays on your computer: Pistachio sends it nowhere.

Logging never makes the app wait: lines are written in the background. The file is at most about
2 MB; past that it becomes `pistachio.1.log` and a new one starts, so the two together stay under
about 4 MB. Turning **Keep a log file** off stops it and deletes both files.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Enter / Shift+Enter | Send (steers while the agent works) / new line |
| Alt+Enter | Queue a follow-up |
| Esc | Interrupt (wherever the focus is in the window), or stop a `!command` or `/compact` |
| Alt+↑ | Put queued messages back in the message box |
| Shift+Tab | Cycle thinking level |
| Tab / Enter | Complete the highlighted `/` command or `@file` |
| ↑ / ↓ | Earlier / later prompts (in an empty message box) |
| ⌘⇧Space | Dictate: hold to talk, or tap to start and stop |
| Ctrl+T / Ctrl+O | Expand all thinking / tool output |
| ⌘N | New chat or session |
| ⌘⇧N | Side chat |
| ⌘1 / ⌘2 / ⌘3 | Chat / Code / Projects |
| ⌘B / ⌘⌥B | Sidebar / right panel |
| ⌘⇧D / ⌘⇧E | Diff / Files panel |
| Ctrl+` | Terminal |
| ⌘F | Find in the conversation |
| ⌘L | Go to the message box |
| ⌘W / ⌘M | Close the window (the app keeps running) / minimize |
| ⌘, | Settings |

Use Ctrl instead of ⌘ on Linux and Windows.

## Files and environment

Pistachio keeps its own files in `~/.pi/agent/pistachio/`:

| Path | What |
|---|---|
| `settings.json` | The app's settings |
| `state.json`, `recall.json`, `token-rates.json` | What it remembers between starts: the last conversations and folded folders, each conversation's model and context use, and how fast each model writes |
| `hosts.json` | Saved SSH connections |
| `chat/` | The empty folder chats run pi in |
| `projects/` | [Projects](#projects): each one's `project.json` and `artifacts/` folder |
| `google/` | The Google sign-in for shared projects in Drive |
| `fileshare/key` | This computer's key in [shared projects on a device of your own](#shared-projects-on-a-device-of-your-own) |
| `local-models/` | Models downloaded with **Deploy new model**, and their engines |
| `deepsearch/` | Web search settings and prompts |
| `sandbox/settings.json` | Sandbox settings |
| `documents/` | Downloaded document parsers |
| `speech/`, `naming/` | Downloaded speech and naming models |
| `images/` | Downloaded image models and their engine; `output/` holds the pictures of chats |
| `tools/texts.json` | Your edits to Pistachio's tool texts |
| `skills/` | The skills that come with Pistachio, written again when a session starts |
| `crashes/` | [Crash reports](#crash-reports), the last 10 |
| `logs/` | The [log file](#log-file) and the one before it, and while Pistachio runs, what it writes to stderr (for [crash reports](#crash-reports)) |

`PISTACHIO_PI_BIN=/path/to/pi` chooses the pi to run, ahead of the setting.
