# ADR 0029: Bind a shell-enabled helper to a scoped daemon connection

## Status

The daemon's bound connection, stdio relay, and `mcp --helper` launcher
mode are implemented. Two shell-enabled workers passed the isolation
rehearsal in Docker containers. Native sandbox and restricted account
configurations still need verification.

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

The [Docker rehearsal](../../scripts/helper-isolation-test.py) launches two
shell-enabled workers in separate containers. Each gets its own MCP stdio
pipes. The containers run as an unprivileged user with private PID namespaces,
no host bind mounts or network access, and read-only filesystems. The test
checks that the workers cannot reach the host daemon socket, key files, or
MCP processes and that each can publish only as its own identity in its group.
It revokes one helper during a pending read and checks that the other helper
and the already connected primary MCP session still work. This passed on
macOS arm64 with Docker Desktop 4.101.0 and Linux engine 29.10.1.

Run from the repository root with Python 3 and a local Docker engine over
a Unix socket. The Docker engine must have the Python image cached.

```sh
cargo build -p airc-cli
docker pull python:3.13-alpine3.23
python3 scripts/helper-isolation-test.py
```

Repeat the boundary checks with native sandbox or restricted account
configurations on each supported host.
[Current local access boundary](../trust.md#local-daemon-access) · [Roadmap](../roadmap.md#helper-process-isolation)
