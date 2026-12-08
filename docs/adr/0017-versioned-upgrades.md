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

## Consequences

Journal 24 migrates SQLite versions 17–23 and adds first-policy approval
locks in replica checkpoint version 7. Readers preserve the migration
pins and vote locks in version 6. Older pre-release journals predate the
supported migration baseline and are refused.
Keys upgrade to version 2, state to 3, and desktop settings through 6.
Sub-identity, profile, and daemon settings files still use their initial
formats. Envelope 18 adds [in-place demotion](0030-in-place-role-demotion.md).
Other entries use envelope 17. Readers keep support for version 15 history
and version 16 forwards. The sync notice reaches builds that understand it.
Older peers need the release channel to learn to upgrade.

## Verification

A sync 7/8 process rehearsal verified warnings in both directions,
preserved journal 19 checkpoints and tails after restart, and caught up
after both peers upgraded. Migration tests cover keys, saved state, and
desktop settings, and check refusal of newer formats.
[Version notices and rehearsal command](../protocol.md#version-notices) · [Daemon migrations](../daemon.md#state-directory) · [Desktop migrations](../gui.md#versions-of-guiyaml)
