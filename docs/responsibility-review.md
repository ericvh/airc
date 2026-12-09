# Responsibility review

Review of 2026-12-08. The module bodies of every crate were read for code
whose responsibility does not match its crate or module, and for code
written more than once. The findings below are as the review recorded
them; what was implemented on 2026-12-09, what was decided instead, and
what remains is in [Implementation](#implementation).

**Verified** marks a finding checked against the source a second time;
**Reported** marks one from the review alone. Line numbers refer to commit
`e7b46c1`. The module boundaries in force are in
[ADR 0016](adr/0016-module-boundaries.md). Changes to wire bytes and local
formats follow [ADR 0017](adr/0017-versioned-upgrades.md).

The [library and performance review](library-review.md) of the same day
changed several of the files cited here. Each overlap, and whether it
confirms, changes, or withdraws a finding below, is in
[Overlap with the library review](#overlap-with-the-library-review); the
rows below already reflect it. Defects here are numbered R1 to R5, apart
from the library review's D1 to D4.

2026-12-09, after the review: the `hybrid-preview` feature no longer exists
(suite `0x0003` is in the default registry), and `airc-net` depends on
`airc-crypto` and `airc-proto` with its `iroh` feature, for peer
authentication. Current crate boundaries are in
[architecture.md](architecture.md#crates).

## Implementation

Implemented on 2026-12-09, after the library review was committed. The
workspace build, `cargo test --workspace`, and `cargo clippy --workspace
--all-targets --all-features` pass on the result.

### Defects

| # | Outcome |
|---|---|
| R1 | Fixed. `airc_runtime::driver::Outbox` holds datagrams beyond the limit in order; the mailbox keeps 64 sends in flight, the daemon starts every send. Test `datagrams_over_the_limit_wait_and_are_sent_in_order` |
| R2 | Fixed. `driver::record` is the one recording step of the daemon and the mailbox: a retention change or compaction request writes a full checkpoint. The mailbox closes its endpoint at shutdown. Kept as they were: the mailbox stops on a journal error (as the daemon does, through `?`), and calls `expire_version_observations` instead of `node.tick()`, having no identities |
| R3 | Fixed. `airc_api::text::acts` is the one character set; the CLI's text and plain output and the desktop use it. The CLI now also replaces U+00AD, U+200B, U+2060–U+206F, and U+FEFF |
| R4 | Fixed. `airc_api::client::check_version`; the CLI checks once per invocation (not for `daemon status` and `daemon stop`), the MCP server once before its first forwarded call, the desktop through the same function. New error code `api_version` |
| R5 | Withdrawn. The daemon accepts `ack` with `wait_ms` by design: `docs/daemon.md` shows `message read --wait 30 --ack`, and the test `a_disconnected_helper_cannot_acknowledge_messages_that_arrive_later` shows that a closed connection cancels the wait without acknowledging. The MCP refusal guards hosts that abandon a tool call without closing the server's connection |

### Crates

| Crate | Outcome |
|---|---|
| `airc-state` (new) | Takes the place of prerequisite 7 of `airc-api` and more: paths, `replace`, locks, upgrade backups, settings files (engine in `settings.rs`, the daemon schema in `settings/daemon.rs`), and the file helpers formerly in `airc_store::files`. `Error` boxes the store's and the credential store's errors, so the crate links neither. The relocation check probes the socket on Unix and the daemon lock elsewhere instead of calling `local`. `airc-store` depends on it, and through it on `airc-crypto` and `airc-net` (without iroh) |
| `airc-api` (new) | `api`, `client`, `local`, `discovery`, `text`, plus `presentation` (`describe`, from the daemon), `attachment` (one bounded reader and request builder), `limits` (re-exports), the `Response` encoding (`From<Result>`, `into_result`), and `ActivityCursor::token`/`parse`. The `ActivityKind` mirror is replaced by a function in the daemon. The daemon maps node errors with `node_error` (the orphan rule forbids the former `From`) |
| `airc-keys` (new) | The key file; owns `argon2` and `keyring` |
| `airc-runtime` (new) | Journal, driver, shutdown signal, and the test fixtures (feature `test-utils`). The mailbox depends on it and not on the daemon. `server/waiting.rs` stays in the daemon: it is capped by the daemon's `MAX_WAIT` and serves only local API waits |

The MCP server and the desktop link no iroh, SQLite, credential store,
node, store, or daemon (`cargo tree -e normal`); the desktop uses the daemon
only in tests.

### Moves into existing crates

| Area | Outcome |
|---|---|
| `airc-net` | Done. `Config`, `Contact`, `Limits`, `PeerAddr`, `Relays` at the crate root without a feature; `sim` behind feature `sim`; `iroh.rs` split into `pacing`, `admission`, `addresses`, `lookup`; `discovery.rs` is peer sharing only. Not done, decided: `PeerAddr::validate` stays with iroh (relay URLs parse through iroh's `RelayUrl`), so address and transport errors stay one enum |
| `airc-proto` | Done: `MAX_SUBCHANNEL_DEPTH`, `MAX_SUBCHANNEL_PATTERNS`; `roster_id` and `attachment_digest` with byte-identical output pinned by `tests/commitments.rs`; `normalize_reaction_emoji`; `Card::check` and `Status::check`, used by the daemon. Not done, decided: `PeerId`, `Datagram`, `MAX_DATAGRAM_BYTES` stay in `airc-net`, which the node links without iroh. The datagram bound is tied to `MAX_ENVELOPE_BYTES` by a compile-time assertion in `node/sync.rs` |
| `airc-node` | Done: `ActivityPreview` (the daemon writes the English text, unchanged), one `ReactionFold`, `Attachment` below both layers and `error.rs`, `checkpoint_version_*` behind `test-utils`, `node/stored.rs` and `node/identities.rs` (`node.rs` from 1,119 to 726 lines), `acl/ancestry.rs` and `resolve_pass` per operation kind, key requests and KEM confirmation in `channel/epochs.rs`, `Node::search_before`. Partial: quorum participation planning is one `Participation` struct inside `Evaluation`; moving it to `node/quorum.rs` would expose the evaluation's rules and transcript |
| `airc-daemon` | Done: card and status checks through proto (codes unchanged; several messages now name the field and the size found); `owner_contacts.rs` outside `server` with one `offline_authority` constructor; `state::finish_upgrades`; one request classification (`classify`); `server/background.rs` (`tend_successions`, `admit`, `rejoin`; `migrate` stays, being the `channel_migrate` handler); one function per operation in the three longest handlers; `Error::code`, `check()` and `airc_state::Error::code` used by the CLI; `settings::RelayFlags` and `Daemon::apply_relay_flags` for `daemon run` and `mailbox run`. New: a relay entry that is not an http or https URL with a host is reported on standard error (`Daemon::unusual_relays`); the first version refused it, which would have stopped a daemon an earlier build started with |
| API additions | `card_get` (MCP `card`) and `vote_list` (MCP `votes`); `card show` and `vote list` use them. `service info` reports `run_options` and `network`. A malformed identity in `card show` is now `invalid_argument`. Then not done: the request about one participant (done later as `participant_get`, below); proposed shape `person_get {identity}` returning card, status, owner, kind, issuer, expiry, channels with membership, sub-identities, and the direct channel |
| `airc-crypto` | Done: `SeededEntropy` behind `test-utils`; `types/prepared.rs`, `types/digest_bytes.rs`. Withdrawn: the hex finding. `airc_api::text::hex` already wraps the `hex` crate, and the crypto and net `Debug` writers stay per the library review |
| `airc-store` | Done: `verifiable_copy` uses `quick_check`; `read_only` inlined |
| `airc-cli` | Done: limits from `airc_api::limits`, the shared attachment reader. Not done, decided: `SuiteArg` and `KindArg` stay; API enums would not remove the CLI's dependence on `airc-crypto` (skill digest) or `airc-proto` (`BUILD_VERSION`, `AvatarFormat`). `skills/` stays the CLI's: it is already its own module, and the CLI performs the installation |
| `airc-gui` | Done: `finder.rs` (was `discovery.rs`), `mention.rs`, `imaging.rs`, `panels/sidebar.rs`, `person/model.rs` (now `participant/model.rs`), `profile/form.rs`, `timeline/chronology.rs`, `app/writes.rs`, `app/compose.rs`, `message/layout.rs`; one language name; tables read `egui::Align` from `markdown.rs`; `LineNumbers::for_file` |

### Desktop adoption

Done on 2026-12-09, after the commit of the split:

- Card lookups use `card_get` (`daemon/lists.rs` `card`, falling back to
  `card_list` for a daemon of the same API version without the
  operation).
- Staged images are read with `airc_api::attachment::read` and sent with
  `Attachment::request`; limits come from `airc_api::limits`.
- The network form checks relay URLs with `settings::is_relay_url`; the
  options of a service definition apply through
  `Daemon::apply_relay_flags`. The window reads `program` and
  `run_options` from `airc service info`, which now also reports
  `program`, and no longer reads the definition file; `airc-gui` dropped
  its `plist` dependency.
- Not adopted: `vote_list`, because the leases panel shows every quorum,
  votes and leases alike; `airc_api::presentation`, which the desktop has
  no use for; `airc_state::Error::code`, likewise. The desktop's parser
  gave `--no-relay` precedence over `--relay-only` for direct paths and the
  daemon the reverse; the command grammar refuses the two together, so no
  definition held both.

### Remaining items

Done on 2026-12-09:

- **Client layer.** `airc_api::endpoint` (local or pinned endpoint with
  identity and API-version checks, connect with timeout, reconnecting
  `Connection`), `airc_api::lists` (typed list calls), and `airc_api::ssh`
  (forwarding, remote discovery). The discovery script is built from
  `airc_state::{DIRECTORY, SOCKET, UNIX_BASES}` and
  `airc_api::discovery::{DIRECTORY, PREFIX}`; a test checks that it names
  exactly those. The desktop keeps its worker threads, watches, and
  textures. The CLI and the MCP server have no SSH option yet; the library
  allows one.
- **Formatting.** `airc_api::text::short` for both clients (the CLI's
  13-character form agreed on every identity it shortens), `now_ms`,
  `span`, and `ago`, and `PREFIXES` with `is_token`, which the desktop's
  `identifiers.rs` uses. Not merged, because their output differs: the
  head-and-tail forms in `profile.rs` and `message/details.rs` and the
  grouped form in `service/connections.rs`. `owner:`, `quorum:`, and
  `quorum-proposal:` tokens are now set in monospace; `peer-id:`, which
  nothing writes, no longer is.
- **Kinds.** `MessageKind`, `ChannelKind` (also `Addressed.channel_kind`),
  and `QuorumKind`, serialized as the same strings, each with an `Unknown`
  fallback for a kind a newer daemon adds; the CLI prints `[unknown]`.
  Left as strings: the human-or-agent fields (`Member.kind`, `author_kind`,
  `participant_kind`, `declared_kind`, `Status.kind`), because `api::Kind`
  is also a request parameter and has no fallback.
- **`participant_get`.** First named `person_get`, renamed because a
  participant is a human or an agent ([vocabulary](vocabulary.md)).
  `Request::ParticipantGet {identity}` returns `Participant`, with
  `ParticipantLink {identity, name, shared}` for owner and issuer. One
  assembly, `airc_api::participant::assemble`, serves the daemon and the
  client fallback (`participant::read` for a daemon without the
  operation). CLI `airc participant show`, MCP tool `participant`
  (read-only, peer text). The desktop makes one request instead of three
  per shared channel; its module is `participant` (was `person`). An
  identity no shared channel names gives an empty `Participant`.
- **Emoji.** Test `every_emoji_offered_for_reactions_and_statuses_is_a_reaction_emoji`:
  every emoji the picker offers up to Unicode 17.0, skin tones included,
  passes `proto::is_reaction_emoji`; none failed.

Not verified: the Windows cross-build. The targets are installed, but the
active toolchain has no standard library for them.

## Summary

- Five defects: the mailbox drops datagrams, the CLI escapes fewer
  characters of peer text than the desktop, only the desktop checks the
  API version, the `ack` with `wait_ms` rule holds only in MCP, and the
  mailbox's node loop differs from the daemon's.
- `airc-daemon` is two things: the daemon, and the client contract every
  frontend links. Three crates would separate it: `airc-api`,
  `airc-keys`, and `airc-runtime`.
- Transport-independent types in `airc_net::iroh` force every user to
  link iroh.
- Protocol rules and wire commitments are computed in `airc-node`;
  presentation text is built in `airc-node` and `airc-daemon`.
- Code repeated across clients: peer-text escaping, identity shortening,
  relay flag handling, attachment reading, launchd parsing, mention
  matching, hex encoding.
- `airc-gui` mixes logic without a UI into drawing modules.
- The library review adds one prerequisite (`airc_store::files`, used by
  modules that move to `airc-api`), withdraws two findings (the MCP
  schema and the store version arms), resolves one candidate (the address
  scanner in `markdown.rs`), narrows three (hex encoding, the launchd
  definition, the store's repeated checks), and changes the evidence of
  several others. Its open items
  touch the same files, so they land first.

## Defects found during the review

| # | Area | Finding | Evidence | Status | Proposal |
|---|---|---|---|---|---|
| R1 | `airc-mailbox` | The send loop drains the whole outbox, then stops spawning at `MAX_SENDS` (64) sends in flight. Datagrams after the 64th are dropped without a log line | `crates/mailbox/src/lib.rs:181-184` | Verified | Leave undrained datagrams in the outbox, or queue them; then share the loop with the daemon ([`airc-runtime`](#airc-runtime)) |
| R2 | `airc-mailbox` | Compared with the daemon's `Shared::flush`, the mailbox writes no full checkpoint on `take_compaction_request()` or a Retention entry, aborts the process on a journal error where the daemon latches `journal_failed` and drops the outbox, and never calls `transport.close()` on shutdown | `crates/mailbox/src/lib.rs:152-194`; `crates/daemon/src/server.rs:432-493`, `:448-450`, `:770-843` | Reported | Decide each difference; the shared driver removes the drift |
| R3 | `airc-cli`, `airc-gui` | Peer text is escaped with two character sets. The CLI (`acts`) does not replace U+00AD, U+200B, U+2060–U+2065, U+206A–U+206F, or U+FEFF; the desktop (`escape`) replaces all of them | `crates/cli/src/output.rs:66-102`; `crates/gui/src/theme.rs:176-197` | Verified | One escape function in the client library, used by the CLI, the desktop, and any MCP text |
| R4 | `airc-cli`, `airc-mcp` | Only the desktop compares `Status.api_version` with `api::API_VERSION`, in three places. The CLI and the MCP server accept a daemon of another API version | `crates/gui/src/daemon.rs:238`, `:826`; `crates/gui/src/ssh.rs:304` | Verified | Check once in the client library on connection |
| R5 | `airc-mcp`, `airc-cli` | `ack` with a non-zero `wait_ms` is refused only by MCP, because a caller that gives up on the wait never sees the entries the cursor moved past. The CLI accepts the combination, and `message read --follow` sends `ack` with `wait_ms: 30_000` | `crates/mcp/src/lib.rs:266-275`; `crates/cli/src/args/conversation.rs:117`; `crates/cli/src/commands/message.rs:465-472` | Verified | Enforce in the daemon for every client; `--follow` reads, then acknowledges |

## New crates

### `airc-api`

The client contract, extracted from `airc-daemon`.

**Contents.** From `airc-daemon`: `api/*`, `client.rs`, `local.rs`,
`discovery.rs`, `text.rs`, the path layout of `state::Paths`, and a client
error type. Code now repeated in clients:

| Code | Copies |
|---|---|
| Peer-text escape | [R3](#defects-found-during-the-review) |
| API version check | [R4](#defects-found-during-the-review) |
| Identity shortening | `theme::short` (`crates/gui/src/theme.rs:201`), `output::short` (`crates/cli/src/output.rs:112`), inline in `gui/src/profile.rs:585`, `gui/src/message/details.rs:239`, `gui/src/service/connections.rs:661` |
| Activity cursor token | The CLI invents `local:ts:event`, checked with `text::parse_message` (`crates/cli/src/commands/activity.rs:71-101`); the desktop and MCP pass the structure |
| Relative time and `now_ms` | `gui/src/service/peers.rs:407-436`; `cli/src/output.rs:157` |
| `Response` encoding | Written in `daemon/src/server/connection.rs:44-60`, parsed in `daemon/src/client.rs:229-236`, with no shared helper. Since library review D1 both sides share the line framing (`local::Lines`, `AnyDelimiterCodec` with `MAX_REQUEST_LINE` and `MAX_RESPONSE_LINE`); the JSON shape of a reply is still written and read separately |
| Remote daemons over SSH | Desktop only: `crates/gui/src/ssh.rs` (`ssh -NT -L <tmp>/daemon.sock:<remote>`, `:317`) and the pinned endpoint in `crates/gui/src/daemon.rs:206-245`, `timeout` `:811`, `daemon/lists.rs`. No file of the CLI, MCP server, or daemon mentions SSH |

**Effect.** The desktop, the MCP server, and the CLI's client paths stop
linking `airc-node`, `airc-store`, SQLite, iroh, argon2, and keyring. The
CLI and the MCP server gain remote daemons. The SSH discovery script
(`crates/gui/src/ssh.rs:82-97`, verified) hard-codes
`~/Library/Application Support/airc`, `$XDG_STATE_HOME/airc`,
`running-v1/daemon-*`, and `daemon.sock`, copied from
`daemon/src/state/paths.rs:33-109` and `daemon/src/discovery.rs:16-17`; a
rename in the daemon breaks remote discovery silently. Generate the script
from `Paths`.

**Prerequisites.**

1. Split `state::Error` (`daemon/src/state.rs:51-121`, verified). It wraps
   `airc_store::Error` (`:80`), `keyring::Error` (`:89`),
   `airc_crypto::Error`, delegation, relocation, and a settings variant
   that belongs to `settings`. `state/paths.rs:7` returns it.
2. Move `state::upgrade::open_lock`, used by `local.rs:6`, out of
   `state`.
3. Replace the `airc_node::ActivityKind` mirror (`api/activity.rs:24`)
   with a conversion in the daemon. It is the only `api` → `airc-node`
   edge. The other mirrors (`Role`, `HistoryAccess`, `Threshold`,
   `ParticipantKind`, `AvatarFormat`, `PeerRelease`, version constants:
   `api/channels.rs:45,62`, `api/coordination.rs:21`,
   `api/profiles.rs:16,62`, `api/runtime.rs:202-210`) point to
   `airc-proto` and can stay.
4. Move `PeerAddr` and `Relays` out of `airc_net::iroh`
   ([`airc-net`](#airc-net)). `text.rs:8` and `text::Invite` (`:185`) use
   `PeerAddr`; `settings.rs:14` uses `Relays`.
5. Break the cycles `state/profile.rs:27,31` → `api` and
   `state/saved.rs:205-211` → `text`.
6. `state/paths.rs:133` `relocate` calls `local::connect_blocking`.
7. Give `airc_store::files` a home without SQLite. Library review D2 and
   D4 added `owner_only`, `sync_parent`, and `private_file` there, and
   `discovery.rs:45` (moving to `airc-api`) now calls `owner_only`;
   `state.rs:132` and `state/upgrade.rs:65,70` call the other two. The
   module uses only `std`, but `airc-store` links `rusqlite` and `zstd`.
   Two ways: a leaf crate of file helpers that `airc-store`, `airc-api`,
   and `airc-keys` depend on; or a default `log` feature on `airc-store`
   that gates `rusqlite` and `zstd`, with `airc-api` depending on it
   without default features. The leaf crate keeps `airc-store` one
   responsibility; the feature avoids a crate of three functions. Decide
   when `airc-api` is extracted. (Verified in the working tree.)

`local.rs` serves both sides: the client (`client.rs:52,118,183`) and the
server (`server.rs:716`, `server/connection.rs:31,222`,
`identity.rs:129`, `state/migration.rs:30`). Since library review D1 it
also holds the line codec both sides read with (`local::Lines`,
`local.rs:183-210`, used by `client.rs:131-136,192` and
`server/connection.rs:20,35`); `read_helper_line` is removed. The move
therefore adds `tokio-util` to `airc-api`. `MAX_REQUEST_LINE` is derived
from `airc_proto::limits::MAX_BLOB_BYTES` (`:183`), an edge to
`airc-proto` that can stay. On Windows `local.rs` also uses
`airc_crypto::OsEntropy`, `interprocess`, and `widestring` (`:99-112`).
The library review records that its change to the Windows named-pipe
`Drop` in `server/connection.rs` was not compiled for Windows; the move
needs the `x86_64-pc-windows-gnu` check.

### `airc-keys`

The key file: `daemon/src/state/keys.rs` and `state/keys/credentials.rs`,
about 600 lines of code and 300 of tests. Its only crate dependencies are
`state::{Error, Paths, replace, upgrade}` and `text::{hex, unhex}`.

**Effect.** The crate owns `argon2`, `keyring`, `secrecy`, and `zeroize`.
Users outside the daemon: `cli/src/commands/identity.rs:31,33,148-179`,
`cli/src/commands/passphrases.rs:52-78`, `cli/src/commands/daemon.rs:100`,
`cli/tests/common/mod.rs:65`, `gui/src/app/tests/fixture.rs:49`. The
desktop's `Keys::File` (`gui/src/service.rs:35`) is an unrelated type.

**Prerequisites.** The key-file part of `state::Error`. `state::replace`,
which `keys.rs` uses, calls `airc_store::files::sync_parent` since library
review D2 (`state.rs:132`), so `airc-keys` needs the same home for the
file helpers as `airc-api` (prerequisite 7 of [`airc-api`](#airc-api)).
`keys.rs` keeps its own directory sync, because it reports the result as a
`bool` (library review D2).

### `airc-runtime`

Persisting and driving a node: `daemon/src/state/journal.rs`,
`shutdown_signal`, the revision watches of `server/waiting.rs`
(`Watches`, `until`), and one driver that appends to the journal,
checkpoints, compacts, notifies changes, and sends the outbox with a
bound.

The journal is about 255 lines of code and 650 of tests. It persists
`airc_node::Stored` records and `Checkpoint` in `journal.db` through
`airc_store::Log`, with version upgrades and backups (`:85-145`),
owner-evidence replay (`:150`), and checkpoint and compaction policy
(`:188-255`).

The driver is written twice:

| Concern | Mailbox | Daemon |
|---|---|---|
| Location | `mailbox/src/lib.rs:114-194` | `server.rs:770-843`, `Shared::flush` `:432-493` |
| Timer | 2 s sync and 6 s release intervals (`:147-148`) | 500 ms `TICK`, sync every 4 ticks, release every 12 (`:53-55`, `:795-820`) |
| Per-tick node work | `expire_version_observations` only (`:156`) | `node.tick()`, which also expires exchanges and sub-identities and runs contracts and quorums (`node.rs:1110`) |
| Journal | `append`, `checkpoint_if_due`; `?` ends the process | Full checkpoint on a compaction request or Retention entry (`:448-450`); latches `journal_failed` and drops the outbox |
| Outbox | At most 64 sends in flight; the rest dropped ([R1](#defects-found-during-the-review)) | Every datagram spawned |
| Shutdown | Append, checkpoint, `compact_or_warn` | `flush`, `transport.close().await` |

Shared helpers are copied: `now()` (mailbox `:100`, server `:232`), the
5 s online wait, the send timeout (30 s since peer authentication).

Library review D3 moved compaction to a thread owned by `Journal`, with the
`Log` behind its own `Arc<Mutex>`; `compact` and `compact_or_warn` wait
for a running compaction. Because both drivers use `Journal`, compaction
behaviour is already shared: the change supports putting the journal in
the shared crate and does not touch R1 or R2. Two of its notes carry over
to the driver: a panic on the compaction thread poisons the log mutex and
the next append panics, and receive and tick latency in a running daemon
are not measured. The driver should keep the `benchmark_compaction_on_caller_thread`
benchmark (`state/journal.rs`) with the journal.

**Effect.** `airc-mailbox` stops depending on `airc-daemon`, which it uses
only for `state::{Journal, Paths, create_state_dir, replace, Error}` and
`shutdown_signal` (`mailbox/src/lib.rs:11,63,71,93,114,149`), and so
stops linking keyring and argon2. Other journal users:
`cli/src/commands/daemon.rs:107` (`rehearse`),
`cli/tests/cli/mailbox.rs:65,186`.

**Prerequisites.** The journal part of `state::Error`; decisions on
[R2](#defects-found-during-the-review).

## Moves into existing crates

### `airc-net`

| Finding | Evidence | Proposal |
|---|---|---|
| Transport-independent types sit in the feature-gated `iroh` module: `Limits` (`iroh.rs:59-85`), `Error` (`:89-120`), `Relays` (`:122-132`), `Config` (`:134-180`), `PeerAddr` (`:182-220`), `Contact` (`:278-296`). The daemon, CLI, desktop, and mailbox enable `iroh` to name them (`daemon/src/settings.rs:14`, `daemon/src/text.rs:8`, `gui/src/service/peers.rs:8`, `cli/src/commands/mailbox.rs:7`) | `crates/net/src/lib.rs:8`; `crates/*/Cargo.toml` (verified) | Move them to the crate root or a `config` module. `PeerAddr::validate` (`:195-200`) goes through iroh's `EndpointAddr`; give it a check without iroh, and separate address errors from runtime transport errors |
| `sim` is compiled into every build; only tests use it (`node/tests/sim.rs`) | `crates/net/src/lib.rs:10` | Gate behind `test-utils` |
| `iroh.rs` (773 lines) holds read pacing (`ReadPacer`, `:298-338`), a wall-clock read (`now_ms`, `:340-344`), contact and failure tracking (`:347-364`), connection admission (`:366-403`), connection lifecycle (`:405-497`), the address book (`:239-260`, `:614-664`), endpoint construction (`:517-593`), send and receive (`:698-724`), and a test relay (`:727-750`) | `crates/net/src/iroh.rs` | Pacing, admission, and the address book in their own modules. Library review N1 rewrote `ReadPacer` (now `:301-350`, nanosecond accounting with two tests); move it after N1 is Verified, with its tests |
| `iroh/discovery.rs` holds the peer-sharing protocol (`:15-66`, `:104-151`) and DNS and mDNS lookup (`lookup`, `:70-98`) | `crates/net/src/iroh/discovery.rs` | Separate modules |

### `airc-proto`

| Finding | Evidence | Proposal |
|---|---|---|
| Sub-channel resolution bounds that every replica must agree on ([subchannels.md](subchannels.md)) are defined in node; `crates/proto/AGENTS.md` places size and count bounds in `limits` | `crates/node/src/subchannel.rs:7-8` (`MAX_DEPTH = 8`, `MAX_PATTERNS = 64`) (verified) | Move to `proto::limits` |
| Two wire commitments are computed in node: `roster_id`, carried by `QuorumOp::Declare.roster`, and `attachment_digest`, against which `BlobRef` hashes are checked. Both hash a raw domain string (`b"airc/quorum-roster/v1"`, `b"airc/attachment/v1"`); proto's `domain_hash` length-prefixes the domain | `crates/node/src/quorum.rs:28-36`; `crates/node/src/node/attachments.rs:36-38`; `crates/proto/src/encoding.rs:92` (verified) | Move both to proto with byte-identical output. Switching them to `domain_hash` changes the IDs of existing entries: a breaking change |
| U+FE0F normalization of reaction emoji is written twice | `crates/node/src/channel/social.rs:204`; `crates/node/src/channel/activity_feed.rs:140` (verified) | One function next to `proto/src/emoji.rs` |
| Endpoint bytes have two models: `net::PeerId(Vec<u8>)` and the raw `endpoint: Vec<u8>` of `AclOp::Mailbox` and `TransportBinding`; node converts by hand (`node.rs:899`). Node depends on net only for `PeerId`, `Datagram`, and `MAX_DATAGRAM_BYTES` | `crates/net/src/lib.rs:15-40` (reported) | Evaluate moving the three into proto, which removes `airc-node` → `airc-net` |
| `MAX_DATAGRAM_BYTES` (2 MiB) is justified by a protocol fact, two signed envelopes in a fork proof, but is defined in net and not derived from `limits::MAX_ENVELOPE_BYTES` (960 KiB). `node/sync.rs:6` sizes pages from the net constant | `crates/net/src/lib.rs:14` | Derive one from the other in proto |

### `airc-node`

| Finding | Evidence | Proposal |
|---|---|---|
| The Activity feed builds English text: "Task canceled", "Mention in a sub-channel", "Lease released/expired/…ended by an operator", "Quorum lease ended", "Quorum lease fenced by an electorate change". "Up to four" participants and reactors is a display cap (`node/social.rs`) | `crates/node/src/channel/activity_feed.rs:174`, `:210`, `:378-394`, `:438`, `:444` (verified) | Return a reason enum; clients write the text |
| Reaction folding by (emoji without U+FE0F, author) and latest sequence is written twice | `channel/social.rs:195-215`; `channel/activity_feed.rs:~120-150` (normalization verified) | One function |
| The replica imports from the node layer | `channel/attachments.rs:7` imports `crate::node::{Attachment, Error, attachment_digest}` | Move the shared items below both, or to proto |
| Test fixtures are public API: `checkpoint_version_3/5/6/7`, `#[doc(hidden)]` and documented "For tests", used only by daemon tests (`daemon/src/state/journal.rs:338-340`, `:669`, `:729`). Library review N2 added a fifth, `checkpoint_version_8` (`:206`), for the checkpoint 9 upgrade test. Its T1 moved other fixtures behind `#[cfg(test)]` (`node/src/testing.rs`, `daemon/src/fixtures.rs`); these cannot follow, because the daemon's tests use them across crates | `crates/node/src/node/checkpoint.rs:179-221` (verified in the working tree) | Gate behind `test-utils` |
| `node.rs` (1,119 lines) holds the error type (`:72-145`), read types `Item` and `ChannelTerms` (`:147-192`), the local identity record (`:194-213`), the persistence schema `Stored` (`:215-314`), a `Node` struct of 30+ fields (`:328-374`), constructors and mailbox mode (`:379-455`), identity and delegation management (`:461-563`), outbox, stored, and change drains (`:565-759`), journal replay `restore` (`:764-844`), channel creation, retention, and mailbox ACL (`:582-903`), chat and direct-message authoring (`:906-1002`), replica query passthroughs (`:1030-1103`), and `tick` (`:1110-1118`). Checkpoint format versions are in `node/checkpoint.rs:22-30`; library review N2 raised `VERSION` to 9 | `crates/node/src/node.rs` | `Stored` with `restore`, and identity management, in their own modules |
| `Evaluation` (`quorum.rs:129-139`) mixes derived state with participation planning (`suggested`, `publish_declaration`, `published`); proposal suggestion is `:509-613`. Consumers: `node/quorum.rs:204`, `:378` | `crates/node/src/quorum.rs` | Participation planning to `node/quorum.rs`. Library review N4 changed only the median (`:323`, `select_nth_unstable`); the finding is unaffected |
| `acl.rs` (899 lines, 452 of tests in `acl/tests.rs`) has one `resolve` of about 330 lines (`:570-897`) next to `Member` (`:16-80`), operation and entry types (`:82-140`), permission predicates (`:149-337`), `AclGraph` storage, heads, and memo (`:343-500`), and linearization (`:509-569`). Library review N2 and N3 replaced the ancestor map with `Ancestry` (roaring bitmaps over local indexes, rebuilt on load), replaced the memo with a 64-entry `hashlink::LruCache`, and cache `current`; line numbers moved, `resolve` did not split | `crates/node/src/acl.rs` | Split `resolve` by operation kind. `Ancestry` is already its own type and can take its own module with its proptest `acl::tests::ancestry` |
| `channel.rs` (650 lines) holds `Reject` (`:40-73`), a 30-field replica (`:106-173`), key-request tracking (`:224-300`), entitlement (`:303`), terms (`:323-335`), log and idempotency indexes (`:337-367`), KEM confirmation (`:369-410`), DAG parents (`:411-426`), the cutover boundary (`:427-454`), membership queries (`:455-470`, `:579-650`), the sub-channel cache (`:469-505`), validity (`:517-573`), and direct parties (`:600-620`). Library review N4 changed `channel.rs:569` (no `order.clone()`), not the responsibilities | `crates/node/src/channel.rs` | Key-request tracking and KEM confirmation to `channel/epochs.rs` |
| Search is a linear, case-insensitive scan over `node.read_before`, written in the daemon. `excerpt` (`:97`) is a text helper also used by `server/activity.rs:194` and `server/mentions.rs:72,76` | `crates/daemon/src/server/search.rs:11-92` (reported) | The query into node; `excerpt` to the client library |

### `airc-daemon`

What remains after the new crates are split out.

| Finding | Evidence | Proposal |
|---|---|---|
| Card and status checks in the daemon partly repeat proto's validation: name length, `MAX_SKILLS`, `MAX_ABOUT_BYTES`, `MAX_STATUS_BYTES`, emoji, "a cleared status has no expiry", with the same messages. The avatar size and format check is in the CLI (`cli/src/commands/profile.rs:20-33`), the daemon (`:37-44`), and proto (`validate.rs:293-294`) | `crates/daemon/src/server/profile.rs:15-47`, `:51-117`; `crates/proto/src/body/validate.rs:280-310` (verified) | Call proto's validator and map its error |
| `owner_contacts` parses a settings file and installs routes in the node and transport. It lives in `server/`, but `identity.rs:14` and `state/migration.rs:13` import it | `crates/daemon/src/server/owner_contacts.rs` | Move out of `server` |
| The offline authority node (`Node::new(InMemory)` plus `Pairings::load().restore_pins()`) is built twice. `identity.rs` also imports `state::{Journal, Keys}` and `airc_node::Node` (`:11-15`) | `daemon/src/identity.rs:135-145`; `daemon/src/state/migration.rs:28-55` | One constructor |
| `presentation.rs` `describe` (`:80-254`) turns a `Body` into a kind and an English summary using only proto types. It formats roles with `format!("{:?}").to_lowercase()` (`:117`, `:128`) instead of `api::name`, and calls `hex::encode` (`:144`) instead of `text::hex` | `crates/daemon/src/server/presentation.rs` | Move next to the API types |
| `Shared::flush` (`server.rs:377-492`) drains the node, writes the journal, compacts, counts changes, wakes watchers, forgets sub-identities, and sends. `run` (`:707-854`) combines startup, transport binding, discovery registration, and the tick schedule (sync, announce, successions, profile publishing, contact recording). `prepare_core` (`:559-661`) rebuilds the node from the journal and saved state and also finishes file upgrades (`Keys::upgrade` `:624`, `store.remove`). Error-code mapping (`:238-285`) and argument helpers (`:287-360`) share the file | `crates/daemon/src/server.rs` | Driver parts to [`airc-runtime`](#airc-runtime); upgrades to `state` |
| Requests are classified twice: authority and routing in `server/requests.rs:23-182`, `:242-345`, and `changes_local_state` in `server/connection.rs:75-95`. `requests.rs` also builds `status_with` (`:204-240`) | `crates/daemon/src/server/` | One classification table |
| Background work sits in a request module: `migrate`, `tend_successions`, `admit` | `crates/daemon/src/server/channels.rs:341-486` | Move to the driver |
| Long request handlers: `handle_channel` 286 lines (`server/channels.rs:13-298`), `handle_message` 188 (`server/messages.rs:14-202`), `describe` 174, `handle_sub` 157 (`server/subs.rs:302-459`), `run` 147, `handle_quorum` 123 (`server/quorum.rs:147-270`), `handle_activity` 112 (`server/activity.rs:11-122`), `prepare_core` 103 | Reported | One function per operation |
| `settings.rs` (520 lines) holds a generic versioned YAML engine (`:20-240`) and the daemon schema (`:241-345`) | `crates/daemon/src/settings.rs` | Separate modules |
| Relay flags are merged into settings in three places: `cli/src/commands/daemon.rs:200-240`, `cli/src/commands/mailbox.rs:46-55`, and, inverted, `gui/src/service/network.rs:139-183`. `gui/src/service/network.rs:76` (`problem`) restates `settings::Daemon::check` (`settings.rs:323`) and adds relay URL validation with `url` (`:83`) | Reported | One function in `settings`, with URL validation |
| The desktop reads the launchd definition the CLI writes and re-parses the `daemon run` flags in it: `gui/src/service/network.rs:139-183` (`Overrides::of`) inverts `cli/src/service/launchd.rs:480-514` (`run_arguments`). Library review C1 replaced the string handling on both sides with `plist`: the desktop reads `ProgramArguments` with `plist::from_bytes` (`gui/src/service/job.rs:45-54`), and the hand-written XML escape is gone. That removes the format defect; the desktop still depends on the CLI's argument layout | `gui/src/service/job.rs`, `gui/src/service/network.rs` (verified in the working tree) | `service info` reports the effective settings as JSON, so the desktop reads no definition |
| The CLI maps daemon errors to error codes (`cli/src/commands/daemon.rs:157-180`) and orchestrates `daemon check` (`:91-133`) | `crates/cli/src/commands/daemon.rs` | Move to the daemon |
| Clients do work the API does not offer. The desktop makes three calls per group channel and merges cards, owners, sub-identities, and statuses (`gui/src/person.rs:248`, `assemble`), and searches every group channel for a direct peer's card (`gui/src/daemon.rs:838-880`). `card show` fetches the whole `CardList` and filters (`cli/src/commands/profile.rs:325-336`). `vote list` filters `QuorumList` on `kind == "vote"` (`cli/src/commands/quorum.rs:147-151`) | Reported | A person request, a single-card lookup, and a vote filter |
| `Message.kind` and `Channel.kind` are strings (`api/messages.rs:311`, `api/channels.rs:73`), compared as strings 21 times across the desktop and CLI (for example `gui/src/message/kind.rs:33`) | Reported | Enums in the API |
| The CLI and the daemon library expose lower-crate types: `SuiteArg` maps to `airc_crypto` suite IDs for `Keys::create_with_suite` (`cli/src/commands/identity.rs:26-29`), `KindArg` to `airc_proto::ParticipantKind` in `identity::Terms` (`:77-80`). The CLI reads `airc_proto::limits` (`MAX_BLOB_BYTES`, `MAX_AVATAR_BYTES`, `MAX_MIGRATION_TRANSFER_BYTES`) for client-side checks (`attachments.rs:5`, `profile.rs:8`, `channels.rs:282`) | Reported | API enums for suite and kind; limits re-exported by the client library |

### `airc-crypto`

| Finding | Evidence | Proposal |
|---|---|---|
| `SeededEntropy`, documented "For tests and simulation only", is exported ungated; its users are tests and `daemon/src/server/waiting/benchmark.rs`. Since library review T1 the daemon's shared test fixtures (`daemon/src/fixtures.rs`, `#[cfg(test)]`) use it too | `crates/crypto/src/lib.rs:18`; `entropy.rs:21-24` (verified) | Gate behind a feature, enabled by the dev-dependencies of `airc-daemon` and `airc-node` |
| `types.rs` (373 lines) holds value types (`SuiteId`, the public and secret byte macros), a hex formatter (`:26-31`), the `Prepared` working-form cache on `OnceLock<Box<dyn Any>>` (`:118-157`), and `DigestBytes` (`:208-373`) | `crates/crypto/src/types.rs` | `Prepared` and `DigestBytes` in their own modules. Library review N6 benchmarked `DigestBytes` against `smallvec` and kept it (insert, lookup, and sort are slower with `smallvec`), and N5 made `PublicKey.bytes` an `Arc<[u8]>` in the same file; moving the types to modules changes neither |
| Hex is written three times: `crypto/src/types.rs:26` `write_hex`, `net/src/lib.rs:22-27` (`PeerId` debug), `daemon/src/text.rs:18`. The desktop uses the `hex` crate (7 calls, among them `gui/src/attachment.rs:45`, `previews.rs:379`, `daemon.rs:679`, `profile.rs:183`, `app/workspace.rs:188`) next to `text::hex` (`dialog.rs:457`); the daemon uses both too (`server/presentation.rs:144`). The library review ("Examined and kept") rejected `data-encoding` and keeps the two `Debug` writers in crypto and net, which share no lower crate | Reported | Narrowed by the library review: keep the crypto and net `Debug` writers. In the daemon and the desktop, which both depend on the `hex` crate, use one encoder: `text::hex` and `unhex` delegate to `hex` (the rule in [dependencies.md](dependencies.md) favours the library for a standard encoding), and every call goes through `text` |

### `airc-store`

| Finding | Evidence | Proposal |
|---|---|---|
| Most migration arms are no-ops (`18..24 => Ok(())`, and since library review N2 `25 => Ok(())` for checkpoint 9) whose comments describe node and proto content. The store version follows content changes in a log documented as opaque | `crates/store/src/lib.rs:205-294` | **Withdrawn.** `crates/store/AGENTS.md` states the design: a change of `VERSION` adds an arm for the previous version, and "what the caller stored is rewritten by the caller's `Upgrade`", in `Journal::open_at`. The store version is the version of the whole database, caller content included, so an older build refuses a newer journal. Library review N2 followed this rule |
| `verifiable_copy` runs its own `PRAGMA quick_check` (`backup.rs:74`) instead of `quick_check` (`lib.rs:155`); `read_only` (`backup.rs:112`) wraps `connect(path, false)`. The `records` query in `lib.rs:223` and `:324` is repeated on purpose (`crates/store/AGENTS.md`) | `crates/store/src/backup.rs` (verified in the working tree) | Library review D4 shared the backup and mode checks through `airc_store::files` and left these two. `verifiable_copy` calls `quick_check`; `read_only` is inlined or kept as a named wrapper |

### `airc-cli` and `airc-mcp`

| Finding | Evidence | Proposal |
|---|---|---|
| `skills/` installs host integrations: `SKILL.md` into `.claude/skills/` or `.agents/skills/` with a state-directory binding and a digest-gated upgrade (`skills.rs:14-21`, `:248`), and `mcp_servers.airc` into `.agents/config.toml` with `toml_edit`, checking the arguments by re-parsing `Cli` (`skills/codex.rs:77-130`). Claude Code registration is an instruction in `SKILL.md:112`. It is the only reason for the CLI's `toml_edit` dependency, and uses `Classic.hash` as a file digest (`skills.rs:7`, `:248`) | `crates/cli/src/skills.rs`, `skills/codex.rs` | An integrations module separate from the command client; any content hash for the digest |
| The attachment reader is written twice: both bound reads by `MAX_BLOB_BYTES` with `take(limit + 1)` and build `Request::MessageAttach` with hexadecimal data. The desktop adds image checks and a `MAX_LABEL_BYTES` name check that the CLI lacks, and encodes with the `hex` crate where the CLI uses `text::hex` | `cli/src/files.rs:17-24`, `cli/src/attachments.rs`; `gui/src/attachment.rs:45-69` | One reader and request builder in the client library |
| MCP generates its own `Request` schema instead of using `api::schema()` | `crates/mcp/src/lib.rs:155-166` (`request_schema`); `crates/daemon/src/api/schema.rs:132-139` (verified in the working tree) | **Withdrawn.** Library review C3 replaced the hand-written `inline()` with `SchemaSettings { inline_subschemas: true }` and `RestrictFormats`, checked by a `tools/list` snapshot. MCP hosts need every definition inline and no `format`; `api::schema()` publishes the referenced form that `api-schema.snap` records. Two generations with different settings give two outputs; this is not one responsibility in two places |
| MCP uses from `airc_daemon` only `api`, `api::MAX_WAIT_MS`, `client`, `state::Paths`, and `text::is_invite`. Its results are JSON with a notice; it shares no formatting with `cli/src/output.rs`. The invitation refusal on `join` is a deliberate MCP trust boundary | `crates/mcp/src/` | No change; MCP moves to [`airc-api`](#airc-api) |

## Splits inside `airc-gui`

The desktop crate (30,700 lines) mixes logic without a UI into drawing
modules. These are module splits; a separate crate pays only when another
crate uses the code.

| Module | Logic without a UI | Note |
|---|---|---|
| `patch/parse.rs` (292 lines) | The whole file: a unified-diff parser. `patch.rs` `LineNumbers`, `display`, `path` (`:22-80`) are text too; only `color` (`:10`) is UI | No egui reference. The library review keeps the parser written here (no maintained pure-Rust multi-file git diff parser); only its place is in question |
| `forge.rs` | `Links::parse` (`:82-131`), `Forge::first` (`:134+`), using `url` and `airc_daemon::text`; egui only stores the rules (`:50-79`) | The forge bridge in `scripts/` covers the same domain ([forge.md](forge.md)) |
| `identifiers.rs` | `is_identifier` (`:48-88`) guesses token shapes (`ch:`, `msg:`, `blob:`, `0001:`, hex) that `airc_daemon::text` owns; `:5-46` is styling | Restates the token formats |
| `syntax.rs` | Limits, `language_token` (`:194`), `colorize` (`:209`), the cache (a `hashlink` LRU since library review G1); egui supplies `Color32` and `request_repaint` only. `markdown.rs` `language_label` (`:707`) overlaps `language_token` | — |
| `markdown.rs` | `address()` (`:170-180`) is a wrapper around `linkify` since library review G3 and no longer a candidate. The parse loop (`:110-172`) builds `LayoutJob`s directly, with no intermediate model. Mention marking (`:609-646`) repeats the word-boundary match of `composer.rs:29-66`. Code blocks with syntax tickets (`:455-534`), diff preview text (`:683`) | — |
| `timeline.rs` | `chronology()` (`:59-89`), grouping by day and by author within 5 minutes; most of `accept_with_activity` (`:150-204`) | — |
| `daemon.rs` | `Endpoint`, reconnection, `jump`, `page`, `workspace`, `group`, `write` (`:206-925`): a blocking client layer; egui only for repaint and `TextureHandle` (`:200`, `:265`, `:620`) | To [`airc-api`](#airc-api) |
| `person.rs` | `assemble` and `read` (`:111-270`), `glances` (`:286`), the glance model (`:274-318`); drawing is `:329-690` | See the person request under [`airc-daemon`](#airc-daemon) |
| `people.rs` | `prepare`, `square`, `encode` (`:51-103`), `tint`, `initials` | — |
| `previews.rs` | Texture cache (a `hashlink` LRU since library review G1; `previews/lru.rs` removed) and dispatch (`:98-330`), fetching (`:352`, `attachment_bytes`), decoding (`decode_*`, `refusal`, `:411-540`), `downsample` (`:436`), next to layout and drawing (`:543-866`). Image decoding also sits in `people.rs`, `attachment.rs:70`, `panels.rs:208`, and `main.rs`; `people.rs` and `attachment.rs` call `previews::decode_full` | One image module |
| `attachment.rs` | Reading and checking images (`:53`), building the request (`:45`) | See the attachment reader under [`airc-cli`](#airc-cli-and-airc-mcp) |
| `profile.rs` | Status expiry calendar (`:40-97`), form state (`:106-187`); drawing `:189-580`; preferences UI `:605` | — |
| `panels.rs` | Sidebar model: filter, sort, sub-channel tree, `nearby` navigation (`:352-535`); icon decoding with `image` (`:65-230`); drawing `:536-666` | — |
| `app.rs` | `Chat` and `App` state of about 50 fields, including avatar caches (`:35-135`), session setup (`:161-214`), frame order (`:228-255`) | — |
| `app/actions.rs` | Completion of writes and polls (`:541-669`), send requests and mentions (`:671-725`), the file chooser (`:727-762`; commit `e7b46c1` and library review G2 moved the blocking work to `picker.rs`), next to the action switch (`:72-520`). Retry keys for uploads come from `dialog.rs:456` (`getrandom`) via `actions.rs:686` | — |
| `app/workspace.rs` | `can_write` derived from roles (`:350`) | — |
| `message.rs` | Types (`:61-170`), header layout (`:174-272`), row layout caching and invalidation (`:274-512`), drawing (`:513-750`) | — |
| `message/body/table.rs` | Reaches into the `pulldown-cmark` parse that `markdown.rs` owns | — |
| `ssh.rs`, `settings.rs`, `preferences.rs`, `daemon/lists.rs`, `service/command.rs` | No UI (`preferences.rs` uses egui only for storage, `:124-140`) | `ssh.rs` and `daemon/lists.rs` to [`airc-api`](#airc-api). The library review keeps running the `ssh` program rather than `russh` or `openssh`, for `~/.ssh/config`, the agent, and `ProxyJump`; the move keeps that and adds no SSH library |
| `discovery.rs` | Nothing: the search UI, not daemon discovery | Rename to avoid confusion with `airc_daemon::discovery` |

## Kept as is

- `airc-proto` is stateless: no clock, no I/O, no presentation text. The
  only `&mut self` uses are serializer buffers (`encoding.rs:38-64`); the
  only time is the `now_ms` argument of `delegation.rs:124`.
  `Threshold::required` (`quorum.rs:22`) and the genesis construction in
  `migration/roster.rs:263` are deterministic protocol rules.
- `airc-node` reads no clock and performs no I/O. The `node/` and
  `channel/` module pairs follow the documented split (quorum, social,
  checkpoint, migration, epochs, leases and contracts, attachments,
  reading and views). `contract.rs` is one responsibility (logic
  `:1-288`, tests after).
- `airc-crypto` gates the `insecure` suite
  (`#[cfg(any(test, feature = "insecure-test-suite"))]`,
  `suites/mod.rs:8`) and `hybrid-preview` correctly; only dev-dependencies
  enable them.
- `airc-store` `backup.rs` is cohesive.
- The desktop runs the `airc service` verbs as a child process
  (`gui/src/service/command.rs:127-228`) and decodes the CLI's JSON
  (`:230`); the service code has one owner.
- Daemon discovery and invitation parsing are not duplicated: the desktop
  uses `airc_daemon::text` and `discovery`; the CLI does not use
  discovery.
- `contract::Move` (`contract.rs:21`) and `quorum::Move` (`quorum.rs:13`)
  are distinct types that share a name.

## Overlap with the library review

Every item of the [library review](library-review.md), compared with the
findings here. Relations: **Changes evidence** (same code, the finding
stands with new details), **New prerequisite**, **Narrows**,
**Resolves** or **Withdraws** a finding here, **Supports** a proposal
here, **Same file** (no shared finding; only the order of work matters),
**None**.

| Library item | Finding here | Relation | Effect here |
|---|---|---|---|
| N1 read pacing | [`airc-net`](#airc-net): split `iroh.rs` | Same file | Split pacing out after N1 is Verified; its two tests move with it |
| N2 ACL ancestry | [`airc-node`](#airc-node): `acl.rs` `resolve`; checkpoint fixtures. [`airc-store`](#airc-store): no-op version arms | Changes evidence; Withdraws the store finding | `Ancestry` is a type of its own and can take a module. N2 added `checkpoint_version_8`: five public fixtures. N2 raised the store version by the rule in `crates/store/AGENTS.md`, which answers the store finding |
| N3 ACL cache | `acl.rs` | Same file | Line numbers only |
| N4 node hot paths | `quorum.rs` `Evaluation`; `channel.rs` | Same file | Different code; findings unaffected |
| N5 shared public keys | `airc-crypto` `types.rs` split | Same file | Unaffected |
| N6 `DigestBytes` | `types.rs` split | Supports | The type stays written here (benchmarked); the proposal only moves it to a module |
| D1 line limits | [`airc-api`](#airc-api): `local.rs`, `Response` encoding | Changes evidence | Framing is now shared (`local::Lines`); `read_helper_line` is gone; `airc-api` gains `tokio-util`. The reply's JSON shape is still written twice. The Windows `Drop` change is not compiled for Windows: the move needs the Windows cross-check |
| D2 directory sync | [`airc-api`](#airc-api) prerequisite 7; [`airc-keys`](#airc-keys) | New prerequisite | `state::replace` calls `airc_store::files::sync_parent`; the key file needs it |
| D3 compaction thread | [`airc-runtime`](#airc-runtime); R1, R2 | Supports | Compaction is already shared through `Journal`. R1 and R2 stay open. The poisoned-mutex risk and the unmeasured receive and tick latency carry over to the driver |
| D4 shared file checks | [`airc-api`](#airc-api) prerequisite 7; [`airc-store`](#airc-store) `quick_check` | New prerequisite; Narrows | `discovery.rs` calls `airc_store::files::owner_only`, an edge into a crate that links SQLite. The `quick_check` and `read_only` repetitions in `backup.rs` remain |
| C1 launchd `plist` | [`airc-daemon`](#airc-daemon): desktop reads the CLI's definition | Narrows | The format defect is fixed; the desktop still re-parses the `daemon run` flags |
| C2 `AIRC_LOG` targets | — | None | — |
| C3 MCP schema settings | [`airc-cli` and `airc-mcp`](#airc-cli-and-airc-mcp): MCP schema | Withdraws | MCP needs an inlined, format-free schema; `api::schema()` is the referenced form |
| C4 RFC 3339 times | Relative time copied in CLI and desktop | None | C4 parses input times; the copy here formats output times |
| C5 `getuid` | — | None | — |
| G1 caches | [`airc-gui`](#splits-inside-airc-gui): `previews.rs`, `syntax.rs` | Changes evidence | `previews/lru.rs` removed; the decode and fetch code to split out is unchanged |
| G2 chooser | `app/actions.rs` | Changes evidence | The blocking work is in `picker.rs` |
| G3 `linkify` | `markdown.rs` `address()` | Resolves | No longer a candidate |
| G4 `emojis` catalog | U+FE0F normalization in node; `proto::is_reaction_emoji` | None found | Two sources of emoji data now exist: the picker offers emoji up to Unicode 17.0 from `emojis`, and proto accepts reactions and status emoji by rules over `unicode-properties` 0.1.5 data, which is Unicode 18.0 (`UNICODE_VERSION`). The proto data is newer, so a picker emoji is not refused for being unknown. Each of the 3,944 picker sequences was not run through `is_reaction_emoji`; a test that does would prove the desktop offers no emoji that proto validation refuses |
| G5 icons | — | None | — |
| T1 shared fixtures | `SeededEntropy` gating; checkpoint fixtures | Supports; constraint | `daemon/src/fixtures.rs` uses `SeededEntropy`, so the gating feature goes in dev-dependencies. The checkpoint fixtures cannot be `#[cfg(test)]` like T1's, because tests in another crate call them |
| Kept: `data-encoding` | `airc-crypto` hex row | Narrows | The crypto and net `Debug` writers stay; one encoder for the daemon and the desktop remains |
| Kept: `russh`, `openssh` | `ssh.rs` to `airc-api` | Supports | The move keeps running the `ssh` program |
| Kept: diff parsers | `patch/parse.rs` | Supports | The parser stays written here; only its module is in question |
| Kept: `lru`, `moka` | `server/waiting.rs` to `airc-runtime` | Supports | Moves unchanged |
| Kept: `service-manager` | `service info` reports effective settings | Supports | `launchd.rs` stays the one writer |
| Kept: `rusqlite_migration` | Store version arms | Supports | Consistent with the withdrawn finding |
| Kept: `fs4`, `fd-lock` | `open_lock` move (prerequisite 2 of `airc-api`) | Supports | The lock uses `std` `File::lock`; no dependency moves with it |
| Kept: `signal-hook` | `shutdown_signal` to `airc-runtime` | Supports | Moves unchanged on `tokio::signal` |
| Kept: `governor`, `petgraph`, `rangemap`, `indexmap`, hashers, `rand_chacha`, `subtle`, `hkdf`, sync structures, CLI crates, `gix-discover`, rmcp, `assert_cmd`, `egui_commonmark`, `egui_extras`, `fast_image_resize`, `nucleo-matcher` | — | None | `egui_commonmark` was rejected because rows are measured before layout; the missing intermediate model in `markdown.rs` noted here is an internal change and does not reopen it |

Both reviews change these files: `daemon/src/local.rs`, `client.rs`,
`server/connection.rs`, `state.rs`, `state/upgrade.rs`,
`state/journal.rs`, `discovery.rs`, `node/src/acl.rs`, `quorum.rs`,
`channel.rs`, `net/src/iroh.rs`, `cli/src/service/launchd.rs`,
`gui/src/service/job.rs`, `gui/src/markdown.rs`, `previews.rs`,
`syntax.rs`, and `mcp/src/lib.rs`. The library review's items are
Implemented, not Verified; this review's moves start after they are.

## Sequence

1. Finish the library review: its items Verified on the merged result.
2. Fix R1 to R5.
3. Move the transport-independent types out of `airc_net::iroh`.
4. Split `state::Error`; move `open_lock` and `owner_contacts`; replace the
   `ActivityKind` mirror; break the `state` → `api` and `state` → `text`
   cycles; decide the home of `airc_store::files`.
5. Extract `airc-api`, then `airc-keys`.
6. Extract `airc-runtime` and move the mailbox onto it.
7. The remaining moves into existing crates, then the `airc-gui` splits.

Each new crate adds its row to [architecture.md](architecture.md#crates),
and each dependency change its row to [dependencies.md](dependencies.md).
