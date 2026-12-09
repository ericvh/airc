# ADR 0032: Restart a service daemon when its program file is replaced

## Status

Accepted on 2026-12-09. Implemented in the daemon, the local API, the
command line, and the desktop client: the program check, the restart of a
service daemon with status 75, `restart_needed` in `daemon status`, and the
desktop client's copy of its bundled command at launch and before a start
or restart, in both cases only when the bundled build is not older than
the installed one. The desktop client shows `restart_needed` in its
[daemon window](../gui.md#daemon-window). The manual checks with Homebrew
and a restart by launchd itself have not been run; see
[Verification](#verification).

## Context

A package manager, the desktop client, or `cargo install` replaces the
`airc` file. A running daemon keeps executing the build it started with
until something restarts it. Its program file, the path it was started
from, then names another build.

- The launchd service names the path that `current_exe()` returned when
  `airc service start` ran. That path is the one the command was invoked
  by, without symbolic links resolved. A test on Darwin 27.2 showed this for
  a program run through a symbolic link on `PATH`. A service started from
  Homebrew's `/opt/homebrew/bin/airc` therefore names the link, which
  `brew upgrade airc` points at the new version.
- A service started by the desktop client names `~/.local/bin/airc`. The
  desktop client replaces that file with its bundled command, by one
  rename, only before it starts or restarts the daemon. A running daemon is left alone.
  [Daemon window](../gui.md#daemon-window)
- launchd starts the daemon again when it exits with a failure status, at
  most once in 10 s. A service daemon cannot prompt: protected keys need a
  passphrase file or the credential store, so a restart needs no user.
  [Running as a service](../daemon.md)
- A new daemon upgrades the journal at its first start and keeps the
  original as `journal.db.vN`. An earlier build refuses the newer journal.
  [ADR 0017](0017-versioned-upgrades.md)
- Every command except `daemon status` and `daemon stop` refuses a daemon
  that speaks another local API version (`api_version`). After an upgrade
  that changes the API, new commands fail until the daemon restarts.

## Decision

The daemon checks its program file and replaces itself through launchd
when a usable newer build is there. The daemon owns the check.
The desktop client's part is to install its bundled command.

- **Program check.** Every 10 s, the daemon reads the device, inode, size,
  and modification time of its program file, following symbolic links. A change starts a candidate. A candidate is accepted when the
  identity is unchanged at the next check and these succeed with the new
  file, run by absolute path:
  - `airc --version`, within 10 s, which names a version not earlier than
    the running one;
  - `airc --state-dir DIR daemon check --json`, within 120 s, which reads
    the state directory without changing it and reports that it reads the
    journal. It may copy and upgrade a long journal, which takes longer
    than `--version`. A check killed at its limit leaves its copy of the
    journal, which the daemon then removes, as each check and each daemon
    start remove copies no running check holds.
  A rejected candidate is logged once with the reason and checked again
  only after the file changes again. A missing file is logged and never
  accepted.
- **Restart under launchd.** The daemon knows it runs as a service from
  its definition: launchd sets `XPC_SERVICE_NAME` to the job's label, and
  the label is the one `airc service` derives from the state directory. With an accepted candidate it stops accepting local API
  connections and reading requests on open ones, lets the requests it
  read finish for at most 10 s, ends a connection whose next request
  arrives meanwhile without an answer and without its effect, so that the
  client can retry it on the new daemon, ends
  pending waits as `daemon stop` does, and exits with status 75
  (`EX_TEMPFAIL`). launchd starts the new file. The log names the old and
  new versions.
- **Foreground daemons.** A daemon started with `airc daemon run` outside
  the service does not exit. `daemon status` reports `restart_needed` with
  the new version, and the log records it once.
- **Desktop client.** At launch, the desktop client copies its bundled
  command to `~/.local/bin/airc` when the service names that path and the
  file differs, by one rename as before a start or restart of the daemon.
  Both copies happen only when the bundled command's `--version` is not
  older than the installed file's, or the installed file reports none, so
  an older application never puts back a build that refuses the upgraded
  journal. The daemon's program check then restarts it. The desktop client reconnects as it does after any daemon
  restart.
- **Invariants.**
  - The daemon never exits for a file that its state directory cannot be
    read with, or that is older than itself. An earlier build would
    refuse the upgraded journal, and launchd would restart it every 10 s.
  - The check runs the new file only with `--version` and `daemon check`.
  - A journal write in progress finishes before exit, as on `daemon stop`.

`daemon status` gains `restart_needed`. The output contract and API schema
change in the same commit.

Alternatives:

- **File system events.** `kqueue` or the `notify` crate would detect the
  change without polling. One `stat` call every 10 s costs less than a new
  dependency.
- **Restart by the desktop client or the package manager.** A restart
  from the desktop client happens only while it runs. A cask or formula hook can
  restart only daemons it knows about.

## Consequences

- Whoever can replace the program file, or redirect the path the daemon
  was started from, runs code as the daemon's account: the program check
  executes the new file with `--version` and `daemon check` before any
  restart, and launchd then starts it. The check establishes compatibility
  with a cooperative build, not where it came from. For each installation
  path that means trusting: Homebrew's formula (`/opt/homebrew/bin/airc`,
  writable by the user who owns the Homebrew prefix), the cask's copy in
  `~/.local/bin/airc` (writable by the user, and replaced by the desktop
  client from its bundle), `cargo install` (`~/.cargo/bin`, writable by the
  user), and a manual install (whoever can write the chosen directory and
  each directory on its path). Installing into a directory other accounts
  can write extends the daemon's trust to them.
- An upgrade by any method takes effect within about 20 s for the service
  of each state directory, including agent daemons run as services.
- Agent daemons in the foreground keep the earlier program until their
  owner restarts them. Their new commands fail with `api_version` when the
  local API changed.
- `airc mcp` processes started before the upgrade keep running the earlier
  program and fail with `api_version` after an API change until their agent
  host starts them again. Accepting adjacent local API versions would
  remove this failure. That is a separate decision.
- A cask upgrade reaches the daemon only when the desktop client next
  starts, because only the desktop client installs `~/.local/bin/airc`.
- A downgrade or a broken file leaves the earlier daemon running, and the
  log says why.
- A service started by invoking a versioned `Cellar` path directly names
  that path. Homebrew deletes it after an upgrade, and the service stops.
  A service started through `/opt/homebrew/bin/airc` is not affected.

## Verification

Implemented and tested:

- Unit tests in `crates/daemon/src/program.rs` of the candidate rules: an
  unchanged identity, a change still being written, a rejected file
  checked again only after it changes, a missing file reported once and
  never validated, an earlier version, and a failed `daemon check`. Unit
  tests in `crates/api/src/release.rs` of the version order.
- Process tests in `crates/cli/tests/cli/program.rs`. A daemon runs from a
  copy of the built binary in a temporary directory; a script that reports
  a higher `--version` and runs the built binary replaces the copy by
  rename. The identity of the program file is read before the keys are
  loaded. With `XPC_SERVICE_NAME` set to the service label (macOS), the
  daemon stops accepting connections, keeps running while the answer to
  an `attachment_get` of a 1 MiB attachment (2 MiB of hexadecimal) is
  unread, exits with status 75 within 2 s of it being read under a 30 s
  limit, and ends a pending `changes` wait without an answer. With the
  answer never read and a 1 s limit, it exits with status 75 at the
  limit. A request that waits is counted from the end of its wait until
  its answer is written. Without it, `daemon status` reports `restart_needed`, the change
  counter advances, the log records it once, and the daemon keeps running.
  A replacement that reports an earlier version is logged once and not
  used. Test builds take the check interval from
  `AIRC_TEST_PROGRAM_CHECK_MS` and the limit for requests in progress from
  `AIRC_TEST_PROGRAM_DRAIN_MS`; release builds ignore both.
- An asynchronous unit test of the check with shell scripts as program
  files: a file replaced while its `--version` runs is not accepted, its
  replacement is validated and accepted, and a return to the starting
  build clears `restart_needed`.
- Desktop: unit tests in `crates/gui/src/service/command.rs` of the
  install decision (the service's program is the installed path, the
  bytes differ, and the bundled version is not older; an older bundled
  build is refused), of concurrent installs leaving one whole file, of an
  older install decided before a newer one not replacing it under the
  install lock, of partial files of an interrupted install being removed,
  and of the time limit on `--version`. A unit test in
  `crates/daemon/src/program.rs` runs a `daemon check` that outlives its
  limit and leaves a journal copy: it is killed and the copy removed. A display-free test in
  `crates/gui/src/app/tests/revisions.rs` shows a `restart_needed` value
  set in the test's status in the daemon window.

Not run:

- The manual checks on macOS: `brew upgrade airc` with a service started
  from `/opt/homebrew/bin/airc`, and `brew upgrade --cask airc` followed by
  starting the desktop client, each restarting the service into the new
  version with protected keys in the credential store.
- A restart by launchd itself: the process test sets `XPC_SERVICE_NAME`
  and observes exit status 75; it does not load a launchd job.
- The launch copy from `AiRC.app` against a real service: tests run no
  command, so neither `airc service info` nor `--version` of a real build
  is called from the desktop tests, and no foreground daemon reports
  `restart_needed` to the desktop.
