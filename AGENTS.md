# Notes for agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first: ground rules, setup, and the checks to run before a
pull request.

To find your way in the code, read [docs/MAP.md](docs/MAP.md): one line per crate and app folder.
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) says how they fit together and where a new file goes.
Anything new in Settings, and any new page or section of the documentation site, gets search
keywords (CONTRIBUTING.md, "Before you open a pull request").

## Keep `target/` small

Build output piles up (debug, release and test builds, stale incremental caches) and has passed
90 GB. When a task builds or tests, check its size first with `du -sh target`, in every checkout
and worktree you build in (each has its own `target/`). Above 40 GB, run `cargo clean` before
building, and say so: the next build starts from scratch (a few minutes in release). Never clean
while another build or test in that checkout is running.

## Build the app with `--profile local`, and as few times as you can

To run, try, screenshot or install the app on this computer, build it with the `local` profile,
unless the user asks for something else:

```bash
cargo build --profile local -p pistachio   # about 20 s after a change
script/bundle-macos.sh local               # target/local/Pistachio.app, to copy to /Applications
```

- **Never** `cargo build --release` or a debug `cargo build` to try the app: a release rebuild
  takes minutes (it is for the downloads, which CI builds), and every other profile is a second
  copy of the whole build in `target/`.
- To check that code compiles, use `cargo check` or `cargo clippy`, not a build. Tests build
  their own (debug) binaries; run them when the task needs them, not after every edit.
- One cargo command at a time, never two in parallel: they fight for the CPU and both crawl.
- Build once when the work is ready to be looked at, not after each change.

## Build the design that was picked, exactly

When you show the user design options (mockups) and they pick one, what you build must look
the same as the mockup they picked. This is not a starting point or an inspiration:

- The same elements, in the same order and layout, with the same text. Nothing added (no extra
  icon, description, hint line or button) and nothing left out.
- The same button styles, colors, sizes and spacing. Draw mockups with what the app can really
  do (its colors, button styles, fonts), so the picked one can be built as it is.
- If something in the picked design can't be built, or you think it should differ, stop and show
  the user the changed design before building it. Never change it silently.
- Before you say it is done, take a screenshot of the built screen and put it beside the mockup.
  Fix every difference you see. A screen that differs from the picked mockup is not done.

## Releasing

Only when the user asks to release a version. After a documentation review, it is one command:

1. Make sure what changed is under `## [Unreleased]` in `CHANGELOG.md` and committed. Issues close
   on the merge when a commit says `Fixes #<number>`.
2. Review the documentation, every release, even a patch or internal-only one and even when no
   documentation file changed. Follow "Review the documentation before every release" under
   Releasing in [CONTRIBUTING.md](CONTRIBUTING.md): learn what changed from the commit messages
   since the last tag, the changelog and pull requests' descriptions (not by reading every diff:
   inspect code only for a specific open question), go through all the documentation, fix and
   commit what is stale, missing or contradictory, build the site when its content changed, and
   write the summary to a file outside the repository. If something stays unclear or validation
   fails, stop and tell the user instead of releasing.
3. Run `script/release.sh <version> --docs-review <file>` on the branch with the changes (allow
   a few minutes: it runs fmt and clippy). It opens the pull request, with the review in it, and
   turns on auto-merge.
4. Watch it through to the published release, as "Watch pull requests yourself" below says. The
   merge, tag, builds, GitHub release and Homebrew update happen on GitHub: don't merge, tag or
   publish by hand. Give the user the pull request's link, and say when the release is published.

If the script refuses, it says why: fix that and run it again.

## Watch pull requests yourself

Never turn on the app's Auto-fix (its CI monitor) for a pull request, and don't ask the user to.
Instead, once a pull request is open, start a watcher job on it in the background, for example
`gh pr checks <number> --watch --fail-fast`, and for a release also the runs that follow the merge
(`gh run watch` on the tag's Release run). When something fails, fix it yourself: read the failed
job's log, push a fix to the pull request's branch, rerun a job that failed for reasons outside
the code (no runner, a network error), and start the watcher again. Resolve merge conflicts and
answer review comments the same way. Stop when the pull request is merged or closed, or, for a
release, when it is published.
