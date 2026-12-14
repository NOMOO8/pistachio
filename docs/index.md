# Pistachio

*A fast, native desktop app for the [pi coding agent](https://pi.dev), written in Rust, with an
opinionated feature set that makes deploying locally hosted LLMs, image generation,
speech-to-text and high-quality document parsing one click away.*

**Pistachio is an open-source, native desktop app for the [pi coding agent](https://pi.dev).**
It is written in Rust and drawn on the GPU with [GPUI](https://gpui.rs), so it starts quickly,
stays smooth in long sessions and uses about 90 MB of memory when idle. It runs on macOS, Linux
and (experimentally) Windows.

Pistachio runs pi itself (`pi --mode rpc`) and draws pi's own event stream, so a session behaves
exactly as it does in pi's terminal: the same sessions, models, skills, extensions and settings,
and you can switch between the app and the terminal at any time. Extra tools are opt-in: Code
sessions get pi's own tools, plus a way to ask you for help while the sandbox is on, until you
turn more on in [Settings → Tools](settings/tools.md).

- **Easy to use and polished.** A clean, intuitive interface built to the standard of the
  Claude Code and Codex desktop apps: streaming markdown, inline diffs and readable tool calls.
- **Chat and Code.** Plain chats that can't touch your files, or the agent working in a
  folder, with a terminal, git changes and a file tree beside it.
- **Projects.** Keep the chats, Code sessions and files about one thing together, and share a
  project with other people, through a device of your own or Google Drive
  ([how](general.md#projects)).
- **Local models in one click.** Pistachio scans your computer's hardware, or another device's
  over SSH, and suggests up to four models that run well on it (Tiny, Fast, Balanced, Most
  capable), each with the inference engine that runs it best there. One click downloads, verifies
  and runs it there, ready for your chats.
- **SSH remotes.** Run pi on another machine. Pistachio installs pi there if needed, and your
  models work there with the keys kept on your computer.
- **Speech to text.** Dictate your messages. A model that runs on your computer transcribes them,
  so nothing you say leaves it.
- **Document parsing.** Attach PDFs, Word, PowerPoint, Excel and EPUB files, with optional parsers
  for complex layouts, scans and formulas.
- **Image generation.** The agent can make pictures with a model that runs on your computer,
  from one that needs no graphics card to larger ones, and you watch each picture take shape.
- **Web search and deep research** in chats.
- **Sandboxing and security.** The agent's commands see only the session's folder and the folders you
  allow, never your keys. Pushing, GitHub and signing go through a gate that asks you first,
  and a step the sandbox blocks can be handed to you to do yourself.
- **Background sessions, branches and side chats**, so several things can run at once. The agent
  can also watch a command (CI, a long build, a server's log) and be woken when it needs to act.

## See it in action

Short videos on [Pistachio's YouTube channel](https://www.youtube.com/@Pistachio-app), a minute or so each:

<div class="video-cards">
<a class="video-card" href="https://www.youtube.com/watch?v=P95B_Dh5fCk"><img src="https://i.ytimg.com/vi/P95B_Dh5fCk/maxresdefault.jpg" alt="Video: Pictures made by a model on your Mac, in your chats" loading="lazy"><span>Pictures made by a model on your Mac, in your chats</span></a>
<a class="video-card" href="https://www.youtube.com/watch?v=GuoYgss3jp0"><img src="https://i.ytimg.com/vi/GuoYgss3jp0/maxresdefault.jpg" alt="Video: Your own AI on your own server, over SSH" loading="lazy"><span>Your own AI on your own server, over SSH</span></a>
<a class="video-card" href="https://www.youtube.com/watch?v=qIhQeLP2MVE"><img src="https://i.ytimg.com/vi/qIhQeLP2MVE/maxresdefault.jpg" alt="Video: A model that runs on your own device, with web search" loading="lazy"><span>A model that runs on your own device, with web search</span></a>
</div>

## Pistachio and your Google account

Pistachio needs no account. Signing in with Google is optional and only used for **shared
projects** kept in Google Drive, so that several people can work on the same project's files
from their own computers (shared projects can also be kept on a device of your own, with no
account):

- **Google Drive.** Pistachio makes the shared project's folder in your Google Drive, keeps its
  files the same as the copies on your computer, and shares the folder with the people you
  invite. It only works in the folders of your shared projects, never in your other files.
- **Gmail (only if you allow it).** When you invite someone, Pistachio can send them one
  invitation email from your own address, with a button that opens the project. It never
  reads, searches or deletes your email. If you don't allow it, Google Drive's own sharing
  email is sent instead.

Pistachio has no server: it runs on your computer and talks to Google directly, so its makers
never receive or see your data. The [privacy policy](privacy.md) says exactly what Pistachio
accesses and how to remove its access.

Image generation doesn't use any Google API: it runs an open model on your own computer. It must
not be used to make sexual or intimate pictures of real people without their consent.

## Install

**You only need to install Pistachio.** You don't have to install Node.js, npm or pi first: if
Pistachio doesn't find pi when it opens, it offers **Install pi** and does it for you (with its
own Node.js if needed), without administrator rights (see [Finding pi](general.md#finding-pi)).
If you already use pi, Pistachio finds it and uses your setup.

macOS (Apple silicon and Intel)
: With [Homebrew](https://brew.sh):

  ```bash
  brew install --cask seba2390/tap/pistachio
  ```

  Without Homebrew, download `Pistachio-…-macos-arm64.zip` (Apple silicon) or
  `Pistachio-…-macos-x86_64.zip` (Intel) from the
  [latest release](https://github.com/seba2390/pistachio/releases/latest), unzip it and move
  `Pistachio.app` to Applications. The app isn't notarized yet, so allow the first launch with:

  ```bash
  xattr -dr com.apple.quarantine /Applications/Pistachio.app
  ```

Linux (x86_64 and ARM64)
: Download the package for your system from the
  [latest release](https://github.com/seba2390/pistachio/releases/latest) and install it:

  ```bash
  sudo apt install ./pistachio_*.deb      # Debian, Ubuntu
  sudo dnf install ./pistachio-*.rpm      # Fedora and other RPM-based systems
  ```

  On any other distribution, unpack `pistachio-v…-linux-<arch>.tar.gz` and run the
  `install.sh` inside it. It installs for your user only (no root) and adds Pistachio to your
  app launcher. The [README](https://github.com/seba2390/pistachio#install) has one-line
  commands for each.

Windows (x86_64, experimental)
: Download `Pistachio-…-windows-x86_64-setup.exe` from the
  [latest release](https://github.com/seba2390/pistachio/releases/latest) and run it. It
  installs for your user (no administrator rights) into `%LOCALAPPDATA%\Programs\Pistachio`,
  adds Pistachio to the Start menu (and, if you like, the desktop) and uninstalls from Settings →
  Apps. To run it without installing, unzip `pistachio-…-windows-x86_64.zip` and run
  `pistachio.exe`. Windows may warn about an unknown publisher the first time
  (More info → Run anyway). Code sessions' commands run in a sandbox that keeps their changes to
  the project and your keys hidden, but can't keep them from reading other files or the network.

From source
: Needs [Rust](https://rustup.rs). Linux also needs the GPUI system libraries listed in
  [CONTRIBUTING.md](https://github.com/seba2390/pistachio/blob/main/CONTRIBUTING.md#setup).

  ```bash
  cargo install --locked --git https://github.com/seba2390/pistachio pistachio
  ```

Then launch **Pistachio** (or run `pistachio`). It looks for pi and, if it finds none, offers
**Install pi** or **Find pi…** ([Finding pi](general.md#finding-pi)). You can also set it in
[Settings → pi & models](settings/pi-and-models.md), or start the app with
`PISTACHIO_PI_BIN=/path/to/pi`.

To install pi yourself instead (it needs Node.js 22.19 or newer):

```bash
npm i -g @earendil-works/pi-coding-agent
```

Pistachio offers new versions itself: when one is out, **Update to …** installs it the way you
installed the app (see [Updates](general.md#updates)).

## First steps

1. Pick **Chat** (⌘1) to talk, or **Code** (⌘2) to have the agent work in a folder.
2. Press ⌘N for a new conversation. In Code mode you choose the folder, on this computer or an
   SSH host.
3. Type and press Enter. The message box works like pi's terminal: `/` for commands, `@` to
   mention a file, `!` to run a shell command.

New to Pistachio? The [tutorials](tutorials/getting-started.md) start with connecting a model and
walk through the main tasks step by step. [General](general.md) walks through each part of the
app. The Settings pages (⌘,) each have a page here.

On Linux and Windows, use Ctrl where these pages say ⌘.

```{toctree}
:hidden:

Home <self>
general
```

```{toctree}
:caption: Tutorials
:hidden:

tutorials/getting-started
tutorials/chat-vs-code
tutorials/first-code-session
tutorials/sandbox
tutorials/documents
tutorials/parallel-work
tutorials/ssh
tutorials/dictation
```

```{toctree}
:caption: Settings
:hidden:

settings/pi-and-models
settings/web-search
settings/ssh-connections
settings/file-sharing
settings/speech-to-text
settings/conversation-names
settings/document-parsing
settings/image-generation
settings/sandboxing-and-security
settings/tools
```

```{toctree}
:caption: Project
:hidden:

GitHub <https://github.com/seba2390/pistachio>
Releases <https://github.com/seba2390/pistachio/releases>
YouTube <https://www.youtube.com/@Pistachio-app>
Changelog <https://github.com/seba2390/pistachio/blob/main/CHANGELOG.md>
Contributing <https://github.com/seba2390/pistachio/blob/main/CONTRIBUTING.md>
Privacy policy <privacy>
```
