# Releasing

How a new version of CyberGhost VPN for Linux is numbered, built and published. For
building on its own, see [Development](development.md).

- [Bumping the version](#bumping-the-version)
- [GitHub Actions](#github-actions)
- [Releasing from your machine](#releasing-from-your-machine)

## Bumping the version

The version lives in `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`,
the AppStream metainfo, `CHANGELOG.md` and the file names in the README.
`scripts/bump-version.sh` updates all of them together:

```bash
scripts/bump-version.sh patch          # or minor, major, or an explicit 1.2.3
scripts/bump-version.sh minor --summary "One paragraph for the release notes."
scripts/bump-version.sh --check        # every version field agrees (CI runs this)
git push origin main                   # publishes the release (built by GitHub Actions)
```

The new `CHANGELOG.md` entry is the "Unreleased" section when it has content, otherwise
the commit subjects since the last release. The script commits the result as
`Release vX.Y.Z`; edit the entry with `git commit --amend` before pushing if you want to.

The privileged helper has its own version in `helper/Cargo.toml`: bump it by hand when its
interface changes, so that installed apps ask to update it.

## GitHub Actions

- **CI** (`.github/workflows/ci.yml`), on every push and pull request: version fields,
  shellcheck, TypeScript type check and frontend build, then clippy and the tests of the
  helper and the backend. It skips changes that only touch docs.
- **Release** (`.github/workflows/release.yml`), when a push to `main` changes the version
  in `package.json` and that version has no release yet: builds every package in the
  Ubuntu 22.04 container, checks them, and publishes the `vX.Y.Z` tag and GitHub release
  with the notes from `scripts/release-notes.sh`: what the app is, the changelog entry,
  downloads, install commands, the bundled CLI and the SHA-256 sums. You can also start it
  by hand (Actions → Release → Run workflow) to publish the current version.
- **Bump version** (`.github/workflows/bump.yml`), started by hand (Actions → Bump version
  → Run workflow, choose patch, minor or major): runs `scripts/bump-version.sh` on `main`,
  pushes the commit and runs the release.

## Releasing from your machine

`scripts/release-local.sh` does the same as the Bump version and Release workflows, but
builds the packages and the AppImage on your machine, so the release uses no GitHub
Actions minutes. It needs podman or docker (or `--native`), push access to `origin` and
the GitHub CLI logged in (`gh auth login`).

```bash
scripts/release-local.sh patch                 # or minor, major, 1.2.3; npm run release -- patch
scripts/release-local.sh minor --summary "One paragraph for the release notes."
scripts/release-local.sh                       # build and publish the current version
scripts/release-local.sh patch --no-publish    # bump, build and check only: nothing is pushed
scripts/release-local.sh --skip-build          # publish the build already in release/
```

It runs from an up-to-date `main` with a clean working tree, then:

1. bumps the version and commits `Release vX.Y.Z` (`scripts/bump-version.sh`);
2. builds every package in the Ubuntu 22.04 container (`scripts/build.sh`; `--native` and
   `--offline` are passed on);
3. checks the artifacts, `SHA256SUMS` and that `BUILDINFO` names this commit, and writes
   the release notes to `build/release-notes.md`;
4. asks for confirmation (`--yes` skips it), pushes `main` and the `vX.Y.Z` tag in one
   atomic push and creates the GitHub release with the same files and notes as the workflow.

Because the tag arrives with the commit, the Release workflow started by that push sees
that the version is already tagged and stops after its short check, without building. CI
still runs on the push as usual.

When a step fails after the bump, the release commit stays local: fix the problem and run
`scripts/release-local.sh` again without a version to resume, or drop the commit with
`git reset --hard HEAD~1`. If only the GitHub release creation failed,
`scripts/release-local.sh --skip-build` retries it with the same build.
