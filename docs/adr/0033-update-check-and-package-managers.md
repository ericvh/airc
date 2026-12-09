# ADR 0033: Report new releases and leave installation to package managers

## Status

Proposed. The update check, `airc update check`, is implemented. The
desktop client's part (the question, the `gui.yaml` setting, the daily
check, and the notice in the daemon window) is not.

## Context

Releases are published on GitHub as an ad hoc signed disk image and command
zip. They are not notarized. The Homebrew tap installs the disk image as the
cask `airc` and builds the command from source as the formula `airc`.
Homebrew upgrades only when the user runs `brew upgrade`. Nothing tells a
user that a release exists.

An application that installs its own updates needs a signing key held by
the publisher, a signed list of release files, and an atomic swap of the
bundle and the command. HTTPS from GitHub authenticates GitHub, not the
publisher, and a build that installs itself holds every key of every user
who accepts it. Sparkle, the usual macOS updater, is an Objective-C
framework and cannot replace `~/.local/bin/airc`.

A check for updates sends the user's address to GitHub and shows that the
address runs AiRC. The project has no server and collects no usage data.

## Decision

AiRC reports a newer release and names the command that installs it. It
downloads and installs nothing. Package managers and the user install;
[ADR 0032](0032-daemon-follows-installed-program.md) restarts the daemon.

- **Update check.** `airc update check` requests
  `https://github.com/hugoferreira/airc/releases/latest` without following
  the redirect, and reads the release tag from the `Location` header. It
  sends no identifier and makes no other request. It reports the running
  version, the latest version, whether it is newer, and the installation
  method of this copy:
  - the command under Homebrew's `Cellar`: `brew upgrade airc`;
  - with a Homebrew cask record for `airc`, a bundle, or a copy with the
    bytes of the command in the cask's bundle, such as
    `~/.local/bin/airc` that the desktop client installs:
    `brew upgrade --cask airc`;
  - otherwise: the release page.
  It fails with `update_check` when the request or the tag cannot be read.
  The request uses `/usr/bin/curl` on macOS, and elsewhere `curl` from
  `PATH`, failing with `update_check` without one. It adds no HTTP
  dependency.
- **Desktop client.** The desktop client asks once whether to check for
  new releases; the answer is stored in `gui.yaml`, which takes a new
  version and an upgrade step. Checking is off until the user turns it on.
  With checking on, the desktop client runs `airc update check` at most
  once a day and
  shows a newer release in the daemon window with its install command and a
  link to its release notes.
- **MCP.** No tool checks or installs releases.
- **Homebrew cask.** The cask keeps `auto_updates` false, so `brew upgrade`
  replaces the bundle.

Self-installation from a signed release manifest is deferred. If it is
adopted, it keeps the publisher's key offline, embeds the public key in the
command, verifies the manifest before any download, never replaces files a
package manager owns, and never asks for administrator rights.

## Consequences

- Users of the disk image without Homebrew download each release by hand,
  and each download is blocked at first launch until they click Open
  Anyway. Users who never turn checking on are not told about releases.
- The update check trusts GitHub's redirect. A wrong tag can only make
  the desktop client show a wrong notice, because nothing is downloaded.
  The release page it names is built from the tag, which must be a
  version, and not taken from the redirect.
- Review this decision when users outside Homebrew ask for automatic
  installation, when releases gain a Developer ID signature and
  notarization, or when Linux or Windows packages are published.

## Verification

Implemented and tested:

- Unit tests in `crates/api/src/release.rs` of the tag parsing and the
  version comparison, and in `crates/cli/src/commands/update.rs` of the
  installation method for `Cellar`, cask, other paths, and a copy of the
  cask's command in temporary directories, and of the `Location` header
  after a proxy's reply to `CONNECT`.
- Process tests in `crates/cli/tests/cli/update.rs` of `airc update check`
  against a local HTTP server: a redirect to a newer release (text,
  `--plain`, and `--json`), a redirect to the running release, an answer
  without `Location`, a redirect to the release list, and a connection
  closed without an answer. Test builds take the address from `AIRC_TEST_UPDATE_URL`;
  release builds ignore it.

Not run or not implemented:

- The desktop client's part and its `gui.yaml` upgrade test: the desktop
  is not changed yet.
- A manual check of the daemon window notice for a cask install.
- A check on Linux or Windows, where `curl` comes from `PATH`.
