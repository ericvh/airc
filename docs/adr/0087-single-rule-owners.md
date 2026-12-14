# ADR 0087: Give duplicated rules one owner and type the values frontends match

## Status

Accepted on 2026-12-13 and revised the same day after review. Implemented
on branch `refactor/adr-0087`, except the elective split of
`daemon/src/server.rs`, which waits for ADR 0086. Records the result of a
[refactor survey](../../.agents/skills/refactor-airc/SKILL.md) at `64e37341`.
No step changes a persisted format, the wire protocol, or what the daemon
accepts. Step 3 adds one field to the JSON a client reads and changes the
schema of fields whose values stay the same.

## Context

The survey read the production code of every crate except `vendor` and
`fuzz`. It ranked debt by the maintenance a refactor saves against its risk,
weighted by how often the code changed in the preceding three months. The
debt falls into four kinds.

- **A rule with several owners.** Paged operations refuse a limit of zero
  in three places and default it in three. `Request::waits` and the
  daemon's `waits_for_change` disagree about `Changes`, and two handlers
  clamp a wait beside `waiting::deadline`. The cutover and lifecycle
  exchanges each define a pull, a page window, a transfer limit, and a page
  handler. The node writes the same bounded map of recent state per endpoint
  about six times, and `MAX_PEERS` twice.
- **A frontend that matches text.** Lease rows in the desktop match the
  English strings `airc_api::presentation` writes. The outgoing introduction
  status is partly the `Debug` form of a node enum, which the desktop
  compares with `"Declined"`. Error codes and participant kinds are compared
  as string literals at about 20 sites. A change of wording at the writer
  breaks the reader without a compile error.
- **Dispatch the compiler cannot check.** The `requests!` table hands the
  whole `Request` to a handler group, which matches on it again and ends in
  `unreachable!`. The daemon has 32 such arms. A table entry that names the
  wrong group panics at run time.
- **Size and shape.** `events::handle` (716 lines) and `actions::act`
  (651 lines) dispatch every desktop event and action. Eight functions
  suppress `clippy::too_many_arguments`. Checkpoint writing keeps refusals
  for versions only test fixtures write. Three production files exceed the
  1,500-line planning threshold and one test file exceeds the 2,000-line
  limit.

