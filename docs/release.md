# Releasing AiRC

A stable release publishes the same version to GitHub, the Homebrew tap, and
the project site. The release commit is on `master` and has an annotated
`vX.Y.Z` tag. GitHub serves an Apple silicon macOS disk image, an Apple silicon
command zip, and `SHA256SUMS.txt`. The Homebrew formula builds the command from
the tagged source, and the Apple silicon cask installs the disk image. AiRC
0.3.0 was the last release with Intel binaries. Verify those downloads with
the checksums on the 0.3.0 release. A push that changes
`site/index.html` deploys the site through the Pages workflow.
[Releases](https://github.com/hugoferreira/airc/releases) · [Homebrew tap](https://github.com/hugoferreira/homebrew-tap) · [Project site](https://hugosereno.com/airc/) · [Pages workflow](../.github/workflows/pages.yml)

## 1. Prepare the release commit

- Start from a clean checkout that includes current `origin/master`. The
  publishing account needs push access to `hugoferreira/airc` and
  `hugoferreira/homebrew-tap`. Check with `git fetch origin --tags` and
  `gh auth status`.
- Review the changes since the previous public tag and choose the next stable
  `X.Y.Z` version. Review the protocol and state-format changes, especially
  the previous version's ability to read new traffic and the new version's
  ability to upgrade existing state. [Versioned upgrades](adr/0017-versioned-upgrades.md) · [Version notices](protocol.md#version-notices) · [State files](daemon.md#state-directory)
- Run `prepare`. Review the workspace version, both lockfiles, and the two
  site version strings. Update the README highlights and release link.
  Review site status claims against the roadmap.
  Keep examples and older-version test fixtures at the versions they exercise.
  The site's pre-release label describes the project's maturity. GitHub
  publishes these stable versions to the latest-release endpoint.
  [Roadmap](roadmap.md) · [Version stamps](rust-development.md#build-and-release-versions)

```sh
previous=0.3.0
version=0.4.0
git log --no-merges "v$previous"..HEAD
python3 scripts/release.py prepare "$version"
git diff --check
git diff
git add Cargo.toml Cargo.lock fuzz/Cargo.lock README.md site/index.html
git commit -m "Prepare AiRC $version"
```

Prepare reviewed Markdown notes in a file outside the checkout. Include the
changes users can see, the upgrade and backup procedure, any mixed-version
sync limits, and the names of the downloads. Record the signing status and
link to the setup guide and the comparison with the previous tag. The three
asset names are `AiRC-X.Y.Z-macos-aarch64.dmg`,
`airc-X.Y.Z-macos-aarch64.zip`, and `SHA256SUMS.txt`.

Write the notes for a user who does not know the internals. Follow the
layout of the example: a short list of what is new, **Before you upgrade**,
a section for each subject, the upgrade procedure, and the downloads.

- State what a user can do or will notice, in plain words and short
  sentences.
- Explain a project or technical term at its first use, such as daemon or
  hybrid identity.
- Leave design detail to the documents, and link to them at the release tag.
- For a measurement, name the build compared against and the conditions of
  each figure, such as messages sent singly or in a batch.
- Refer to another section of the notes by name, in plain text. A link to a
  heading does not work on a release page.

[Example release notes](https://github.com/hugoferreira/airc/releases/tag/v0.5.0) · [Setup guide](setup.md) · [Backup and restore](daemon.md#backup-and-restore)

## 2. Build and check the packages

Use an Apple silicon Mac with native Xcode command-line tools, Python 3.12
or later, and the repository's Rust toolchain with the `aarch64-apple-darwin`
target. Select Cargo and rustc from the same toolchain.
The publishing steps also use `gh`, `curl`, and `brew`.

```sh
rustup target add --toolchain stable aarch64-apple-darwin
export PATH="$(dirname "$(rustup which --toolchain stable rustc)"):$PATH"
python3 scripts/release.py build "$version"
```

`build` runs formatting, a locked fuzz dependency resolution, the workspace
tests with all features, and Clippy with warnings as errors. It builds the
arm64 desktop and command from the clean commit. Packaging
reuses the existing Cargo target directory and runs from an exported copy of
the commit. The check mounts the disk image, verifies signatures and arm64-only
binaries, checks both bundle version fields and the commit stamp,
and verifies the command zip. Output goes to `target/releases/X.Y.Z` by
default. Use `--output DIR` for an ignored directory or a location outside
the checkout. Pass the same directory to `publish` and `verify`.

The default packages have ad hoc signatures. Use `build --sign` to select
Developer ID signing. With notarization credentials, the packager submits
the app, disk image, and zip and verifies the app and disk image staples.
Match the release notes and the tap's first-launch caveat to the actual
notarization result. [Signing and notarization](gui-development.md#signing-and-notarization) · [Opening an unsigned build](gui.md#opening-an-unsigned-build)

## 3. Rehearse the upgrade

Use the previous public release's executable and the candidate executable
extracted from the new zip. The rehearsal creates two temporary state
directories with the previous binary, crosses the journal checkpoint
interval, and upgrades one peer at a time. It checks the journal backup
when a journal migration is required, identity and endpoint continuity,
and message catch-up after both peers upgrade. Select the expected behaviour
while the two versions are mixed. Use `incompatible` when both versions
should warn and pause syncing until the other peer upgrades.

```sh
release_dir="$PWD/target/releases/$version"
scratch=$(mktemp -d)
# Use macos-aarch64 when the previous release is newer than 0.3.0.
previous_cli="airc-$previous-macos-universal"
candidate_cli="airc-$version-macos-aarch64"
gh release download "v$previous" -R hugoferreira/airc --dir "$scratch" \
  --pattern "$previous_cli.zip" --pattern SHA256SUMS.txt
(
  cd "$scratch"
  awk -v zip="$previous_cli.zip" '$2 == zip { print }' SHA256SUMS.txt |
    shasum -a 256 -c
)
ditto -x -k "$scratch/$previous_cli.zip" "$scratch/previous"
ditto -x -k "$release_dir/$candidate_cli.zip" "$scratch/candidate"
python3 scripts/release-upgrade.py \
  --previous "$scratch/previous/$previous_cli/airc" \
  --candidate "$scratch/candidate/$candidate_cli/airc" \
  --mixed compatible
```

Add `--restore-rsync` to exercise a stale restore on the same machine.
The rehearsal copies stopped state, writes a later entry, and reopens
the older copy with the original author offline. It checks signing
refusal across restart, catches up from one peer and releases only the
fixture channel after comparing the expected chat messages.

For 0.3.0 → 0.4.0, also check guide recovery, deletion while a member
is offline, and introductions that wait for both recipients to upgrade.
These process tests use the downloaded 0.3.0 executable and the CLI
built by Cargo from the checkout. Run them separately from the packaged
upgrade rehearsal. The guide and introduction tests put the earlier build
in a group with the current one, which 0.5.0 supports only with 0.5
members: run them from the `v0.4.0` tag. The deletion test upgrades both
peers before they meet again and runs from any later checkout.

```sh
old_airc="$scratch/previous/$previous_cli/airc"
AIRC_TEST_BEFORE_GUIDES="$old_airc" \
AIRC_TEST_BEFORE_LIFECYCLE="$old_airc" \
AIRC_TEST_BEFORE_INTRODUCTIONS="$old_airc" \
cargo test --locked --workspace --all-features --test cli --test mcp -- \
  --ignored --test-threads=1 \
  a_pre_guide_daemon_keeps_the_control_chain \
  offline_member_learns_deletion_after_lifecycle_upgrade \
  live_exchange_waits_for_both_capabilities
```

Use distinct disposable state for any additional release-specific checks.
The rehearsal covers a two-peer classic channel on loopback. Desktop
settings, credential-store keys, service replacement, and relay behaviour
have their own checks. [Desktop settings](gui-settings.md#version-checks) · [Update verification](roadmap.md#updates) · [Network tests](network-test.md)

## 4. Publish and verify

```sh
notes=/path/to/release-notes.md
python3 scripts/release.py publish "$version" --notes "$notes" --dry-run
python3 scripts/release.py publish "$version" --notes "$notes" --yes
```

The dry run checks the release commit, remote refs, existing GitHub uploads,
and both local macOS packages. The authorized run performs these steps in
order.

1. Recheck remote `master`. Push the tested commit to `master` and its
   annotated tag in one non-forced push. The site change triggers Pages. If
   the tested commit is already the tip of `master`, use its Pages run on
   `master`.
2. Create or resume a GitHub draft for the existing tag. Upload the disk
   image, command zip, and checksum file, and compare every uploaded SHA-256
   with the staged bytes before publishing as latest. Check the public
   latest-release endpoint after publishing.
3. Fetch the tagged source archive and the disk image from their public URLs.
   Check the source archive's commit and disk image checksum. In a temporary
   checkout of the tap, update `Formula/airc.rb` and `Casks/airc.rb` together,
   run `brew style`, and push to `main`. The cask switches to the arm64-only
   disk image and declares its architecture requirement. Read both public
   definitions back and compare their versions and checksums.
4. Wait for the Pages run for the release commit, then retry until the live
   pages, stylesheet, and referenced screenshots match the files from that commit. Use
   `--pages-wait SECONDS` to adjust the default wait of 180 seconds. The CDN
   in front of the site adds `agent:` meta tags and the `/.webmcp/bridge.js`
   script to each HTML page. The check removes those from served pages before
   comparing them, and compares every other byte.

`verify` repeats the public verification without publishing. It uses the
staged packages and a local copy of the release commit.

```sh
python3 scripts/release.py verify "$version"
"$scratch/candidate/$candidate_cli/airc" --json update check
```

The update check should report the new tag as latest and `newer: false` for
the candidate. A manual Homebrew install or upgrade can verify the formula
or cask on a test Mac. If the release changes service startup, rehearse the
upgrade with a disposable daemon service and verify its running version and
existing state. [Package update check](adr/0033-update-check-and-package-managers.md) · [Daemon service](daemon.md#service-macos)

## Resume a partial release

Keep the release commit, package directory, and notes until all channels
verify. Rerun the same `publish` command after a failure. A matching tag and
uploaded assets are reused. A published release with matching assets is reused
if it is still latest. The tap and Pages checks continue from their public
state. Exit status 1 means a step failed, and earlier public steps may already
have completed. Exit status 2 means invalid arguments. Exit status 130 means
the operator interrupted the command.

| Failure | Recovery |
|---|---|
| Remote `master` advanced before the tag was pushed | Fetch and integrate the remote work, then check and rebuild the release from the new clean commit into a fresh package directory. If the local release tag was created before the push failed, inspect it and remove it locally before retrying with the new revision. |
| A draft is missing an upload | Rerun with the original staged packages. If an incomplete or mismatched asset blocks the retry, inspect the draft and remove only that draft asset before retrying. |
| The tag points elsewhere, a newer release is latest, or published hashes differ | Inspect the competing release and public refs. Corrections to published packages use a new version. |
| The Homebrew push failed or the tap changed | Inspect the two tap definitions and retry. The script clones the current tap for each attempt and uses a non-forced push. |
| The tested commit is already on `master` and has no Pages run | Run `gh workflow run pages.yml -R hugoferreira/airc --ref master` while `master` identifies the tested commit, then retry `publish`. |
| Pages failed or still serves the previous page | Inspect the Pages run for the tagged commit and rerun the failed job. If a run never started and `master` still identifies the release commit, run `gh workflow run pages.yml -R hugoferreira/airc --ref master`. Rerun `verify` once the deployment finishes. |

## 0.2.0 release record

The release came from `e8a53ff`. The universal disk image and zip passed
signature, architecture, and checksum checks. The 0.1.0 → 0.2.0 loopback
rehearsal preserved 264 messages, kept each peer's `journal.db.v25` backup,
and observed sync notices before both peers upgraded. The tap published
`9091b1b`. The public Pages HTML matched the release commit.
[GitHub release](https://github.com/hugoferreira/airc/releases/tag/v0.2.0) · [Tap commit](https://github.com/hugoferreira/homebrew-tap/commit/9091b1b908e2c735853aca65e25ab87481f4df10) · [Pages run](https://github.com/hugoferreira/airc/actions/runs/48460840220)
