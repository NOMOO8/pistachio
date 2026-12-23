<p align="center">
  <img src="crates/app/assets/app-icon/icon-512.png" width="128" alt="Pistachio logo">
</p>

<h1 align="center">Pistachio</h1>

<p align="center">
  A fast, native desktop app for the <a href="https://pi.dev">pi coding agent</a>, written in Rust,
  with an opinionated feature set that makes deploying locally hosted LLMs, image generation,
  speech-to-text and high-quality document parsing one click away.
</p>

<p align="center">
  <a href="https://github.com/seba2390/pistachio/actions/workflows/ci.yml"><img src="https://github.com/seba2390/pistachio/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/seba2390/pistachio/releases"><img src="https://img.shields.io/github/v/release/seba2390/pistachio?include_prereleases" alt="Release"></a>
  <a href="https://seba2390.github.io/pistachio/"><img src="https://img.shields.io/badge/docs-seba2390.github.io%2Fpistachio-00664A" alt="Documentation"></a>
  <a href="https://www.youtube.com/@Pistachio-app"><img src="https://img.shields.io/badge/YouTube-%40Pistachio--app-FF0000?logo=youtube&logoColor=white" alt="YouTube"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License"></a>
</p>

**Pistachio is an open-source, native desktop app for the [pi coding agent](https://pi.dev).**
It is written in Rust and drawn on the GPU with [GPUI](https://gpui.rs), so it starts quickly,
stays smooth in long sessions and uses about 90 MB of memory when idle. It runs on macOS, Linux
and (experimentally) Windows.

Pistachio runs pi itself (`pi --mode rpc`) and draws pi's own event stream, so a session behaves
exactly as it does in pi's terminal: the same sessions, models, skills, extensions and settings,
and you can switch between the app and the terminal at any time. Extra tools are opt-in: Code
sessions get pi's own tools, plus a way to ask you for help while the sandbox is on, until you
turn more on in [Settings → Tools](https://seba2390.github.io/pistachio/settings/tools.html).

- **Easy to use and polished.** A clean, intuitive interface built to the standard of the
  Claude Code and Codex desktop apps: streaming markdown, inline diffs and readable tool calls.
- **Chat and Code.** Plain chats that can't touch your files, or the agent working in a
  folder, with a terminal, git changes and a file tree beside it.
- **Projects.** Keep the chats, Code sessions and files about one thing together, and share a
  project with other people, through a device of your own or Google Drive ([how](https://seba2390.github.io/pistachio/general.html#projects)).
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

<table>
  <tr>
    <td width="33%" align="center" valign="top"><a href="https://www.youtube.com/watch?v=P95B_Dh5fCk"><img src="https://i.ytimg.com/vi/P95B_Dh5fCk/maxresdefault.jpg" alt="Video: Pictures made by a model on your Mac, in your chats"></a><br><sub>Pictures made by a model on your Mac, in your chats</sub></td>
    <td width="33%" align="center" valign="top"><a href="https://www.youtube.com/watch?v=GuoYgss3jp0"><img src="https://i.ytimg.com/vi/GuoYgss3jp0/maxresdefault.jpg" alt="Video: Your own AI on your own server, over SSH"></a><br><sub>Your own AI on your own server, over SSH</sub></td>
    <td width="33%" align="center" valign="top"><a href="https://www.youtube.com/watch?v=qIhQeLP2MVE"><img src="https://i.ytimg.com/vi/qIhQeLP2MVE/maxresdefault.jpg" alt="Video: A model that runs on your own device, with web search"></a><br><sub>A model that runs on your own device, with web search</sub></td>
  </tr>
</table>

The [documentation](https://seba2390.github.io/pistachio/) explains each feature and Settings
page. See [docs/FEATURES.md](docs/FEATURES.md) for the full list and keyboard shortcuts.

## Install

**You only need to install Pistachio.** You don't have to install Node.js, npm or pi first: if
Pistachio doesn't find pi when it opens, it offers **Install pi** and does it for you (with its
own Node.js if needed) into `~/.pistachio/server`, without administrator rights. If you already
use pi, Pistachio finds it and uses your setup.

- **macOS (Apple silicon and Intel)** with [Homebrew](https://brew.sh):

  ```bash
  brew install --cask seba2390/tap/pistachio
  ```

  Pistachio offers new versions itself and installs them with Update (or run
  `brew upgrade --cask pistachio`).
  <details>
  <summary>macOS without Homebrew</summary>

  Download `Pistachio-…-macos-arm64.zip` (Apple silicon) or `Pistachio-…-macos-x86_64.zip`
  (Intel) from [Releases](https://github.com/seba2390/pistachio/releases), unzip it and move
  `Pistachio.app` to Applications. The app isn't notarized yet, so macOS will block the first launch. Allow it once
  with:

  ```bash
  xattr -dr com.apple.quarantine /Applications/Pistachio.app
  ```

  </details>

- **Linux (x86_64 and ARM64):** paste the command for your system into a terminal. It picks the
  right download for your processor.
  - Debian, Ubuntu:

    ```bash
    curl -fLO https://github.com/seba2390/pistachio/releases/download/v0.8.7/pistachio_0.8.7-1_$(dpkg --print-architecture).deb && sudo apt install ./pistachio_0.8.7-1_$(dpkg --print-architecture).deb
    ```

  - Fedora and other RPM-based systems:

    ```bash
    sudo dnf install https://github.com/seba2390/pistachio/releases/download/v0.8.7/pistachio-0.8.7-1.$(uname -m).rpm
    ```

  - Any other distribution (installs for your user only, no root, and adds "Pistachio" to your
    app launcher):

    ```bash
    curl -fL https://github.com/seba2390/pistachio/releases/download/v0.8.7/pistachio-v0.8.7-linux-$(uname -m).tar.gz | tar xz && pistachio-v0.8.7-linux-$(uname -m)/install.sh
    ```

  Or download the files yourself from [Releases](https://github.com/seba2390/pistachio/releases).
- **Windows (x86_64, experimental):** download `Pistachio-…-windows-x86_64-setup.exe` from
  [Releases](https://github.com/seba2390/pistachio/releases) and run it. It installs for your
  user (no administrator rights), adds Pistachio to the Start menu and uninstalls from Settings →
  Apps. The `pistachio-…-windows-x86_64.zip` holds the same `pistachio.exe` to run without
  installing.
  - Windows may warn about an unknown publisher the first time (More info → Run anyway).
  - Code sessions run their commands in a sandbox: changes stay in the project and keys stay
    hidden, but commands can read your other files and reach any site.
- **From source** (any platform, needs [Rust](https://rustup.rs)):

  ```bash
  cargo install --locked --git https://github.com/seba2390/pistachio pistachio
  ```

  Linux also needs the GPUI system libraries listed in [CONTRIBUTING.md](CONTRIBUTING.md#setup).

Then launch **Pistachio** (or run `pistachio`). It looks for pi on your `PATH` and where npm
and Node.js version managers (nvm, fnm, Volta, …) put it; if it finds none, it offers **Install
pi** or **Find pi…**. `PISTACHIO_PI_BIN=/path/to/pi` chooses one yourself.

<details>
<summary>Installing pi yourself instead</summary>

pi needs Node.js 22.19 or newer:

```bash
npm i -g @earendil-works/pi-coding-agent
```

</details>

## Usage

Pick **Code** (⌘2) to work in a folder or **Chat** (⌘1) to just talk. The message box works
like pi's terminal:

| Key | Action |
|---|---|
| Enter / Shift+Enter | Send (steers while pi works) / new line |
| Alt+Enter | Queue a follow-up |
| Esc | Interrupt |
| `/` · `@` · `!` | Commands · mention a file · run a shell command |
| ⌘N · ⌘B · Ctrl+` | New session · sidebar · terminal |

## Contributing

Issues and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the code is organized. Please report
security issues privately ([SECURITY.md](SECURITY.md)).

## Acknowledgements

Pistachio is an independent project. It is not affiliated with or endorsed by the authors of pi.
It is built on:

- [pi](https://github.com/earendil-works/pi) by Mario Zechner (MIT), the agent this app is a
  window onto.
- [GPUI](https://gpui.rs) by Zed Industries (Apache-2.0) and
  [gpui-kit](https://github.com/longbridge/gpui-kit) by Longbridge (Apache-2.0).
- [alacritty_terminal](https://github.com/alacritty/alacritty) (Apache-2.0) for the
  integrated terminal, and [Lucide](https://lucide.dev) icons (ISC).

Release downloads include the full notices of every bundled dependency in
`THIRD-PARTY-LICENSES.txt`. You can generate the same file with
`script/third-party-licenses.py`.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
Unless you state otherwise, any contribution you submit is dual-licensed the same way, with no
extra terms.
