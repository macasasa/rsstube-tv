# Publishing: releases, and going public

Nothing personal is ever published: no name, no home folder, no address, no key. This page is
what guards that, and the steps a person takes.

## The guards

| When | What | Where |
| --- | --- | --- |
| Every commit, on the developer's machine | secrets (gitleaks) | the developer's own hook |
| Every pull request and every change to `master` | tests; secrets in all history (gitleaks); personal data in files and commits | `.github/workflows/checks.yml`, `scripts/check-public.sh` |
| Every pull request | the package is built as a release builds it, its server is run, and everything in it is searched | the `package` job, `scripts/ci-build.sh`, `scripts/check-release.sh` |
| A release | the same, and it refuses to run without the personal words to search for | `.github/workflows/release.yml` |
| A release | SHA256SUMS signed with the release key; refused without the key, or with a key the app doesn't carry | `scripts/sign-release.js` |
| Publishing a release | the server's image is built from the release's own program (checked against `SHA256SUMS`) and run as TrueNAS runs it before it is pushed | `.github/workflows/image.yml`, `scripts/check-truenas.sh` |
| Going public | a full audit of exactly the files that become the first commit | `scripts/export-public.sh` |

**The personal words** (`scripts/personal-terms.sh`) are the names a search can't guess: a
person's, a machine's. They are never in the repository. On GitHub they are the secret
`PERSONAL_TERMS`, a pattern such as `firstname|lastname|machinename`; on a developer's machine
they are that machine's user and name, plus any line in `~/.config/rsstube/personal-terms`.
Matches are reported by place and count, never printed. The one text that holds such a word on
purpose, the project's contact address, is excused in exactly that form
(`scripts/personal-terms.sh --public`); the word alone, anywhere else, is still found. Test data
uses made-up names, never a real person's.

Electron's own files are not searched for these words when they are byte for byte the ones
Electron hands out (the packager's downloaded archive is the reference): Chromium is large
enough to hold almost any word, and nothing of ours can be in a file we didn't change. Keep the
words specific all the same; a common word will be found in the app's own text.

**Set the secret in the web UI** (repository Settings, Secrets and variables, Actions, New
repository secret), not with `gh secret set`. Until it is set, pull requests still get every
other search, and the Release workflow refuses to run.

## Releases are built on GitHub, never on a developer's machine

A program remembers the folders it was built in, and an archive remembers who owned its files.
`scripts/package.sh` rewrites both wherever it runs (`--remap-path-prefix`, every file owned by
root), and `scripts/check-release.sh` proves it on the result. A local build is for the USB
drive on the desk; what is handed out comes from the Release workflow:

1. Merge what the release should hold into `master`, with the version raised to the same number
   in `package.json`, `server/Cargo.toml` and `worker/Cargo.toml` (and their lock files). The
   workflow stops at once when they differ or the version is already released or drafted.
2. GitHub, Actions, Release, Run workflow (on `master`).
3. It builds the Linux app and the server, runs the server, searches everything, and leaves a
   **draft** release with the files and `SHA256SUMS`. The draft's text starts as a line per
   change since the last release.
4. Read the draft and put its text into a few plain lines of what is new: a server's admin is
   shown them (without the last line, which says what was built). Then publish it. Publishing
   is the one step that makes it public, and it is also a deploy: the Image workflow starts by
   itself, puts the release's server into `ghcr.io/macasasa/rsstube-server` as its version and
   as `latest`, and every home server on `deploy/truenas.yaml` is offered the update.

Files of a release: `RSSTube-linux-x64.tar.gz` (the app), `install.sh`, `README.txt`,
`Install-RSSTube.desktop` (the file a person downloads and opens to install),
`rsstube-server-linux-x64` (the server by itself, for a home server), `SHA256SUMS`, and
`SHA256SUMS.sig`. Publishing is also how every installed app hears of the update. The image is
that same server file in a container, never a second build.

**The worker's image** (`ghcr.io/macasasa/rsstube-worker`) is published by the Worker image workflow,
with each release and whenever yt-dlp has a new build, looked for once a day. It checks yt-dlp
against its makers' signature (`deploy/yt-dlp.key`). Deno's version is written in
`scripts/build-worker-image.sh` and raised by hand. GitHub stops a daily schedule after 60 days
without a commit: turn it on again under Actions.

**The first image only:** a package on GitHub starts private. After the first run of the Image
workflow, and of the Worker image workflow, make it public once (the profile's Packages,
`rsstube-server` and `rsstube-worker`, Package settings, Change visibility). **A person's step.**
Until then a home server can't fetch it, and TrueNAS can't install a YAML that names it.

## The release key

Installed apps update themselves, and take an update only when the release's `SHA256SUMS`
carries the release key's signature (`core/updates.js` holds the public half). So a download
that is damaged, or made by anyone who isn't the Release workflow, is never installed, even if
the GitHub account were taken over.

- **The private half** is the GitHub secret `RELEASE_SIGNING_KEY` (an Ed25519 key in PEM), and
  a copy on the owner's Mac in `~/.config/rsstube/release-signing-key.pem`. Keep another copy
  in a password manager: it is the only way to sign updates the installed apps will take.
- **Set the secret in the web UI**, like `PERSONAL_TERMS`. The Release workflow refuses to run
  without it, and refuses a key whose public half isn't the app's.
- **If it is ever lost or leaked:** make a new pair, put the new public half in
  `core/updates.js` and the private half in the secret. Apps installed before can't take
  updates signed with the new key, so each is installed again once with "Install RSSTube".

## Going public

The public repository is a new one with a single first commit, not this one made public: this
one's history, pull requests and build logs were written while it was private. It stays
private, as the archive.

1. Set `PERSONAL_TERMS` (above) and make sure `~/.config/rsstube/personal-terms` lists every
   word that must not appear.
2. `scripts/export-public.sh ../<new name>`: the files of `master` in a new folder as one
   commit, audited first (the pull-request search, files that don't belong, hidden details in
   pictures, the commit's author). It refuses on any finding and creates nothing on GitHub.
3. Create the public repository on GitHub and push the one commit. **A person's step**, since it
   can't be taken back.
4. In the new repository, before anything else is pushed:
   - Settings, Code security: secret scanning and push protection on (free for a public
     repository; not available while private).
   - Settings, Secrets: `PERSONAL_TERMS` again (secrets don't travel with the files).
   - Settings, Branches: `master` protected, the `checks` and `package` jobs required.
   - Settings, Actions, General: workflow permissions read-only by default; pull requests from
     forks need approval to run.
5. Run the Release workflow there and publish its draft.

A repository's name is case-blind on GitHub: the public one can't be `rsstube` while the iOS
app's repository is `rssTube`.

## If something personal is found after publishing

Rotate anything that is a key at once. Taking it out of history needs a rewrite and a force
push, and copies may already exist: treat it as published. The fix that matters is the guard
that should have caught it: add the word or the pattern, and a test for it.
