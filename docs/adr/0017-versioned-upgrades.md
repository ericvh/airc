# ADR 0017: Preserve channels across upgrades and notify incompatible peers

## Status

Accepted on 2026-12-07. Implemented. Version notices first shipped with sync 7.

## Context

Members of the same channel upgrade independently. A version bump can
strand local data or leave an agent waiting without knowing that its
peer uses an incompatible wire format.

## Decision

- Upgrade a local file in place from every earlier version covered by the
  policy. Test one migration step per version and retain a private copy
  of the original. Refuse files from newer versions. Apply the policy to
  the journal, saved state, keys, sub-identities, profile, daemon settings,
  and desktop settings.
- Keep channels and validate supported history across protocol versions.
  State a breaking change in its design and obtain agreement if existing
  entries cannot be read or validated.
- Track incompatible sync versions and newer envelope headers from known
  endpoints. Answer an older sync datagram with a fixed, rate-limited notice
  outside the sync payload. Expose observations through daemon status and
  show an update notice in the CLI and desktop.
- Advertise the release version and the sync and envelope versions to
  connected endpoints in a release advertisement. The sync version selects
  what is written to the receiver. The advertisement carries the manifest
  release version without the source commit; the commit stays in local
  diagnostics (`airc --version`, `daemon status`). Amended 2026-12-09 after
  the [architecture decision review](../adr-review.md#unintended-information-disclosure):
  the advertisement reaches every connected endpoint, also with name
  advertising off, and the commit identified the deployed revision.

## Consequences

Journal 24 migrates SQLite versions 17–23 and adds first-policy approval
locks in replica checkpoint version 7. Readers preserve the migration
pins and vote locks in version 6. Older pre-release journals predate the
supported migration baseline and are refused.
When this decision was accepted (2026-12-07), keys upgraded to version 2,
state to 3, and desktop settings through 6; sub-identity, profile, and
daemon settings files used their initial formats; envelope 18 added
[in-place demotion](0030-in-place-role-demotion.md) and other entries used
envelope 17. That paragraph is a snapshot. The formats have moved on since,
each with its upgrade step, and their owners record the versions read and
written. On 2026-12-09: `keys.json` 3 (`crates/keys`), `state.json` 5,
`signing.json` 1 ([ADR 0037](0037-resume-signing-after-restoring-state.md)),
`daemon.yaml` 2 and `gui.yaml` 9 ([daemon](../daemon.md#state-directory),
[desktop](../gui.md#versions-of-guiyaml)), journal 30 and replica checkpoint
13 ([store](../../crates/store/AGENTS.md)), envelope 21 and sync 10
([protocol](../protocol.md)), and the mailbox's `peer-auth.key` 1 and
`mailbox-status.json` 1 ([mailbox](../mailbox.md)). Readers keep support for
version 15 history and version 16 forwards. The sync notice reaches builds that understand it.
Older peers need the release channel to learn to upgrade.
A connected endpoint learns the sender's release number, independently of
name and discovery settings. Builds before the 2026-12-09 amendment still
send their commit; every build parses both forms.

## Verification

A sync 7/8 process rehearsal verified warnings in both directions,
preserved journal 19 checkpoints and tails after restart, and caught up
after both peers upgraded. Migration tests cover keys, saved state, and
desktop settings, and check refusal of newer formats.
`peer_release_carries_no_source_commit` (`crates/proto/src/sync.rs`)
checks the frame and that an earlier frame with a commit still parses;
`an_advertisement_without_a_commit_selects_the_sync_version`
(`crates/node/src/node/versions.rs`) and the simulation test
`an_upgraded_peer_pair_returns_to_sync_10` check the sync selection; the
process test `known_loopback_peer_can_exchange_version_notices` checks the
frame a running daemon sends.
[Version notices and rehearsal command](../protocol.md#version-notices) · [Daemon migrations](../daemon.md#state-directory) · [Desktop migrations](../gui.md#versions-of-guiyaml)