The rules for this work are in
[Refactoring and file size](../rust-development.md#refactoring-and-file-size)
and [Responsibilities](../rust-development.md#responsibilities-dependencies-and-control-flow).

## Decision

Carry out the steps below. Each step moves every caller to the new owner and
deletes the old path in the same change, and builds and passes its crates'
tests on its own. A new public name takes a term of
[docs/vocabulary.md](../vocabulary.md) or adds one in the same change.

### 1. Page limits and waits

`airc_api` owns `MAX_PAGE`, the default page and the largest page of a paged
list, beside `MAX_WAIT_MS`. The daemon's `page_limit` refuses zero and
anything above `MAX_PAGE`; `read_limit` refuses zero for `message_read` and
`message_wait`, which have no upper bound except on a bound helper
connection. Both default to `MAX_PAGE`, and CLI defaults name it.
`Request::waits` is the only answer to whether a request may wait, and
includes `Changes` with a wait. Every wait is clamped by
`waiting::deadline`.

`group_wait`, which selects the lifecycle check when a group admission ends,
and `cancel_on_input` are separate rules and keep their own operation lists.

### 2. Paged evidence pulls

`node/src/node/exchange.rs` owns the received bytes of a pull, the page
window, and the transfer limit. Accepting a page returns the next offset to
read, the complete evidence, or nothing when the page does not continue the
pull. The cutover and lifecycle exchanges use it, and both
`too_many_arguments` suppressions go.

Invariant: each exchange accepts exactly the pages it accepts today. A page
that does not continue the pull ends a cutover pull and is ignored by a
lifecycle pull. An empty page never continues a pull; `airc-proto` already
refuses one in the lifecycle exchange. The migration exchange checks less of
a page's shape in `airc-proto` than the lifecycle exchange does. Making the
two equal changes what a peer may send and is a separate decision.

### 3. Typed values in the local API

`airc_api` owns the values the desktop matches:

- a lease operation on presented lease entries, beside the existing text;
- an introduction status enum that names each variant's serialized string,
  including the four `Closure` names; the daemon maps `Closure` to it by a
  match, not by `Debug`, and the desktop displays it through one function;
- constants for error codes;
- a result-side participant kind with `Unknown` (`#[serde(other)]`,
  `#[schemars(skip)]`), as `QuorumKind` has. The request `Kind` keeps
  refusing unknown values.

The desktop matches the typed values only. `docs/api-schema.snap` gains the
lease operation, and the status and kind fields change from string to an
enum of today's strings. No serialized value changes. A test decodes each
string the daemon writes today.

### 4. Request dispatch

Each `Request` operation reaches exactly one handler method, chosen by the
`requests!` table at compile time. No handler re-matches the request or ends
in `unreachable!`. Since a handler with an operation's fields as arguments
would exceed the argument limit, each operation becomes a struct the enum
wraps.

The step begins with a trial on three operations: one with no fields, one
with defaults, and one with `skip_serializing_if`. The trial must show that
`docs/api-schema.snap` and serialized requests stay byte for byte the same.
If they do not, the step stops and returns for a decision, and the
`unreachable!` arms stay. If they do, `api/src/api/request.rs` splits by
domain into `api/src/api/request/`.

The trial passed with `#[schemars(inline)]` on each struct. The structs live
in `airc_api::api::op`, named as their operations, since several names are
already result types of `airc_api::api`.

### 5. Desktop dispatch

`events::handle` and `actions::act` delegate each family of events or
actions to a method in that family's module, as `app/notify.rs` and
`app/introductions.rs` already do. The top-level match only selects the
family.

### 6. Checkpoint writing

`Node::checkpoint` and `checkpoint_changes` encode only `VERSION`.
`Checkpoint::upgrade` keeps writing the version 4 layout. The version guards
and the `version` parameter of `encode_checkpoint` move behind `test-utils`
with `EARLIER_VERSIONS`. `layouts!` stays the one table for both directions;
encoding of earlier versions compiles only under `test-utils`.

Invariant: every checkpoint version the upgrade chain reads decodes to the
same state as before.

### 7. Desktop text forms

A desktop `time` module owns the named forms of a time: by the local clock,
the time of day, the date and time, and the day heading; in UTC, a deadline
to the minute, a moment to the second, a time of day, a date, a date and
time in words, and a diagnostic stamp. Local forms follow the 12- or 24-hour
preference in every view, and [docs/gui.md](../gui.md) states that scope.
UTC forms stay in 24-hour time and say UTC.

`theme` owns cutting text to a number of characters or of bytes with an
ellipsis, and the long abbreviation of a key, beside
`airc_api::text::short`. Two cuts keep their own rules: a notification body,
which fits its ellipsis within its limit, and a code excerpt, which cuts
after escaping. The browser client takes its text limit from a constant in
`airc-web` that the daemon asserts at compile time equals
`airc_proto::limits::MAX_TEXT_BYTES`.

Visible changes:

- times of day in the activity list, the later list, reminders, quotes, and
  search results follow the 12-hour preference;
- dates in those forms lose a leading zero (`Dec 5`);
- search results show local time instead of unlabelled UTC;
- invitation, contact and channel-access expiries show the year and minute
  in UTC form;
- inspection stamps say UTC;
- the profile pane abbreviates keys as the details views do.

### 8. Argument lists

`composer::show` takes one value for whether and how it accepts writing;
`Thread::show` takes one value for the reader's access. The daemon's
subscription store takes the public fields of a new record as one value.
The CLI's `message send` and `message read` take their argument structs.
After steps 2 and 8 no production code suppresses `too_many_arguments`.

### 9. Bounded maps of recent state

`node/src/node/bounded.rs` owns making room in a bounded map: a key already
held or a free place admits it; otherwise the entry with the smallest age
among those the caller marks evictable gives way, or nothing is admitted.
Each map keeps the rule it has today: versions and frames sent refuse when
full, names admit a priority endpoint in place of the oldest without
priority, and history fetches replace the oldest finished fetch. `MAX_PEERS`
has one definition. Each map keeps its own lifetime, since names, versions
and fetches may change apart.

### 10. File splits

Split `gui/src/markdown.rs` and `gui/src/message/body.rs` into their tests,
rendering, code panels, hit-testing, and checklists. Split
`node/tests/sim/migration.rs` below 2,000 lines by scenario family. A split
moves code first and edits it in a later change. Splitting
`daemon/src/server.rs` (1,100 lines) is elective and waits for
[ADR 0086](0086-paced-catch-up.md), which changes the same file.

### Not decided here

These candidates change accepted input, a public field, or a support policy,
or need a design first:

- an upper bound on `message_read` and `message_wait` on every connection;
- replacing the thread-local flags that select earlier checkpoint encodings,
  which needs a design that does not copy `Channel`'s field list;
- typed node state errors in place of `airc_proto::Error::Invalid`, since
  error text can reach API output;
- a validated position-range type in `airc-proto`, which would refuse
  malformed summaries that the node repairs today;
- an endpoint type for mailbox addresses and a private `PeerId` field;
- one typed owner of `gui.yaml` keys that `airc-state` and the daemon
  backup also read;
- the oldest `state.json` version and daemon version still supported;
- one refill core for the three token buckets, state file names outside
  `Paths`, CLI copies of API enums, and desktop imports of
  `airc_proto::limits` (step 7 covers the browser only);
- the browser client's short key form and UTC time, which need a text crate
  that both `airc-api` and the WebAssembly build can depend on;
- typed contract names and tokens on contract entries: the desktop still
  reads them from the entry's text, gated by step 3's contract action.

## Consequences

Each step removes a place where two owners can disagree. Steps 3 and 4 turn
silent mislabelling and run-time panics into compile errors. Step 3 changes
the published schema without changing a value, and a client built against
an earlier `airc-api` reads the new output. Step 4 changes every Rust site
that builds a `Request`: the CLI, MCP, the desktop, and tests. Step 7
changes what users see. Step 10 leaves the daemon server whole until ADR
0086 lands.

## Verification

Each step runs its crates' tests and scenarios, then `cargo xtask check`
once the steps are done. Steps 1, 2 and 9 run `cargo xtask mutate-changed`
for their packages, and a hand-made mutation of each moved rule must fail a
test at its new owner. Step 9 checks each map at capacity. Steps 3 and 4
compare `docs/api-schema.snap` before and after. Step 6 runs the checkpoint
upgrade fixtures in `airc-node`, `airc-runtime`, and the daemon's migration
state tests.
