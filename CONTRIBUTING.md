# Contributing to Pistachio

Thanks for helping! Bug reports, ideas and pull requests are all welcome.

## Ground rules

- **Pistachio is a view over pi.** Agent behaviour belongs in pi, not here: the app renders pi's
  RPC events and forwards your input. If a change re-implements something pi does, it
  probably belongs upstream.
- **Keep the UI crate thin.** Logic goes into the UI-agnostic crates (`transcript`,
  `workspace`, `remote`, …) with unit tests; `crates/app` wires it to GPUI. See
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), also for where a new file in `crates/app` goes
  ("App crate layout").
- **Stay lean.** Memory and idle CPU matter: no polling loops, no work for hidden views.
- Open an issue first for anything large, so we can agree on the approach.

## Setup

You need stable Rust (see `rust-toolchain.toml`) and [pi](https://pi.dev) on your `PATH`.

- **macOS:** Xcode command line tools (`xcode-select --install`).
- **Linux (Debian/Ubuntu):**

  ```bash
  sudo apt-get install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libzstd-dev libasound2-dev
  ```

Then:

```bash
cargo run                        # debug build
cargo run --profile local        # optimised, rebuilt in about 20 s: to try the app
cargo run --release              # exactly what users get (minutes to rebuild)
```

Shared projects in Google Drive need a Google OAuth client (a desktop app client of your own
Google Cloud project, with the Drive and Gmail APIs on). Set `PISTACHIO_GOOGLE_CLIENT_ID` and
`PISTACHIO_GOOGLE_CLIENT_SECRET` when building (they are built in) or when running. Without
them, the app works and offers only shared projects on one's own device. Never commit them: releases get them from
the repository's secrets.

## Before you open a pull request

CI runs exactly these; please run them locally:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- Add or update tests for logic changes (UI-agnostic crates make this easy).
- **A new page, section or setting in Settings needs its search keywords**, with `.topics([…])`
  where it is made: the words someone may type who doesn't know what it is called (other names,
  products, what goes wrong: "beep", "mute" for Notifications). Specific ones; "file" or "model"
  everywhere would find everything. Words a section draws itself (names in a list) go in
  `.keywords([…])`. A test fails for what has no topics.
- Keep commits focused, with messages that say *why*.
- Update [docs/FEATURES.md](docs/FEATURES.md) and [CHANGELOG.md](CHANGELOG.md) for
  user-visible changes, and the documentation site's page for it (`docs/general.md` or
  `docs/settings/`), and any tutorial in `docs/tutorials/` that walks through it.

**The documentation site** (https://seba2390.github.io/pistachio/) is built with Sphinx, Furo and
MyST from `docs/`, and `docs.yml` publishes it when `docs/` changes on `main`. To build it
locally:

```bash
uv venv --python 3.14 /tmp/pistachio-docs && VIRTUAL_ENV=/tmp/pistachio-docs uv pip install --require-hashes -r docs/requirements.txt
/tmp/pistachio-docs/bin/sphinx-build -M html docs docs/_build -W --keep-going -n   # open docs/_build/html/index.html
```

Its search (`docs/_static/search.js`) finds sections by their title and text by itself. **A new
page or section also gets keywords** in `docs/search-keywords.toml`: what someone may type that
the section doesn't say (another name, a product, what goes wrong). Renaming a section changes its
address there too; the build fails for one that doesn't exist.

## Releasing

For maintainers. Describe the changes under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md) (it
becomes the release notes), then review the documentation as below, commit everything, and run
this on the branch with the changes:

```bash
script/release.sh 0.5.0 --docs-review /tmp/docs-review.md   # --dry-run checks everything and changes nothing
```

**Review the documentation before every release**, patch and internal-only ones included, even
when no documentation file changed:

1. **Find out what is being released, from summaries.** Read the commit messages since the last
   released tag (`git log --oneline $(git describe --tags --abbrev=0)..HEAD`) and the changelog's
   Unreleased section, and pull requests' titles and descriptions where they help. Don't read all
   the diffs: look at a specific change only when the summaries leave a concrete documentation
   question open.
