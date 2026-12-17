# Code map

Made from the code; don't edit it. Change the `description` in a crate's `Cargo.toml`, or the first
paragraph of a folder's `mod.rs`, and run `UPDATE_MAP=1 cargo test -p pistachio --test docs`.

## Crates (`crates/`)

- `app/`: A lean desktop GUI for the pi coding agent
- `deepsearch/`: Web search in chats: search backends, safe page fetching, ranking, deep search's reports, its pi extension
- `documents/`: PDF and Office files as Markdown: the built-in reader, and the parsers that can be downloaded
- `fileshare/`: Shared projects on one's own device: the file server (`pistachio-fileshare`), its protocol and its client
- `google/`: Signing in with Google, and the Drive and Gmail calls that shared projects make
- `image-gen/`: Pictures made on this computer: the models, the stable-diffusion.cpp engine, the `generate_image` tool
- `local-models/`: Models run on this computer: hardware scan, catalog, suggestions, downloads and servers
- `pi-config/`: Reading and editing pi's configuration: models.json, skills' front matter, the trust store
- `pi-install/`: Finding pi on this computer, and installing it without administrator rights
- `pi-rpc/`: Typed client for pi's JSONL RPC mode (`pi --mode rpc`)
- `pi-sessions/`: Index of pi's session files for the sidebar, and the file a side chat starts from
- `platform/`: The operating system: child processes without console windows, crashes in native code, and Windows' hardware APIs
- `projects/`: Projects: named groups of conversations with shared files, and syncing them
- `python-env/`: A private Python for what the app can download: uv, Python and locked packages, all pinned
- `python-tool/`: The `python` tool of chats, run in Monty: no files, network or environment
- `relay/`: The model relay: pi on an SSH host uses this computer's models over the connection
- `remote/`: SSH: hosts from ~/.ssh/config, saved hosts, shared connections, and pi on another machine
- `sandbox/`: The sandbox for the agent's commands in local Code sessions, on macOS, Linux and Windows
- `searxng/`: A private SearXNG for web search: downloading, running and checking it
- `settings-search/`: The search in Settings: matches by word, and related sections by meaning from a small table of word vectors
- `shell-env/`: The user's login-shell environment, for the processes the app starts
- `term/`: The terminal's backend: PTY and emulator state, without UI
- `titles/`: Short names for conversations: prompts, clean-up, and small local models
- `transcript/`: Turns pi's events and stored messages into the transcript the chat shows, without UI
- `updates/`: The app's own updates: the latest release, installing it, and what changed since
- `widgets/`: Shared UI that knows nothing of the app's state: theme, buttons, dialogs, lists
- `workspace/`: The folder behind the diff and files panels: git status and diffs, file listing, file watching

## The app (`crates/app/src/`)

- `app/`: The app itself, beneath every feature: configuration, saved settings, theme, keys, logs
- `chat/`: The chat column: the conversation, the composer, extensions' questions and file viewers
- `demo/`: Demo mode's storyboard and cursor, for recording videos of the real UI
- `hosts/`: Saved SSH hosts: their connections, installing pi there, their sessions and dialogs
- `imaging/`: Image generation: its models, its engine's server, and its settings
- `models/`: Models: the dialog that connects pi to them, and models run here or on one's own devices
- `naming/`: Automatic conversation names (Settings → Conversation names, off by default)
- `panels/`: Secondary panels: the right-hand panel (git diff, files) and the bottom terminal
- `pi/`: pi, the agent: each conversation's process and live state, and what its tools run with
- `projects/`: The user's projects: their files, sharing them, and their dialogs
- `settings/`: The Settings page, one file or folder per section
- `sidebar/`: The left sidebar: the Chat | Code | Projects switch, new chat, and previous sessions
- `skills/`: The Skills page, and the skills that come with the app
- `stt/`: Local speech to text: dictate into the composer with a model that runs on this computer
- `ui/`: Shared UI pieces that need the app's own state (the others are in the `widgets` crate)
- `window/`: The main window, which puts everything together, and what drives it whole (demo, benchmark)
