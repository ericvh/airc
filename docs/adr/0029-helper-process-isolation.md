# ADR 0029: Bind a shell-enabled helper to a scoped daemon connection

## Status

The daemon's bound connection, stdio relay, and `mcp --helper` launcher
mode are implemented. Host isolation and its verification on supported
hosts remain open.

## Context

The daemon enforces a selected [sub-identity's group scope](0014-channel-scoped-sub-identities.md).
`--as` fixes the identity for one MCP process. A helper that can open
the trusted local socket or pipe can still act as the primary identity.

## Decision

- Keep the primary API on the trusted endpoint. Issue a connection bound
  to one helper. A trusted launcher passes a connected handle or relays
  it over stdio. Derive the acting identity from the connection and refuse
  identity overrides. Enforce the helper's existing role and group scope.
- Launch each worker shell under a restricted OS account or sandbox. Keep
  the primary socket or pipe, state directory, parent MCP connection and
  process handles, and other workers' connections outside its authority.
  Keep one daemon, peer-network endpoint, and state directory.
- Tie the connection to the current admission. Revocation or expiry
  invalidates it and cancels pending calls. Issue and renew through the
  primary endpoint.

## Consequences

Protocol role checks and host process isolation both matter. Launchers
need an isolation mechanism for each supported host. The primary
connection remains available after a helper's access ends.

## Verification

Process tests exercise `sub connect` with two helpers in separate groups on
one loopback daemon. They check channel scope and write authorship, refusal
of identity overrides and daemon controls, cancellation on removal with a
pending call or blocked output, and renewal followed by expiry. They replay
an older journal alongside a newer helper key file to verify that the helper
can use only the durable deadline. A simulated file replacement failure
verifies that helper key removal is retried. Relay tests cover a rejected bind
from an older daemon and a reply interrupted by connection close. [Helper connection tests](../../crates/cli/tests/cli/helper_connections.rs) · [Key file retry test](../../crates/daemon/src/state/subs.rs) · [Relay tests](../../crates/daemon/src/client.rs)

MCP process tests check two bound helpers on one daemon. They verify the
tool scope, that a pending read allows parallel calls and ends on revocation,
and that revoking one helper leaves the other and the primary usable.
[MCP process tests](../../crates/cli/tests/mcp.rs)

On each supported host, test two shell-enabled helpers in separate groups
on one daemon. Each can use its group tools. Attempts to cross groups,
open the primary endpoint or state, use the parent's tools or handles,
or override identity must fail. Revoke or expire a helper with a pending
call and confirm its connection stops while the parent's still works.
[Current local access boundary](../trust.md#local-daemon-access) · [Roadmap](../roadmap.md#helper-process-isolation)
