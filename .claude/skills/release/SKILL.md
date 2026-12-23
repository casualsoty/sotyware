---
name: release
description: Publish a new sotyware version, e.g. "/release 0.1.7". Merges every local and remote branch into main (asking first), deletes the merged branches, runs every check, raises the version, and walks the tag through release.yml to a verified GitHub release. Only the user starts it.
argument-hint: <X.Y.Z>
disable-model-invocation: true
---

# Release sotyware $ARGUMENTS

The version to release is `$ARGUMENTS` (tag `v$ARGUMENTS`). The repository's
default branch is **`main`** (there is no `master`; "merge with master" means
`main`).

The canonical procedure is
[docs/development/release.md](../../../docs/development/release.md#publishing-a-release):
read its "Publishing a release" section before starting, and follow it where it
is more precise than this skill. AGENTS.md's rules hold throughout: never push,
tag, delete a remote branch or approve a deployment without the maintainer's
explicit go-ahead **for that step**; never rewrite history; never weaken a test
to make it pass; report exactly what ran where.

Keep a task list (`update_plan`) with one step per phase below. Stop and ask
with `AskUserQuestion` at every **[ask]** marker; a "yes" at one marker does not
cover the next.

Shell notes (from memory, they bite every release): the tool shell is zsh (an
unquoted `$var` never word-splits: use arrays or literal lists); `grep` is
ugrep (use `command grep` in checks); never `pkill -f`; put
`$HOME/.nvm/versions/node/v24.22.0/bin` first on `PATH` and drop `/mnt/c`
entries before any `npm`/`node` call; `gh run list --commit` needs the full
SHA; write long-running watchers as bash scripts in the scratchpad.

## 1. Validate the argument

- `$ARGUMENTS` must match `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$`
  (release.yml refuses anything else). If it is empty or malformed, stop and
  ask for the version.
- `git fetch --prune --tags origin`. The tag `v$ARGUMENTS` must exist neither
  locally (`git tag -l`) nor on GitHub (`git ls-remote --tags origin`), and
  `gh release view v$ARGUMENTS` must find nothing. A version once published,
  or deleted under immutability, can never be reused.
- It must be greater than the latest release
  (`gh api repos/casualsoty/sotyware/releases/latest --jq .tag_name`) and the
  current version in `package.json`. If it skips a number (0.1.6 → 0.1.8) or
  bumps minor/major, **[ask]** to confirm.

## 2. Preflight

- `git status --short`: the working tree must be clean except for the
  untracked `.claude/` folder. Do not stash, commit or discard the maintainer's
  changes; if anything else is dirty, stop and **[ask]**.
- `git worktree list`: the main checkout must be on `main`. Other session
  worktrees live under `.claude/worktrees/`.
- Other sessions may be working on this repository and pushing `main`
  meanwhile: check `list_sessions` (any `isRunning` on this repo) and
  `gh pr list --state open`. If something is running or a PR is open,
  **[ask]** whether to wait or go on without it.
- Compare `main` with `origin/main` (`git rev-list --left-right --count
  main...origin/main`). Fast-forward a behind `main`
  (`git merge --ff-only origin/main`); if `main` is ahead, list the unpushed
  commits in the summary; if it has diverged, stop and **[ask]**.
- `gh auth status` must succeed.

## 3. Inventory the branches

Collect every branch other than `main`:

- local: `git for-each-ref --format='%(refname:short)' refs/heads`
- remote: `git for-each-ref --format='%(refname:short)' refs/remotes/origin`
  (skip `origin/HEAD` and `origin/main`)

For each, record: commits ahead of / behind `main`
(`git rev-list --left-right --count main...<b>`), whether it is already merged
(`git merge-base --is-ancestor <b> main`), its last commit date and subject,
whether a local and a remote copy exist and differ, and whether a worktree
holds it (and if that worktree is dirty: `git -C <wt> status --short`).

Show this as one table and **[ask]** which branches to merge (default: every
unmerged one; the maintainer asked for "all"). Point out anything suspicious:
a branch whose remote and local copies have diverged, a branch held by a
dirty worktree, a branch with no commits since a long time, an experimental or
`wip` name.

## 4. Merge into main

For each branch chosen, oldest first:

1. Prefer the remote copy when it is ahead of the local one, the local one
   when it is ahead; if they diverged, **[ask]**.
2. `git merge --no-ff <branch> -m "Merge branch '<branch>'"` (or a
   fast-forward when the branch is directly on top of `main`, as earlier
   merges did).
3. On a conflict: read both sides and resolve only when the intent is clear
   (docs that both appended to, status.md entries, the stack table). For any
   conflict in code whose resolution is a judgement call, `git merge --abort`
   and **[ask]**. Never resolve by taking one side wholesale without reading
   the other.
4. After each merge, `git diff --stat` it against the previous `main` and make
   sure the docs it carries still agree with what `main` now says (AGENTS.md,
   CONTEXT.md, the 152-command count, status.md).

## 5. Check everything on the merged main

Run the checks of
[workflow.md](../../../docs/development/workflow.md#checks-run-before-every-commit-that-touches-code)
and stop on any failure (fix it as its own commit, or **[ask]**):

```bash
npm ci
npm run check
npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings
npm run test:headless
```

Also:

- `cd src-tauri && cargo clippy --all-targets --features test-profile --target-dir target/test-profile -- -D warnings`
  (as `ci.yml` runs it; `build.rs` refuses the feature in any other target
  directory, ADR-027)
- `npm run build:release -- --bundles deb` (proves the release build and its
  path guard on Linux)
- `npm run test:update-manifest` and `npm run test:release-assemble` (the
  release tools release.yml relies on), plus `actionlint -shellcheck` if any
  merged branch touched `.github/workflows/` (fetch it into the scratchpad,
  see memory)
- `node scripts/update-manifest.mjs check-key` and
  `node scripts/update-manifest.mjs release-repository --expect casualsoty/sotyware`
- AGENTS.md's stack table still matches the lockfiles if a merge changed
  dependencies; relative links in changed docs resolve.

Windows and macOS cannot be checked here; they are left to `ci.yml` and
`macos.yml` after the push (step 7). Say so in the report.

## 6. Raise the version

1. `npm version --no-git-tag-version $ARGUMENTS` (package.json and
   package-lock.json).
2. `version = "$ARGUMENTS"` in `src-tauri/Cargo.toml` (the `[package]` one
   only), then `cd src-tauri && cargo update -p sotyware`.
3. `"version": "$ARGUMENTS"` in `src-tauri/tauri.conf.json`.
4. Run release.yml's agreement check locally (the "The tag and every version
   agree" step of `.github/workflows/release.yml`, with `REF_NAME=v$ARGUMENTS`):
   all five files must say `$ARGUMENTS`. The account service in `server/`
   keeps its own version.
5. Add a "preparing $ARGUMENTS" entry to `docs/status/status.md`, written like
   the previous ones (what the release contains, what was run where).
6. Commit only those files:
   `chore: raise the version to $ARGUMENTS`, with a body listing the changes
   since the previous tag (`git log --oneline v<previous>..HEAD`) and the
   checks run in step 5, ending with the attribution line from the system
   reminder.

## 7. Push main and let CI pass  **[ask]**

Show `git log --oneline origin/main..main` and **[ask]** before
`git push origin main`. Then watch, on the full SHA of the pushed commit,
`ci.yml` and `macos.yml` (automatic on pushes to `main`; docs-only pushes start
none). Watch with a bash loop over
`gh run view <id> --json status,conclusion,jobs` every 60 s, not
`gh run watch --exit-status`.

- A failure caused by the runner (the Intel Mac at half speed, a timing limit)
  can be re-run with `gh run rerun <id> --failed` once the whole run has ended;
  say that it was a re-run.
- A real failure needs a fix commit, a new push **[ask]** and new runs.

Then, once both have passed (the rehearsal reuses their results, ADR-081),
**[ask]** whether to rehearse: `gh workflow run release.yml --ref main`
(a dry run by default; about 22 minutes; never on a branch). Recommended after
any workflow change.

## 8. Delete the merged branches  **[ask]**

Only now, with `main` pushed, list the branches that are ancestors of
`origin/main` and **[ask]** to delete them:

- A worktree under `.claude/worktrees/` that holds a branch: make sure its
  session is not running, then `git worktree remove <path>` **without**
  `--force` (it refuses a dirty one). A dirty worktree: `git -C <wt> checkout
  --detach` keeps its files and frees the branch; **[ask]** before discarding
  anything.
- Local: `git branch -d <b>` (never `-D`; it refuses unmerged work).
- Remote: `git push origin --delete <b>`, only for branches that
  `git merge-base --is-ancestor origin/<b> origin/main` confirms.
- Branches not merged (the maintainer left them out in step 3) stay; list them.

## 9. Release notes and tag  **[ask]**

Draft the notes from `git log v<previous>..main`, written for users in the
style of the previous tags (`git cat-file -p v<previous>`): one paragraph per
user-visible change, plain prose, no commit hashes, no internal test details,
sotyware lowercase, British spelling, and the closing paragraph on unsigned
Windows installers and SmartScreen while that is still true. Never claim
support beyond Windows 11 (release.md's support scope).

Show the full notes and **[ask]** for approval or edits. Then:

```bash
git tag -a v$ARGUMENTS -m "sotyware $ARGUMENTS" -m "<notes>"
```

(previous tags are annotated, not signed; use `-s` only if the maintainer has
a signing key set up and asks for it). Check `git cat-file -p v$ARGUMENTS`,
that it points at the pushed `main` commit, then **[ask]** before
`git push origin v$ARGUMENTS`. The tag's message becomes the published release
notes and the text the app shows; a pushed tag can never be moved.

## 10. Watch release.yml

The tag push starts `release.yml`. Watch it like step 7 (build jobs about
14 minutes). When the run's status is `waiting`, `publish` waits for the
`release` environment: tell the maintainer to click **Review deployments** on
the run's page. Never approve it yourself unless the maintainer explicitly asks
you to in this conversation.

On a failure, follow release.md step 5 exactly: what is left depends on how
far `publish` got (before the pre-release: nothing public, re-run failed jobs
after the whole run has ended; after the pre-release or the promotion: do not
delete anything in haste, **[ask]**).

## 11. Verify the published release

Without a token (anonymously):

- `gh api repos/casualsoty/sotyware/releases/latest --jq .tag_name` is
  `v$ARGUMENTS`; the release is not a draft or pre-release.
- Download every asset into a new scratchpad folder, check them against
  `SHA256SUMS` and GitHub's digests.
- `https://github.com/casualsoty/sotyware/releases/latest/download/latest.json`
  and its `.sig` equal the release's own, and
  `node scripts/update-manifest.mjs verify --manifest latest.json --sig latest.json.sig --pubkey src-tauri/update-key.pub --artifacts <dir> --current <previous>`
  passes; the manifest's notes are the tag's message.

## 12. Record the release

As the previous "record the release" commits did (`git log --grep 'record the
release of'`): a "Release $ARGUMENTS" section in `docs/status/status.md`
(run id, what passed, re-runs, approval, what was verified), and the release
lists in `AGENTS.md`, `README.md`, `docs/CONTEXT.md`,
`docs/development/release.md` (intro and support-scope row) and
`docs/architecture/accounts.md`; `docs/status/limitations.md` where a fixed
limitation is now released. Check relative links, commit as
`docs: record the release of v$ARGUMENTS`, and **[ask]** before pushing.

## Report

End with: the branches merged and deleted (and those kept), the checks run
locally (WSL2) with their counts, the hosted runs with ids and results
(re-runs named), the release URL, what was verified, and what remains
unverified (the installation test on a disposable Windows 11 is still to do).