2. **Go through all the documentation**, not only pages changed in that range: `README.md` and
   `docs/index.md` (overview, installation, prerequisites, platforms); `docs/FEATURES.md`,
   `docs/general.md`, every page in `docs/settings/` (features, workflows, defaults, setting
   names, shortcuts, limitations) and every tutorial in `docs/tutorials/` (steps, button names,
   what you see); `docs/ARCHITECTURE.md`, `CONTRIBUTING.md`, `AGENTS.md` and the
   other guides where the changes touch what they say; and screenshots and examples where changed
   UI or behaviour could make them misleading.
3. **Fix what is missing, changed or obsolete** before releasing, and check that the README, the
   feature list, the documentation site and the release notes agree. Settle unclear claims with
   targeted checks, not guesses. Update screenshots only where needed.
4. **Validate.** When the site's content changed, build it as above
   (`sphinx-build … -W --keep-going -n`), fix warnings and errors, and check the affected links,
   examples and pages. A passing build doesn't replace the review.
5. **Record it** in a file outside the repository, for `--docs-review`; it goes into the release
   pull request:

   ```markdown
   - Range: v0.5.8..HEAD (commit messages, changelog, PRs #56 and #57)
   - Checked: README, docs/index.md, FEATURES, general, every settings page, ARCHITECTURE,
     CONTRIBUTING, AGENTS, screenshots
   - Updated: docs/settings/tools.md (new switch) — or "Reviewed; no updates needed"
   - Validation: sphinx-build -M html docs docs/_build -W --keep-going -n: passed (or "not run:
     the site didn't change")
   ```

   An unresolved question about whether the documentation is right, or validation that fails,
   stops the release until it is fixed.

