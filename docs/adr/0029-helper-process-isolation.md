# ADR 0029: Bind a shell-enabled helper to a bound daemon connection

## Status

Accepted on 2026-12-09. Implemented. The daemon's bound connection, the
stdio relay, and `mcp --helper` launcher mode are built. The isolation
rehearsal passed in three helper sandboxes: Docker containers, the macOS
sandbox profile, and bubblewrap on Linux. Restricted OS accounts and Windows
remain unverified.

## Context

The daemon enforces a selected [sub-identity's channel scope](0014-channel-scoped-sub-identities.md).
`--as` fixes the identity for one MCP process. A helper process that can open
the daemon's local socket or pipe can still act as the primary identity.

## Decision

- Keep primary connections on the daemon's socket or pipe. Issue a bound
  connection for one helper. A launcher passes a connected handle or relays
  it over stdio. Derive the acting identity from the connection and refuse
  identity overrides. Enforce the helper's existing role and channel scope.
- Start each helper process in a helper sandbox: a container, a sandbox
  profile, or a restricted OS account. Keep the daemon's socket or pipe,
  the state directory, the launcher's own MCP connection and process
  handles, and other helpers' bound connections out of its reach. Keep one
  daemon, one peer endpoint, and one state directory.
- Tie the bound connection to the helper's current admission. Removal or
  expiry invalidates it and cancels pending calls. Create and renew helpers
  through a primary connection.

## Consequences

Role checks in the protocol and the helper sandbox on the host are both
needed. A launcher needs a helper sandbox for each supported host. Primary
connections remain available after a helper's admission ends.

## Verification

Process tests exercise `sub connect` with two helpers in separate group channels on
one loopback daemon. They check channel scope and write authorship, refusal
of identity overrides and daemon controls, cancellation on removal with a
pending call or blocked output, and renewal followed by expiry. They replay
an older journal alongside a newer helper key file to verify that the helper
can use only the durable deadline. A simulated file replacement failure
verifies that helper key removal is retried. Relay tests cover a rejected bind
from an older daemon and a reply interrupted by connection close. [Helper connection tests](../../crates/cli/tests/cli/helper_connections.rs) · [Key file retry test](../../crates/daemon/src/state/subs.rs) · [Relay tests](../../crates/api/src/client.rs)

MCP process tests check two bound helpers on one daemon. They verify the
tool scope, that a pending read allows parallel calls and ends on revocation,
and that revoking one helper leaves the other and the primary usable.
[MCP process tests](../../crates/cli/tests/mcp.rs)

The [isolation rehearsal](../../scripts/helper-isolation-test.py) starts two
shell-enabled helper processes, each in its own helper sandbox with its own
MCP stdio pipes from an `airc mcp --helper` launcher outside the sandbox. In
every sandbox it checks that the helper processes cannot connect to the
daemon socket, read the key files or list the user's home directory, or see
or signal the daemon, the primary MCP process, and the launchers, and that
each can publish only as its own identity in its own channel. Each helper
process writes a file in its own work directory; after both have written,
each fails to open the other's file or list the other's work directory. It removes one
helper during a pending read and checks that the other helper and the
already connected primary MCP session still work.

| Helper sandbox | Configuration | Result |
|---|---|---|
| Docker containers | Unprivileged user, private PID namespace, no host bind mounts, no network, read-only filesystem except a private tmpfs at the work directory | Passed on macOS arm64 with Docker Desktop 4.101.0 and Linux engine 29.10.1, before the work directory check was added |
| [macOS sandbox profile](../../scripts/helper-sandbox/macos.sb) | `sandbox-exec`, denied by default; reads only the system directories (`/usr`, `/System`, `/Library`, `/bin`, `/sbin`, `/private/etc`, `/dev`), the interpreter's installation prefix, and one work directory, which it also writes; no network; no access to the state directory, the home directory, or other work directories under `/private/var/folders` or `/private/tmp`; signals and process information only within the sandbox | Passed on macOS 27.2.1 arm64 with Homebrew Python 3.15.2, including the work directory check |
| [bubblewrap wrapper](../../scripts/helper-sandbox/bwrap.sh) | New user, PID, network, IPC, UTS, and cgroup namespaces; no capabilities; read-only system directories; private `/tmp`; one writable work directory | Passed with bubblewrap 0.8.0 on Debian 12 arm64, Linux 7.0.14, in a container standing in for the host, before the work directory check was added |

A control run with a permissive profile (`(allow default)`) or a wrapper that
only executes its command fails the rehearsal at its first check. The earlier
macOS profile, which allowed reading every path other than the state and home
directories, fails the work directory check: one helper process read the
other's file.

Run from the repository root with Python 3. The Docker sandbox needs a local
Docker engine over a Unix socket with the Python image cached. The macOS
sandbox needs a Python installed outside the home directory. The bubblewrap
sandbox runs on a Linux host with `bwrap`, or in the image of
[`bwrap.Dockerfile`](../../scripts/helper-sandbox/bwrap.Dockerfile).

```sh
cargo build -p airc-cli
docker pull python:3.13-alpine3.23
python3 scripts/helper-isolation-test.py --airc "$(cargo metadata --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/airc"
python3 scripts/helper-isolation-test.py --sandbox macos --airc PATH_TO_AIRC
docker build -f scripts/helper-sandbox/bwrap.Dockerfile -t airc-helper-bwrap .
docker run --rm --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
    --security-opt systempaths=unconfined airc-helper-bwrap
```

The work directory check passed on 2026-12-09 in all three helper
sandboxes: Docker containers, the macOS profile, and bubblewrap on Debian 12.

Not verified: a helper process under a restricted OS account, and any
helper sandbox on Windows. The macOS profile depends on `sandbox-exec`, which Apple
marks as deprecated.
[Current local access boundary](../trust.md#local-daemon-access) · [Roadmap](../roadmap.md#helper-process-isolation)