The script refuses to release without `--docs-review`. It runs fmt and clippy (the pull request's CI runs the tests), sets the version, dates the changelog section, pushes, opens a pull request
into `main` and turns on auto-merge. Then GitHub does the rest: it merges once the required checks
pass, `tag-release.yml` tags the merge and starts `release.yml`, and that builds the downloads,
publishes the release and updates the Homebrew cask. If a required check fails, nothing is
released: push a fix to the branch. A build job that never got a runner (GitHub cancels it
without running a step) is re-run by `release-retry.yml`, up to 10 attempts, and the publish
follows. If `release.yml` fails otherwise, run it again on the tag (Actions → Release → Run
workflow). If the merge got no tag at all (GitHub sometimes doesn't start a push's
workflows, as with 0.6.9), run Tag release by hand on `main` (Actions → Tag release → Run
workflow).

## CI and release builds

- **Actions and secrets.** Every action is pinned to a commit (Dependabot moves the pins), and
  a secret is given only to the step that uses it: the Google client to the release builds, the
  Homebrew tap's deploy key to the cask update.
- **Caches.** `rust-cache` keeps compiled dependencies. A run can restore caches saved on its own
  branch or on `main`, and a release runs for a tag, so `release-cache.yml` builds the release
  binaries on `main` (when `Cargo.lock` changes, and weekly) and saves them under
  `release-<platform>`; `release.yml` restores those and saves nothing. CI saves from `main` only,
  and not for its Intel job.
- **What runs on a pull request.** fmt, clippy and the tests on Linux and macOS (the required
  checks), and build, clippy and the sandbox's tests on Windows. Only after a merge to `main`:
  the same on an Intel Mac. Only when `crates/remote` or `Cargo.lock` changes: the live SSH
  test from Windows (`ssh-windows.yml`); the file server's builds (`fileshare.yml`) when
  `crates/fileshare`, the sandbox or `Cargo.lock` change.
  The repository has 10 GB for caches; caches unused for a week are deleted.
- **Build logs.** Release builds run through `script/ci-build.sh`: `cargo build --timings` with the
  machine's memory, swap (Windows: commit charge), disk, CPU and largest processes printed every
  30 s between cargo's lines. Each build job's summary says how it went, how many crates were
  compiled (nearly all of them: the cache wasn't used), the peak memory and, after a failure, the
  end of the log. The log, the samples and cargo's timings report (`cargo-timing.html`) are in the
  job's `build-log-<platform>` artifact, also when the build failed or ran out of time. A build
  stops after 60 minutes (a normal one takes 15–25), so one that stalls fails with its logs.
- **The Windows installer.** The Windows build also compiles `packaging/windows/pistachio.iss`
  with Inno Setup into `Pistachio-<tag>-windows-x86_64-setup.exe`, then installs it silently,
  checks the program, its version information and the Start menu entry, and uninstalls it. The
  zip stays: the in-app updater uses it. Running the Release workflow by hand on a branch
  (Actions → Release → Run workflow) builds everything without publishing.
- **Macs.** Both zips are built on Apple Silicon: `-macos-arm64.zip` and `-macos-x86_64.zip`
  (Intel). Before publishing, the Intel one is unpacked and run on an Intel Mac
  (`macos-15-intel`). The Homebrew cask comes from `packaging/homebrew/pistachio.rb` (one
  download per architecture): edit it there, the release fills in the version and checksums and
  pushes it to the tap.
- **The image engine for Intel Macs.** stable-diffusion.cpp has no Intel Mac build, so
  `image-engine.yml` builds the commit `crates/image-gen` pins, on an Intel Mac. It runs when the
  workflow changes; run it by hand on `main` with **publish** to upload the zip to the
  `image-engine-<release>` pre-release, then pin its size and SHA-256 in
  `crates/image-gen/src/engine.rs`. The upload never replaces a zip that is already there (a
  rebuild has another SHA-256, and the app checks it): a new build needs a new name. Moving to
  a new stable-diffusion.cpp release means a new build there too.
- If a release build fails, read its summary and artifact first; run it again only once the
  cause is known.

## Handy tools

```bash
cargo build --profile local -p pistachio       # optimised like a release, rebuilt in seconds
script/bundle-macos.sh [debug|release|local]   # wrap the binary in Pistachio.app (macOS)
script/shot.sh <folder> out.png terminal,diff   # relaunch the local build and screenshot it
script/measure-memory.sh                 # memory of a running instance and its pi children
script/perf.sh [release|debug] [runs] [baseline.json]   # time startup, navigation and quitting
script/check-linux-displays.sh <app> <folder>  # that the app opens on X11 and on Wayland (Linux)
script/make-icon.sh                      # regenerate the .icns / PNG / Windows .ico from icon.svg
script/set-version.sh 0.5.0              # bump the version (Cargo.toml, Cargo.lock, README install links)
script/update-searxng.sh                 # move the pins of the SearXNG the app can download
script/update-parsers.sh                 # move the pins of the document parsers the app can download
script/update-local-models.sh <radar>    # copy the local-model catalog from a local-llm-radar checkout
script/make-word-vectors.py              # rebuild the word table the search in Settings uses
script/update-tokenrouter.py             # what public lists say of TokenRouter's models (no key)
script/release.sh 0.5.0 --docs-review <file>   # release a version (see Releasing)
script/ci-build.sh --release --locked    # CI: a build with resource samples and timings (see CI and release builds)
```

`script/shot.sh` stops any running `Pistachio.app` first.

**Opening views at startup.** `PISTACHIO_OPEN` takes a comma-separated list, which makes layout
checks scriptable:

- Mode and panels: `chat`, `code`, `terminal`, `diff`, `files`, `no-sidebar`;
  `diff-expand-all` opens the Diff tab with every file expanded, and `expand-tools` expands
  every tool call in the chat (like Ctrl+O); `view-file:<path>` opens a file (relative to the
  folder) in the Files tab's viewer, `view-text:<path>` and `view-pdf:<path>` one in the text or PDF
  viewer, and `image:<path>` a picture in the picture viewer.
- Docked above the composer: `question` and `question-plain` (the sandbox gate's push question,
  with and without a warning), `question-web` (its question about a website), `help-request` and `help-request-open` (a `request_user_help` pill,
  folded and opened).
- Sessions and popovers: `latest`, `new-chat` (like ⌘N), `attach`, `context`; `find:<text>` opens the find bar
  searching for `<text>`; `attach:<path>` attaches a file and `send:<text>` sends `<text>` as a
  message, once what is attached is read; `image-viewer:<n>` opens the picture viewer on the session's
  `<n>`th picture; `side-chat` opens a side chat of it 2 s after start; `report-check` opens how the session's last deep search report was checked.
- Projects: `new-project-shared` (the New project page on Shared), `project-start:<project id>` (its
  start screen), `invite:<project id>` (its invite dialog), `open-artifact:<project id>:<path>`.
- Dialogs: `add-host`, `manage-hosts`, `pi-missing` (the card that installs or finds pi), `models`, `models-provider:<id>`, `models-server:<address>`,
  `models-model:<provider>/<model>` (that model's fields), `edit-models`, `speech-download`, `download-ask:<id>` (asks
  whether to download that speech or naming model, or parser).
- Crash reports: `crash` panics on purpose in debug builds (the next start then offers the
  report); `crash-report` shows the card for the newest unanswered report. To try the other kinds
  in any build, start Pistachio with `PISTACHIO_CRASH_TEST` set to `segfault`, `abort`,
  `stack-overflow`, `out-of-memory`, `hang` (then force-quit it), `thread-panic` or `panic`; with
  `PI_CODING_AGENT_DIR` pointing at an empty folder, your own settings and reports stay apart.
- Skills page: `skills`, `new-skill`, `open-skill:<path>`; the Settings page: `settings`
  (`settings-models`, `settings-web`, `settings-ssh`, `settings-file-sharing`, `settings-speech`, `settings-names`, `settings-documents`, `settings-security` and `settings-tools` open those pages, `settings-git` its Git and GitHub section, `settings-at:<page>:<section>` any page scrolled to a section, 0 being General, as for the documentation's screenshots (`settings-later:<page>:<section>` does the same 8 seconds later, once a page's lists have loaded, for a section further down); after `settings-web`,
  `web-advanced` opens its advanced sections,
  `searxng-setup` asks whether to download SearXNG and `searxng-get` downloads and runs it); `type-name:<text>` plays the
  sidebar's typing animation for the open session 2.5 s after start (nothing is saved).
- Speech: `dictate` presses the microphone, `speech-get:<id>` downloads that model.
- SSH: `host-view:<host id>` (a saved connection's settings), `file-server:<host id>` (file sharing
  there); `ssh:<alias>`, `remote:<alias>:<folder>` and `remote-latest:<alias>` open a remote
  session once connected. Panels listed after them apply to that session.

**Response times.** `script/perf.sh` builds the app and runs a fixed navigation script
(`PISTACHIO_BENCH=1`, see `crates/app/src/window/bench.rs`) against generated sessions in a
private pi folder, then prints the median time from each input to the frame that shows its
response on screen, plus startup phases, the time to quit and render times per view. Pass the
`summary.json` of an earlier run to compare. The window takes focus for about 20 s per run, and
each run moves one generated session to the Trash. `PISTACHIO_PERF=<file.jsonl>` records the
same measurements in a normal session.

**Update prompt.** In debug builds, `PISTACHIO_PRETEND_VERSION=0.0.1` makes "Check for
Updates…" treat the latest release as new.

**Separate state.** Setting `PI_CODING_AGENT_DIR` to a scratch folder runs the app with its
own state, so it won't touch your normal pi sessions or settings.

**The scripted demo.** `script/demo/record-demo.sh` records `docs/media/demo.mp4`, a short tour of
the app (the README shows the YouTube videos instead). It needs [OpenScreen](https://getopenscreen.com) (`brew install --cask openscreen`) and
`ffmpeg` (`gifski` too for `post.sh --gif`, a short looping GIF), plus the model named in
`script/demo/readme-demo.toml`. It sets up an isolated agent dir and a demo project in `/tmp`,
plays the storyboard in the app's demo mode (`PISTACHIO_DEMO=<storyboard.toml>`, see
`crates/app/src/demo`) while OpenScreen records the window, then edits the take
(`script/demo/post.py`). Leave the mouse and keyboard alone while it records. The steps also run
on their own: `setup.sh`, `record.sh` and `post.sh` in `script/demo/`.

**Demo videos.** `video/video_generation.md` says how the longer demo videos are recorded and
edited, with the recorder, helpers and per-video scripts beside it. Two switches help:
`PISTACHIO_TEXT_MASK=<file>` replaces text as it is drawn (`from<TAB>to` pairs of the same byte
length, see [vendor/README.md](vendor/README.md)), so host names, users and folders show generic
stand-ins, and `PISTACHIO_DEMO_START_DIR=<path>` is where the remote "Open a folder" dialog starts
when the host has no recent folders. Keep the real mask file out of the repository.

## Tests against real hosts

These tests are all `#[ignore]`d. Run them with `PISTACHIO_SSH_TEST_HOST=<alias>`:

- `cargo test -p remote --test live -- --ignored`: connection, probe, quoting, remote git,
  files, sessions and trash in a scratch folder.
  - `live_install` installs pi on the host, so it writes to the host.
- `cargo test -p pistachio -- --ignored`: RPC over SSH with a scripted fake pi.
  - `real_pi_over_ssh` starts real pi the way a remote session does.
  - `askpass_prompt_reaches_the_app` also needs `PISTACHIO_SSH_PASSWORD_HOST`, a host that
    offers password login.

`PISTACHIO_PREVIEW_CHECK=<folder of session copies> cargo test -p pistachio preview_matches_pi --
--ignored` runs real pi on each session file and checks that the history Pistachio previews
from the file matches pi's (use copies: pi may migrate files it opens).

`script/test-sandbox.py` runs the sandbox's extension in real pi with a scripted model, in a
made-up home folder: commands, file tools and watched commands (`monitor`) that should be
allowed or blocked (`cargo build` first).

`script/test-deepsearch.py` runs deep search's extension in real pi, with a scripted model, search
service and pages on this computer (`cargo build` first). It covers what no unit test can: sending
the model back, revisions, a model that does not answer, Esc and more.

`LOCAL_MODELS_LIVE=lfm3-1.7b/gguf-q4_k_m/llama-cpp cargo test -p local-models --test live --
--ignored --nocapture` really downloads an engine and a model (about 1 GB), starts it and asks it
something; any `<model>/<build>/<engine>` that runs on the computer works.
Shared projects on one's own device: `cargo test -p remote fileshare -- --ignored` installs the
file server into a scratch `HOME` on this computer the way the app does over SSH (run
`cargo build -p fileshare` first). `PISTACHIO_FILESHARE_SSH_HOST=<alias>
PISTACHIO_FILESHARE_BIN=<pistachio-fileshare built for that host> cargo test -p fileshare --test
over_ssh -- --ignored --nocapture` installs it on a real host and has two Pistachios share a
project through it over the Internet; it removes `~/.pistachio/fileshare` there afterwards, so
don't run it on a host that keeps projects. The Linux builds are in the File server workflow's
artifacts (`gh run download <run> -n asset-fileshare-linux-x86_64`).

`cargo test -p local-models typical_computers -- --ignored --nocapture` prints what typical
computers would be offered, to look over after moving the catalog.

`cargo test -p pi-install installs_into_a_scratch_home -- --ignored --nocapture` really installs
Node.js and pi the way **Install pi** does, into `~/.pistachio/server` of whatever `HOME` the test
binary runs with (run it with a scratch `HOME` to leave yours alone; on Windows it is the user's
folder).

`cargo test -p documents --test live -- --ignored --test-threads 1` really downloads the document
parsers (2 GB, into a temporary folder) and reads a PDF with each; add `pymupdf4llm`, `docling` or
`mineru` for one of them.

`TITLES_PI_MODEL=<provider/model> cargo test -p titles real_pi -- --ignored --nocapture` names
a few sample first messages with real pi and that model (the conversation-model namer).

`IMAGE_GEN_LIVE_BIN=<folder with sd-server> IMAGE_GEN_LIVE_IMAGES=<images folder with
models/sd-turbo/> cargo test -p image-gen --test live -- --ignored --nocapture` starts the real
image engine with SD-Turbo and makes a picture through its API, previews included, as
`generate_image` does (download SD-Turbo in Settings → Image generation first).

`crates/transcript/tests/fixtures` holds sanitized recordings of real `pi --mode rpc`
sessions. The replay tests check that streaming and history render the same way.

## Reporting security issues

Please don't open public issues for vulnerabilities; see [SECURITY.md](SECURITY.md).

## License

By contributing you agree that your work is licensed under the project's dual
[MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) license.
