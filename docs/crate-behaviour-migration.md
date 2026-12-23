# Crate-local behaviour test migration

The records below extend the crate-level approach in
[ADR 0039](adr/0039-node-behaviour-tests.md). The
[migration records](#migration-records) track what has landed.
Each applies the [decision rule](#decision-rule) to every
test in its crate. The
[workspace assessment](workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained these suites in Rust because exact bytes, on-disk contents,
fixture versions, and staged replay were their observations. Under the
decision rule those observations are expressible as steps and are not
reasons to retain Rust. The [ADR index](adr/README.md) distinguishes
accepted migrations from proposals.
[ADR 0040](adr/0040-integration-behaviour-tests.md) owns the integration
study. Its desktop migration follows the notification families of ADR 0046.
Its MCP migration has no crate-local prerequisite.

| Decision | First family |
|---|---|
| [0041 Store](adr/0041-store-behaviour-tests.md) | Compaction fails while a live reader prevents the truncation of the write-ahead log, and the checkpoint stays |
| [0042 Keys](adr/0042-keys-behaviour-tests.md) | A failed credential write leaves the keys in place and retry preserves the identity |
| [0043 Daemon](adr/0043-daemon-behaviour-tests.md) | An offline migration vote survives journal reopen and compaction |
| [0044 State](adr/0044-state-behaviour-tests.md) | An interrupted upgrade retries with the original backup |
| [0045 Runtime](adr/0045-runtime-behaviour-tests.md) | Datagrams wait at the send limit and start in order |
| [0046 Desktop](adr/0046-gui-behaviour-tests.md) | Notification eligibility depends on the event and mute scope |
| [0048 MCP](adr/0048-mcp-behaviour-tests.md) | The server follows the protocol over stdio |
| [0049 Mailbox](adr/0049-mailbox-behaviour-tests.md) | Members offline in turn exchange entries across a mailbox restart |
| [0050 Command line](adr/0050-cli-behaviour-tests.md) | Channel membership through `airc` commands |
| [0051 Local API](adr/0051-api-behaviour-tests.md) | Invitation tokens keep their encoding and parse back |
| [0052 Network](adr/0052-net-behaviour-tests.md) | Datagrams travel through a relay or directly |
| [0053 Protocol and cryptography](adr/0053-proto-and-crypto-behaviour-tests.md) | An envelope signs and opens on every suite |

## Decision rule

Executable Gherkin is the default form for a test at a crate boundary.
It gives four results that the Node migration demonstrated:

- A reviewer can read and judge the rule without the Rust code.
- An agent can load the rule as short text instead of its implementation.
- Missing cases are visible as absent rows or absent scenarios.
- A new variant is a new row or scenario, without new Rust code.

A test stays in Rust only for one of the reasons below. The crate's ADR
names the reason and the code construct for each retained test.

| Reason | Applies when |
|---|---|
| Generated cases | The test uses generated inputs, a property framework, or cases computed in a loop. A fixed list of cases is an Examples table and does not apply. |
| Non-linear control | The test branches on intermediate results, coordinates threads or tasks through interleavings, or repeats until a condition, and a step would hide that control. |
| No reader and no variants | The test checks an internal calculation with no action a caller performs, a scenario would restate the Rust, and no Examples table would add cases. |
| Measurement | The test is a benchmark or a performance budget over many iterations. |
| Extreme size | The feature text and new bindings would be about ten times the Rust. |

These are not reasons by themselves: exact bytes, on-disk contents,
historical fixtures or SQL setup, exact error variants, permissions, a
single timing bound, crate-internal access, and platform guards. A step
can establish a fixture, compare bytes, or read a file. Bindings can run
in the crate's own test module. Tags select platform-guarded scenarios.

Source size and execution time are recorded to detect an extreme ratio.
They do not otherwise decide a migration.

A step's text states what its binding checks. A binding that checks
less than its text states is a defect. Review each binding against its
step text when it lands, and keep bindings to one operation or one
observation.

## Migration procedure

1. Inventory every test in the crate. Classify each as a scenario, a
   split, or a retained Rust test with its reason from the decision rule.
   A split moves the journey into a scenario and keeps one Rust check
   whose reason applies.
2. List the obligations of the first family from the contract, as the
   [BDD guide](bdd-best-practices.md#procedure) describes. Use an
   existing fixture and state each rule in short Simplified Technical
   English scenarios.
   Group repeated conditions in backgrounds and independent examples in
   outlines. Use tables for comparable inputs and exact observations.
3. Map each original assertion to a scenario observation or a retained
   check. Preserve identities, order, errors, retries, fixture cleanup,
   platform guards, and any real file, socket, or input under test.
4. Run a selected scenario and the full owning target through Cargo.
   Change an expected value and verify that the output identifies its
   feature line and the actual result. Restore it and rerun. Undefined
   steps and empty selections must fail.
5. Add a second case that uses only existing steps. A second case that
   needs a new binding shows a gap in the vocabulary; record it.
6. Record the first family under [Migration records](#migration-records):
   the classification, the second case, the failure output, feature and
   binding line counts, and the target's run time before and after.
7. Repeat steps 2–5 for each later family. Remove a duplicate native
   test after checking its assertion map.

The proposals can land independently. Each crate owns its fixtures,
steps, and assertions. A crate can use its normal dependencies inside
the fixture when it exercises its own interface.

The existing [retraction authority](../crates/node/tests/features/sim/retraction/authority.feature)
and [quorum renewal](../crates/node/tests/features/sim/coordination/quorum-lease.feature)
features show rule backgrounds, exact outcomes, and independent outline
rows. The [attachment resend](../crates/node/tests/features/sim/recovery/resend.feature)
and [CLI restart](../crates/cli/tests/features/threads/watching.feature)
features show observations before and after retry or restart.

## Test location and dependencies

Store features in `crates/<crate>/tests/features/<subject>/`. Place the
bindings and runner in an integration target when the public interface
is sufficient. Place them in the crate's own test module when the rule
needs crate-internal access, and point the runner at the same feature
directory. Each ADR names which applies.

Keep one `step_catalog.md` in each crate's `tests/features/` directory.
Group steps by action or observation so authors can find an existing
matcher before adding a step. Link each matcher to its Rust source file
without a line anchor so edits above the binding leave the catalog
unchanged. Use the `catalog_path` from the
[step inventory](../scripts/step-inventory.py) as the relative link target.
The inventory uses line and column numbers to match compiled steps to
their definitions.

Each crate that runs features takes `airc-testing` as a development
dependency, under the name `cucumber`, and no direct `cucumber` or
executor dependency. [ADR 0047](adr/0047-shared-behaviour-test-crate.md)
states the mechanism. An integration target that needs the crate's own
`test-utils` fixtures takes the crate as a development dependency with
that feature, as `airc-node` does.

The scenario state must implement `Debug`. Cucumber can print it for a
failed step. A crate whose fixtures hold secrets implements `Debug` by
hand and leaves the secrets out.

## Common test helpers

`airc-testing` holds the runner contract (`Features`), the blocking and
Tokio entry points, and the step-argument parsing that more than one
test target uses (`arguments::names`, `arguments::quoted`,
`arguments::rows`). The
CLI, Crypto, Daemon, Keys, Mailbox, MCP, Node, Protocol, Runtime, State
and Store runners use it.
Step definitions, scenario state, fixtures,
boundary observations, and domain assertions stay in their owning
crates. A helper moves into `airc-testing` once a second test target
needs it.
[ADR 0047](adr/0047-shared-behaviour-test-crate.md) ·
[Crate rules](../crates/testing/AGENTS.md) ·
[Node runner: `scenarios`](../crates/node/tests/sim/behaviour/gherkin.rs) ·
[CLI runner: `scenarios`](../crates/cli/tests/cli/behaviour/gherkin.rs)

## Migration records

### Keys

[ADR 0042](adr/0042-keys-behaviour-tests.md#verification) maps the
11 original tests to six features and the concurrent upgrade check.
The post-quantum retry adds an example to the same credential move
outline. The wrong storage mode failed at the feature line with the
actual mode. In a local debug build the target went from 0.79 s to
3.11 s for 31 scenarios and the concurrency test. The features have
251 lines and the bindings 442 at that measurement, excluding the shared
file fixtures. The expanded matrix passed 40 scenarios and 389 steps
plus the concurrent upgrade test on macOS. Hybrid upgrades and rotation
use the same steps. Current-file moves compare all four keys. The
credential replacement check follows the directory sync guarantee.
The [recovery scenarios](../crates/keys/tests/features/credential-store/recovery.feature)
exercise the [key storage contract](daemon.md#keys-at-rest). Version 2
upgrades preserve signing, KEM and endpoint keys. Rotation changes only
the peer authentication key. Until the directory sync is confirmed,
both the published file and the previous file must open with the same
credential store.

Review found that counting the two entries could miss unusable contents.
The tests now reopen each file through its own reference. They replace
only the file for rollback and compare the original peer key after
rotation. An upgrade has no earlier peer key to compare. The Unix
permission check stays in the backup scenarios. Each suite runs both
operations with sync unavailable and with a reported sync error. The
latter must reach the caller. A conflicting backup still checks removal
of a credential that was never published.

The fixture uses an in-memory store and real temporary files. It supplies
the publication outcome after the file write. It cannot reproduce power
loss, platform credential service failures or Windows filesystem behavior
on macOS. Native Windows verification remains open.

The seven features now contain 314 lines and the bindings 537 lines.
The full macOS run passed 52 scenarios and 485 steps, plus the concurrent
upgrade check. The [mutation patches](../crates/keys/tests/mutations)
respectively exposed one orphaned entry, six unreadable replacements,
twelve wrong retirement decisions and six unreadable prior files.


Each crate adds a subsection here with the records from step 6.

### Command line

[ADR 0050](adr/0050-cli-behaviour-tests.md) starts with the shared process
steps and channel membership through `airc`. Native membership tests in
`tests/cli/channels.rs` stay until a later family maps every assertion.
The MCP tests stay with ADR 0048.

- **First family.** `channels/membership.feature`: Alice creates a group,
  grants Bob as a writer, and Bob joins. A grant of new history lets Bob
  read a later message and not an earlier one. A grant of full history
  lets Bob read the earlier message. A writer cannot revoke the admin.
- **Second case.** *Bob reads an earlier message after a grant of full
  history* uses only the first scenario's steps.
- **Shared steps.** `the command succeeds` checks exit status 0, `ok:
  true`, one JSON line, and empty standard error. `the command fails with
  "<code>" and exit status <n>` checks the code, the status, the message,
  and the `retryable` flag. A step remembers a result field under a name.
  A wait names its limit in seconds.
- **Escaping properties.** The generators of
  `a_field_is_inert_and_reversible` and `printable_text_is_inert` emit
  every Unicode scalar and always include one character that
  `airc_proto::text` lists. `listed_acting_characters_are_escaped` checks
  those characters one by one.
- **Limits.** The native tests of invitation, demotion, operator roles,
  channel names, and history archives remain in Rust. Usage-error exit
  codes are unchanged. The `@login_session` skip is not in this family.

### Store

[ADR 0041](adr/0041-store-behaviour-tests.md), landed on 2026-12-10.

- **Classification.** 17 tests became scenarios, one was split, and one
  stays in Rust, as the ADR's table states. The split keeps
  `compaction_does_not_wait_for_the_busy_timeout_and_restores_it`; the retained test is
  `a_checkpoint_writes_only_the_rows_it_names`.
- **First family.** The first rule of `journal/compaction.feature`:
  while a live reader prevents the truncation of the write-ahead log,
  compaction fails (`@compaction`), succeeds after the reader stops, and
  keeps the checkpoint when it fails. A probe showed that a reader blocks
  compaction whether it starts before or after the checkpoint, so the
  scenarios do not order them. That compaction does not wait for the busy
  timeout is a Rust test: no caller can set the timeout.
- **Second case.** `journal/checkpoints.feature`, *A checkpoint removes
  the records that came before it*, uses only the first family's steps
  and `the caller appends the record`.
- **Gaps closed.** Version 19 is a row of each version outline. Reading
  without an upgrade is refused for versions 17 to 20 and leaves the file
  unchanged. The backup feature reuses a matching copy, reuses the copy that
  an interrupted upgrade left, and refuses a copy that others
  can read and a symbolic link. A failed upgrade step leaves the bytes of
  the database unchanged. An empty file has no version. A row that a
  checkpoint deletes leaves the files. Every refused file is checked
  unchanged.
- **A test that could not fail.** The native erasure test searched for
  the whole body. A checkpoint that replaced the row overwrote
  part of it, so the search failed to find the rest, and the test passed
  with `secure_delete` off. The erasure step now looks for each sequence
  of 16 successive bytes of the body.
- **Each scenario fails without its behaviour.** 38 changes to the store
  each took out one behaviour, and the features or the retained test
  ran after each. Every change made at least one of them fail:
  - a new log that gives a checkpoint; records read in reverse; an append
    that skips empty records or adds an empty one; a committed insert
    (a change to the binding, since the uncommitted transaction is
    SQLite's);
  - a checkpoint that keeps the records, keeps the old value, deletes all
    rows, ignores deletions, does not replace a row, or fails on a missing
    key; rows in insertion order; a value cut to one page, an empty value
    not stored, a lost last byte, and a damaged value read as empty;
  - incremental vacuum removed (36,864 bytes against 28,672 noted without
    the row); compaction that waits for the busy timeout (the retained
    Rust test, after 10.3 s); `secure_delete` off; a new database of mode
    0644; a write-ahead log that others can read;
  - open that accepts version 17 or 31; a read of the version that
    accepts 31; an oldest version of 16; a version of 0 for no file or an
    empty file; checkpoint and records readable from 18 or from 22;
    a step from 18 that calls the caller's upgrade or deletes rows; a
    version written before the step; a failed step ignored;
  - any file at the copy path taken as a copy; the mode of the copy not
    checked; every file at the copy path refused; no copy written; a hard
    link taken as a copy.

  The hard link passed at first: the version fixtures wrote `journal.db`
  with mode 0644, so the link was refused for its mode and the check for
  a separate file was never reached. The fixtures now give the database
  mode 0600, as the store does. Compression cannot be taken out without
  breaking the reading of the value, so the compressed-value scenario has
  no such check, and the `@linux` scenario has not run.
- **No invented numbers.** Sizes, counts, and durations that the rules do
  not define were replaced by roles and by comparisons with named
  observations; see the [BDD guide](bdd-best-practices.md#rules-for-the-text).
- **Failure output.** The expected checkpoint "stale" after a failed
  compaction failed at `tests/features/journal/compaction.feature:34:7`,
  matched at `src/tests/gherkin/journal.rs`, with `left: Some("state")`
  and `right: Some("stale")`.
- **Review.** Each scenario was read twice: once as text alone, by a
  reader with no access to the code, and once against its bindings. The
  lessons are in the [BDD guide](bdd-best-practices.md#rules-for-the-text).
  Each feature description now defines its actors and terms. An
  observation of the log fails if the caller changed the log after it
  opened it, and a record list fails if its grammatical number differs
  from its items. *An empty database* and *an empty file* named two
  things; they are now *a database without tables* and *an empty file*,
  the term of `inspect`. *Opens a new log* and *creates a new log* named
  one action; the features use the first.
- **Erasure feature rewritten from the contract.**
  `journal/privacy-and-erasure.feature` is the first feature that follows
  the [order of authority](bdd-best-practices.md#order-of-authority).
  - Obligations and sources: the database and its write-ahead log are
    created readable by the user only, and the mode of a database that
    exists is left as it is (rustdoc of `Log::open`; the second sentence
    was added for the scenario that shows it); a body
    that a checkpoint replaces or discards leaves the file once the
    checkpoint and the following compaction are written (crate rustdoc
    of `airc-store`).
  - The `Then` states that no part of the body stays. The probe word,
    the checkpoint value, the row key, the kept prefix, and the path
    left the text; the bindings choose them. The check that the files
    hold the body before the checkpoint moved into the bindings of the
    two `Given` steps.
  - Limit: the erasure step cannot find a part of a body shorter than
    16 bytes. The body is two pages of bytes without a pattern, so a
    part of that length does not occur elsewhere in the files.
  - Limit: the steps read the database and its write-ahead log only.
    They cannot detect a body in another file.
  - With `secure_delete` off, each of the three erasure scenarios fails
    at its `Then` with the file and the offset of the part.
  - A reviewer with the feature text and the contract only applied the
    gate. Applied: *a body* is defined by where the caller stores it,
    where the text defined it by its later removal; the rule title names
    a deleted row; the value that replaces a row holds no part of the
    body; the caller appends a record before the mode of the
    write-ahead log is observed, because the contract does not state
    that the write-ahead log exists after the opening alone; a `@unix`
    scenario shows that the store keeps the mode of a database that
    others can read.
  - Limits that the reviewer found and the scenarios keep: one size of
    body; compaction directly after the checkpoint, with no append and
    no opening between them; the new value of a replaced row is observed
    in `journal/checkpoints.feature` only.
  - A new database of mode 0644 fails *A new log is readable by the user
    only*. An opening that sets mode 0600 on a database that exists
    fails *The store keeps the mode of a database that others can read*.
  - Open question: the copy that an upgrade keeps beside the database
    holds each body that the database held at that version. The store
    never removes the copy, and the contract states no erasure for it.
- **The other six features rewritten from the contract.** The procedure
  and the gate of the [BDD guide](bdd-best-practices.md#procedure) were
  applied to `journal/records`, `checkpoints`, and `compaction`, and to
  `upgrade/refused-versions`, `supported-versions`, and `backups`. Two
  reviewers with the feature text and the public rustdoc only applied
  the gate, one for each directory.
  - Contract sentences added to the rustdoc, each for a claim that a
    feature made without a source: a log whose checkpoint value does not
    decompress is damaged (`Error::Damaged`); a database of a refused
    version is left as it was (`Error::Version`); the rows are in the
    byte order of their keys (`Contents`); compaction keeps the
    checkpoint, the rows, and the records, and fails with `Error::Busy`
    while a live reader prevents the truncation (`Log::compact`); the
    caller's upgrade runs only in the step from 17, and the copy is never
    removed (`Log::open_upgrading`); the suffix is `.v` and the version
    (`backup_suffix`).
  - Text that left the features: the checkpoint values and the path
    `journal.db` where the rule does not define them; the named sizes of
    the page scenario; the comment on how the uncommitted append is
    built; the observation that the database stays large between the
    checkpoint and the compaction, which the contract does not state.
    The backup feature keeps its paths, because the path of the copy
    derives from the path of the database.
  - Scenarios added: the last change to a key in one checkpoint decides
    the row; a checkpoint without row changes keeps the rows; the key
    `ab` comes before `b`; a compaction that succeeds keeps the contents;
    compaction empties the write-ahead log; `open` refuses version 29;
    a reader of the checkpoint state reads version 30 and is refused
    version 31; each operation refuses a file that is not a database; a
    refused operation makes no copy; the caller's upgrade returns records
    that differ from those it gets; a second upgrade keeps the contents;
    a failed first step leaves the copy; the copy of a database that
    others can read is readable by the user only.
  - Fifteen changes are patches in `crates/store/tests/mutations/`,
    run with `cargo xtask mutate`. Each of these changes to the store
    makes the scenario that states the rule fail: compaction that deletes the records; a write-ahead
    log that is not truncated; incremental vacuum removed; deletions
    applied after all puts; a put that keeps the earlier value; rows in
    length-first order; a checkpoint that deletes the rows it does not
    name; `open` that accepts version 29; the checkpoint state refused
    for version 30; a damaged checkpoint value read as none; an upgrade
    that drops the records the caller returns.
  - Limits. The records and keys are text: the scenarios cannot detect a
    store that changes other bytes. A stop of the process is a
    transaction that closes without a commit, or a caller's upgrade that
    fails. No scenario stops a checkpoint before its commit. The
    scenarios cannot tell zstd from another compression. Only the step
    from 17 can fail, so no scenario shows that a later step is its own
    transaction. The copy of versions 18 to 29 is observed by its
    version only. A conflicting copy differs in its records, its mode,
    or its file type; no scenario has a copy that differs only in its
    version or its rows. A matching copy in the scenarios has the bytes
    of the database. That compaction does not wait is the retained Rust
    test.
  - `cargo mutants -p airc-store -j 1` generated 70 mutants: 55 caught,
    7 that do not build, and 8 missed. Two missed mutants became
    scenarios and patches: an upgrade of a database of version 30 that
    makes a copy, and a copy of another version taken as a matching
    copy. One is equivalent: `|` and `^` give the same open flags. Five
    stay as limits: no scenario has a database that fails SQLite's
    integrity check; no scenario observes the size of the write-ahead
    log that SQLite keeps; and three concern a copy that appears between
    the check for it and its creation, which needs a second process.
    With more than one job and a shared target directory the tool
    reported five mutants as missed that one job catches.
  - The hosted run at `44855deb` (2026-12-19, cargo-mutants 27.1.0,
    `-j 1`) generated 139 mutants: 105 caught, 20 that do not build, and
    14 missed: the six above and eight new ones
    ([#54](https://github.com/hugoferreira/airc/issues/54#issuecomment-7873195850)).
    - Seven of the new ones became scenarios. Compression is tested at the
      threshold and one byte below it, and with data that compression
      shortens by less than an eighth. `read_private` reads the committed
      private values of a closed journal, and none for an absent key.
    - One stays as a limit: the sign of the startup `cache_size`, which
      only changes how much memory SQLite uses while opening the log.
  - Open questions. The contract does not state what `open` does with a
    database of version 0 that has tables. It does not state whether a
    reader with no content in the write-ahead log prevents compaction;
    the scenarios take it that every reader with a read transaction
    does.
- **Size.** Features 569 lines; bindings and runner 1,251 lines; retained
  Rust 58 lines. The native tests were 583 lines. The ratio is below the
  extreme-size threshold.
- **Run time.** `cargo test -p airc-store --lib` on an Apple M1 Pro:
  18 native tests in 0.32–0.43 s before, 3 tests including 97 scenarios
  in 0.73–0.87 s after. The scenarios run one at a time.

| Native assertion | Now |
|---|---|
| A new log holds nothing | `records.feature`: *The caller opens a new log* |
| Records in order across openings | `records.feature`: *The log keeps the order of records from several appends and openings*. The read after the first opening left the scenario: the last read holds the same records |
| The empty record and the append of no records | `records.feature`: outline *An append of … leaves … in the log* |
| An uncommitted insert is absent after reopening | `records.feature`: *The log has no record of an append that the process did not complete*, with two records in the append |
| Mode 0600 of the new log | `privacy-and-erasure.feature`: `@unix` *A new log is readable by the user only*, which adds the write-ahead log |
| The checkpoint replaces the tail and survives two reopenings | `checkpoints.feature`: *A checkpoint discards the records before it and keeps the records after it* and *The log gives the value of the latest checkpoint* |
| Rows put, replaced, deleted, absent, and empty | `checkpoints.feature`: *A checkpoint changes only the rows that it names*; *The last change to a key in one checkpoint decides the row* adds the order of the changes |
| Rows in key order | `checkpoints.feature`: *The caller puts rows in an order that is not the key order* |
| Empty, 1-byte, 100,000-byte, and repetitive values read back | `checkpoints.feature`: outline *The log gives back … exactly*: an empty value, one byte, a value that does not compress, a value that repeats |
| The repetitive value is stored in less than a tenth of its size | `checkpoints.feature`: *The store keeps a repetitive checkpoint value compressed*, in fewer bytes than the value |
| A checkpoint that does not decompress is `Damaged` | `checkpoints.feature`: *The store reports a log with such a checkpoint value as damaged* |
| Busy refusal, retry, reopened checkpoint | `compaction.feature`: the two scenarios of the first rule, and *A compaction that fails keeps the contents of the log*, which adds the rows and a record. *A compaction that succeeds keeps the contents of the log* is new |
| No wait for the busy timeout, which is restored after a refusal | Rust: `compaction_does_not_wait_for_the_busy_timeout_and_restores_it` |
| File size at least twice the value, then below a quarter | `compaction.feature`: *Compaction gives back the pages of a row that a checkpoint deletes*, which compares the database with its size before the row. That the database is larger with the row is a check in the binding of the `Given`. That the database stays large until the compaction left the scenario: the contract does not state it |
| The body in the files before and after compaction | `privacy-and-erasure.feature`: *A checkpoint discards a record that holds a body* and outline *A checkpoint … a row that holds a body*, which adds a deleted row. The presence of the body before the checkpoint is a check in the bindings of the `Given` steps |
| Two changes for one row; WAL within its limit | Rust: `a_checkpoint_writes_only_the_rows_it_names` |
| Version 17 refused by `open` | `supported-versions.feature`: *The store refuses to open a database of version 17* |
| Version 17 upgraded once with the caller's contents | `supported-versions.feature`: *The upgrade from version 17 gives the stored contents to the caller's upgrade and keeps what it returns* and *A second upgrade does not run the caller's upgrade* |
| Version 17 inspected | `supported-versions.feature`: *The store refuses to read the checkpoint state and records of a database of version 17* |
| A failed step leaves version 17, and a retry succeeds | `supported-versions.feature`: *The caller's upgrade fails in the step from version 17*; `backups.feature`: *The upgrade reuses the copy that a failed upgrade left* |
| Versions 18–29 read as they were, read without upgrade from 21 | `supported-versions.feature`: outlines *A reader reads a database of version …* and *The upgrade of a database of version … keeps its contents* |
| The backup of versions 18–29 | `backups.feature`: outline *The upgrade of a database of version … copies it under the suffix of that version* |
| The backup of version 17: version, mode, and original contents | `backups.feature`: *The copy holds the database of version 17 as it was before the upgrade*; the mode is *The copy of a database of version 17* under its own rule |
| The backup at a non-UTF-8 directory name | `backups.feature`: `@linux` scenario, not yet run on Linux |
| Unrelated backup and hard link refused, files unchanged | `backups.feature`: outline *The upgrade stops when … is at the copy path* |
| Stamped empty database, versions 16, 31, 99, a non-database file | `refused-versions.feature`: refusal outline, with 31 in place of 99 |
| An absent file has no version | `refused-versions.feature`: outline *A reader finds no version for …*, which adds an empty file |

### Daemon

[ADR 0043](adr/0043-daemon-behaviour-tests.md) starts with the public
offline authority and the journal. The feature runs the same
endorsement steps with either proposal as the first choice. Both proposals are
valid under the policy. A durable first vote makes the other fail.
[Feature](../crates/daemon/tests/features/migration/offline-vote.feature) ·
[Bindings](../crates/daemon/tests/migration.rs)

| Native observation | Current observation |
|---|---|
| Another writer cannot open the directory | The second open returns `AddrInUse` while the first authority holds its lock. |
| Wrong expected digest and missing pin prevent a vote | The pin is refused as untrusted, then the vote is refused for a missing durable pin. |
| Repeated pin and endorsement leave two journal records | The tail contains exactly the configured policy and first proposal's lock, with the expected source and voter. |
| Reopen and compaction preserve the first decision | Both reloads reject the competing vote and return the original vote byte for byte. The first signature verifies against the authenticated policy. |
| The full node refuses a blank checkpoint after replay | The retained Rust test loads the blank checkpoint into a fresh node, then checks the exact refusal on the node holding the replayed pin and lock. |
| Replacing the journal with a copy holds votes on both opens | The Unix scenario replaces the closed journal's file and reopens the same state directory twice. Both attempts fail with `SigningHeld`. The daemon reports the replayed hold over its local socket. After whole release and shutdown, the reopened offline authority signs a first vote. The unchanged-journal control also signs a first vote. |
| Abandonment needs a pin and survives compaction | The scenario checks the refusal before pinning, both vote refusals after abandonment, the committed record for both proposals, and the refusal after compaction. Retrying returns the same declaration and signature with an empty journal tail. |
| An independently authenticated policy cannot replace the first pin | The replacement has a valid digest for the same source. The first policy remains readable before and after reopening and still authorizes a vote. Pending reservations and a conflicting direct replay stay in Rust. |
| A bootstrap lock survives replay and compaction | The source replica refuses the competing approval after replay and produces a verifiable approval of the original. After compaction the offline authority refuses the conflicting pin and accepts the original. The native checkpoint test identifies the version 6 refusal exactly and encodes the same lock with version 7. |
| A signing hold keeps existing votes and blocks new votes | A portable scenario starts with a journaled hold. An otherwise eligible second source fails with `SigningHeld`. The locked source refuses a competing proposal, returns the original vote, and leaves exactly one vote lock in the journal. |
| A hold still allows pinning and abandonment | The authority pins after placing a hold, proves a new vote is held, and signs a verifiable abandonment. The journal contains the abandonment after close, and reopening returns the same signature. |
| Owner recovery retires an enrolled voter | An enrolled owner first signs a valid vote. The same vote returns `UnavailableSigner` after signed recovery is configured and again after reopening with the configuration removed. |

The bindings read the write-ahead log size before and after compaction
while the journal connection remains open. The logical checkpoint
and empty tail are checked separately. The scenarios observe recorded
state and replay after a response. The authority implementation sets
the ordering between the commit and the response.

The initial vote negative check requested a retry of the original
proposal while expecting a conflict. The conflict assertion reported a
successful vote. Skipping physical compaction after writing a checkpoint
failed the WAL truncation assertions.

The six offline migration patches cover false success on a different pin,
the loss of a checkpointed bootstrap lock, ignored journaled retirement,
an unrelated vote escaping a signing hold, and a hold incorrectly
blocking either policy pinning or abandonment.
Run all daemon patches with
`cargo xtask mutate airc-daemon crates/daemon/tests/mutations/*.patch`.
[Mutation patches](../crates/daemon/tests/mutations)

On macOS the native daemon baseline passed 61 tests with four ignored.
The offline migration feature now uses 200 lines of Gherkin and 637
lines of integration bindings, including its runner. Its target passed
12 scenarios and 149 steps in 0.71 seconds, excluding compilation. The
native timing for the same family was not recorded. The integration
bindings and the remaining native tests share the electorate and
bootstrap fixtures. The owner-contact and offline migration targets
share the signed owner enrollment and recovery fixture.

The signing marker feature replaces seven native tests. It uses journal
snapshots with real stored entries and reopens the database for each
check. The full check restores channel entries and holds. The offline
check restores a hold without channel replicas. The fixture verifies
the file identity and journal position independently of the marker
comparison. The marker cases passed 15 scenarios and 150 steps on macOS.
[Feature](../crates/daemon/tests/features/signing/marker.feature) ·
[Bindings](../crates/daemon/src/state/signing/behaviour.rs)

| Native observation | Current observation |
|---|---|
| First startup and an unchanged journal place no hold | The first check records the channel position. On reopen the check appends neither a hold nor a release record, and a new message advances the replayed journal. |
| An older journal or a different file places a hold | The outline compares both readers after an in-place rollback, a new file at either position, and a device-number change. In a moved and older file the full check reports `moved`. The offline check keeps the marked positions and uses the file identity. |
| A moved hold is kept on reopen without a second placement | The offline check commits the hold and updates the marker's inode. The following full check places no new hold, and the replayed hold refuses a message. |
| Releasing a channel allows writes there and preserves the rest of the hold | The released position lowers to the older journal. The second channel retains its recorded position and refuses writes. Whole release in a separate scenario lowers the marker and survives reopening. |
| Recorded positions advance and removed channels disappear | A second call to the writer advances a cached position after a committed message. A recording with no tracked channels clears the positions. |
| Startup refuses a newer marker | The refusal includes the file and both versions. The file retains its original bytes. |

The checker scenarios exercise marker comparison and the persisted
results. Production startup orders the journal append and the marker
write in the driver. The seven signing-marker mutation patches target
the device comparison, hold replay, marker version, offline position
retention, reason precedence, release lowering, and pruning untracked
positions.
[Mutation patches](../crates/daemon/tests/mutations)

The saved-state feature replaces nine native tests. It passed 28
scenarios and 212 steps on macOS in 0.32 seconds. Its 199 lines of
feature text use 389 lines of bindings. Each supported earlier version
has the same read-only, upgrade, private backup, and retry checks. The
original unversioned fixture is exercised byte for byte. Expected
values come from the input JSON and the file's empty defaults.
[Feature](../crates/daemon/tests/features/saved-state/upgrade.feature) ·
[Bindings](../crates/daemon/src/state/saved/behaviour.rs)

| Native observation | Current observation |
|---|---|
| Unversioned and versions 1–6 preserve their saved values | The original values and empty defaults match before and after upgrade. The on-disk version, backup bytes and modes, and unchanged retry output are checked in each row. |
| Helper cursor and notice, peer history, and peer pin round trip | Separate cases observe the completed upgrade before the next store. The helper's new positions and seen notice share one store and the primary's data remains intact. Each case reopens the file and checks its JSON. |
| Empty state creates no file before the first store | Read and prepare both leave the absent directory alone. The first store writes empty state in the current format without a backup. |
| Invalid state is refused exactly and stays on disk | Header cases cover missing JSON content, invalid version forms, duplicate fields, and a non-object root. Malformed cursor maps at every supported version return the correct path. A newer version with a changed cursor representation reports both versions. |
| Backup path already exists | A matching private backup keeps its bytes and modification time. A conflicting backup causes a refusal and both files keep their original bytes. |

Skipping the upgrade write failed at the current-version observation
in `upgrade.feature:17`. Decoding before checking the version failed
at the newer-version error observation in `upgrade.feature:127`.
The production code was restored for the complete test run.

The backup feature replaces the two native backup tests. Its destination
outlines check an absent path, an empty directory, a non-empty directory,
and a file. The result lists the copied files in order. The exact
directory inventory and byte comparisons verify that upgrade copies and
unrelated archive files stay out of the backup. The Unix mode checks
cover the files, the root, and the history directory. The empty-directory
fixture starts at mode 0755, and backup hardens it to 0700. A source
without keys leaves an absent destination alone.
[Feature](../crates/daemon/tests/features/backup/backup.feature) ·
[Bindings](../crates/daemon/tests/backup.rs)

The journal scenario checkpoints a node and commits a chat message with
the writer open. A main-database-only control has the checkpoint and
lacks the committed message. The actual backup has both. The source
commits another message before the copy is reopened, and the reopened
copy still has its original checkpoint and tail. The check also covers
the journal version and its private mode. Substituting a main-file-only
copy failed at the checkpoint and first-message observation in
`backup.feature:65`. The production copy was restored before the full
daemon suite. The 65-line feature passed six scenarios and 38 steps
on macOS in 0.26 seconds. Its integration target has 347 lines of bindings
and fixtures.

The owner contact migration replaces three native file tests and three
native integration tests. The file reader passed 18 examples and 100
steps. The owner contact history runner passed four examples and 55
steps through loopback sockets and the journal. Its route table shares
one step for watch and share routes, using the same terms as the
configuration file.
[File feature](../crates/daemon/tests/features/owner-contacts/configuration.feature) ·
[History feature](../crates/daemon/tests/features/owner-contacts/history.feature)

| Native observation | Current observation |
|---|---|
| A legacy token loads without a pin and the original bytes stay | The reader compares the owner and exact address in each route list and reads back the source bytes. |
| Version 1 refuses maps and version 2 reports the endpoint pin | Both route lists cover maps with and without pins. The version 2 check compares the endpoint ID and key. |
| Bad routes and newer files return the appropriate error | The file examples distinguish invalid address, key, mapping, and header. A malformed watch address in a file with signed enrollment and recovery preserves the owner-entry diagnostic. |
| A share without a local signing key cannot start or commit a pin | The offline check passes. Startup refuses before readiness, the probe checks the journal tail and checkpoint for the owner, and startup with the share removed commits the full history once. |
| A watcher learns recovery without joining a channel and reconnects | The watcher obtains the signed recovery, reopens the saved provider endpoint without hints, and starts with the journal pin. The peer list retains the configured route and the watcher negotiates hybrid key exchange. The journal contains the enrollment and recovery path in order. |
| A private route receives only owner traffic and stays out of discovery | Two datagrams and the daemon's sync observation are checked while the route is private. Discovery advertises an ordinary peer in the same fixture. The same contact receives a sync reply and the daemon records sync after adding it as an ordinary peer. |

Skipping the version 1 route check failed at the mapping refusal in
`configuration.feature:31`. Temporarily committing the pin during a
refused startup failed at the absent-pin observation in
`history.feature:19`. The production code was restored for the full
daemon suite.

The delegation adoption runner passed five scenarios and 39 steps.
Live adoption uses the local socket and checks the accepted chain and
contact across refusal and restart. Stopped adoption isolates
configuration, journal tail, and checkpoint evidence in separate
examples. Each refusal leaves the delegation path absent and journal
data unchanged. A former owner also tries to issue a new delegation
after recording its recovery. Moving the delegation write ahead of
verification failed the absent-file assertion in all three stopped
examples at `adoption.feature:33`. The original order was restored
before running the full daemon suite.
[Adoption feature](../crates/daemon/tests/features/identity/adoption.feature) ·
[Bindings](../crates/daemon/tests/owner_contacts/adoption.rs)

The program replacement feature replaces nine native tests with 27
scenarios and 84 steps. The file tables separate inputs from expected
outcomes, distinguishing when to validate, report absence, skip a
check, or clear an accepted replacement. Validation rows assert the
exact candidate identity and apply the given verdict. The version and
journal examples distinguish malformed output, an older build, an
unreadable journal, and accepted reports.
[Program feature](../crates/daemon/tests/features/program/replacement.feature) ·
[Bindings](../crates/daemon/src/program/behaviour.rs)

The Unix cases use temporary executables with checked arguments. A
metadata case isolates a change in the linked target's modification
time. Separate timeout cases verify that no compatibility check follows
a version timeout, and that the compatibility process has exited and
its journal copy is gone when validation reports a timeout. Normal
rehearsal cleanup, including preservation of an active copy, runs in
the runtime crate.
[Process bindings](../crates/daemon/src/program/behaviour/process.rs) ·
[Runtime journal tests](../crates/runtime/src/journal.rs)

The replacement scenarios pause the second executable in its version
probe, so a restart notice for the first executable can be observed
before the second completes. The first executable changes the file
during either probe. The runner observes the second version and path
when released, then observes a cleared notice when the original inode
returns.

A replacement that printed a readable journal report and exited
with status 5 passed validation before the change. The new scenario
reproduced that result. Validation now checks the exit status after
reading the report, preserving the detailed diagnostic from a
structured failure response.
[Validation](../crates/daemon/src/program.rs)

The program mutation patches exercise candidate stability, rejected
identity caching, disappearance, modification time, version and journal
eligibility, exit status, timeout cleanup, stale acceptance, and
clearing a restart notice after a revert.
[Mutation patches](../crates/daemon/tests/mutations)

The helper-key case preserves the original atomic-replacement failure
test. After a directory blocks the write, the live store drops the
requested helper while a separate reopened store still decrypts both
original key pairs. Retrying on the live store persists the removal
and another reopen decrypts the remaining helper's keys.
[Helper-key feature](../crates/daemon/tests/features/helpers/removal.feature) ·
[Bindings](../crates/daemon/src/state/subs/behaviour.rs)

The status outline fixes the reader clock to test the exact expiry
boundary and the difference between a clear and text-only or emoji-only
status. The real socket cases read the local profile and the status list
of two genuinely joined channels. They observe published status before
and after restart, then confirm removal after clear or expiry. The
expiry case starts with a persistent status, replaces it, and verifies
that expiry leaves both views empty. Restart observations cover
persistence across a graceful shutdown.
[Clock feature](../crates/daemon/tests/features/profile/status.feature) ·
[Socket feature](../crates/daemon/tests/features/local-requests/profile-status.feature)

The helper authority scenarios keep one bound local connection per
case. Successful read and forward requests use the admitted group.
A primary lookup establishes that two groups share a name, and the
helper resolves that name within its own scope. The cases check both
operand directions of an out-of-scope forward, an unchanged destination
after each refusal, and refusal of daemon-wide operations. After a
refused identity override, both the status and a protected request
confirm that the same connection retains helper authority.
[Authority feature](../crates/daemon/tests/features/local-requests/helper-authority.feature) ·
[Socket bindings](../crates/daemon/tests/local_requests/authority.rs)

The nine mutation patches exercise a lost pending removal, the expiry
boundary and both status projections, each operand of a forward,
global profile access, actor overrides, and name ambiguity outside the
helper's group.
[Mutation patches](../crates/daemon/tests/mutations)

The local socket wait scenarios read back each unrelated stream
message before checking that the waiting read remains pending. A
matching message returns the expected ID and next position. The inbox
cases use separate helper inboxes, compare the changed revision with a
fresh read, check the requested timeout, and observe the bound socket
closing on revocation. A writer helper waits through an ordinary post
that the primary identity has read back. A message addressed to the
helper then completes the wait. A fresh read of the helper's
[inbox](daemon.md#addressed-inbox) must return exactly that message,
its channel, and the revision from the wait, with no further page.
This example uses the same helper admission and message operations
as the forwarding examples.

At the 64-connection limit, a reserved socket can read status and gets a
retryable refusal for an ordinary request. Disconnecting a waiting client
lets the same request succeed while the other waits remain pending.
The socket tests cannot detect an unrelated notification that rechecks
a query without sending a reply. The native watch test checks which
subscription keys receive notifications.
[Wait feature](../crates/daemon/tests/features/local-requests/wait.feature) ·
[Native watch test](../crates/daemon/src/server/waiting.rs)

Before the writer helper example, the daemon wait runner passed seven
scenarios and 63 steps in 2.38 seconds on macOS, excluding compilation.
With the writer helper, the runner passed eight scenarios and 73 steps
on macOS. The wait assertions caught all seven mutations. They change
the stream query or notification key,
the reader notification key, the reported revision change, the timeout,
the reserved request list, and disconnect handling.
[Mutation patches](../crates/daemon/tests/mutations) ·
[Daemon step catalog](../crates/daemon/tests/features/step_catalog.md)

### State

[ADR 0044](adr/0044-state-behaviour-tests.md) starts with publishing and
reusing the private backup of a versioned state file. The second case
uses the same upgrade and observation steps with a conflicting file at
the backup path. The refusal identifies that path with `AlreadyExists`.
The file at the backup path and the original state bytes both survive.
[Backup feature](../crates/state/tests/features/upgrade/backups.feature) ·
[Bindings](../crates/state/tests/behaviour/backups.rs)

The backup feature has 39 lines and the integration bindings have
211 lines, including the runner. The two native backup tests from
`02baa8c` ran in 0.07 seconds on macOS. The feature runner passed
six scenarios and 33 steps in 0.18 seconds on the same host, including a
directory, a group-readable file, and a symbolic link at the backup path. A private matching copy keeps its contents and
modification time across retry. The file-creation scenarios preserve
the complete binary record and verify that the refused replacement
leaves no extra files. The dangling-link case checks the link's stored
target and observes that the target remains absent.
[File creation](../crates/state/tests/features/files/creation.feature)

| Native observation | Current observation |
|---|---|
| A missing or empty source without keys, a missing or empty destination, an occupied destination, and the same path | The relocation scenarios check the result and the files in both locations, including an unrelated file at the destination. Repeating the request after a successful move leaves the same keys and saved state at the new location. |
| A running daemon prevents a move | The relocation scenario checks both paths in the refusal, then stops the listener and retries. The fixture uses `daemon.lock` on Windows. The macOS run exercises the socket branch. |
| The platform directory and the parent of a relative file | Two native Rust checks compare the host's state base and flush the parent of a bare filename. |
| Default values, each settings form, and validation diagnostics | The reading feature compares the complete configuration, including a block relay list with direct paths disabled. The absent file leaves the directory absent after a confirmed read or open. |
| Settings round trip and serialized list form | The saving feature varies the network options, checks the literal version and list prefix, and observes that switching a relay-only configuration to direct-only keeps name advertising enabled until the operator changes it. |
| A current file is not rewritten and a future version is refused | Opening a current file preserves the original CRLF and comment. Reading, opening, or saving against a newer file reports the found and supported versions and preserves its bytes. |
| An older file reads without writes and opens with a backup | The upgrade feature checks the version 3 header, name advertisement, the default retry ceiling, original bytes at `daemon.yaml.v1` or `daemon.yaml.v2`, and a successful read after upgrade. A version 1 file specifying `advertise_name` fails before backup creation. |
| Relay options, URL recognition, and unusual saved relay addresses | The relay feature checks replacements without changing the other routing setting, the direct-path reset for no relay, and URL forms. The reading feature loads the legacy address and reports it as the only unusual address. |

[Relocation feature](../crates/state/tests/features/directory/relocation.feature) ·
[Settings features](../crates/state/tests/features/settings) ·
[State step catalog](../crates/state/tests/features/step_catalog.md)

The original reader accepted a version 1 file containing `advertise_name`.
The new refusal case failed when the read succeeded. The upgrade now marks
the unsupported option for decoding to report, using the same mechanism
as the owner-contact format migration. Older files without the option
still upgrade without key changes. The retained mutations cover private
backup creation and reuse, path collisions, relocation, settings
versions, and relay handling. All 15 patches failed at the corresponding
observation. The four runners passed 73 scenarios and 279 steps on macOS.
[Mutation patches](../crates/state/tests/mutations)

### Runtime

The first family covers FIFO admission, reuse of a single freed place,
a zero limit, timeout, and clearing a queue with an active send. The
one-place scenario reuses the two-place scenario's steps. A paused
clock and transport acknowledgements give distinct observations of
admission, completion, and cancellation. The original outbox test
moved to this feature. The original journal migration ran 55 scenarios.
With introductions, later versions and mixed driver batches, the journal
runner passed 108 scenarios and 626 steps on macOS. A failure on the
second insert leaves only a previous renewal after reopening. A cutoff
between two chats restores both in order with no tail.
[Journal evidence](adr/0045-runtime-behaviour-tests.md#journal-evidence)
records the assertion map, backed by 236 feature lines and 864 binding
lines. The additional rehearsal rows reuse the lock and directory
observations. Before migration the Runtime library took 2.00 s locally. The combined integration target took 15.14 s including a real compaction retry delay.
[Outbox feature](../crates/runtime/tests/features/outbox/admission.feature) ·
[ADR 0045 evidence](adr/0045-runtime-behaviour-tests.md#outbox-evidence)

### Crypto

[ADR 0053](adr/0053-proto-and-crypto-behaviour-tests.md) moves the ten
Classic, registry and display tests and six hybrid tests to 40 scenarios.
The suite rows reuse the signing, KEM and encryption steps. The RFC and
X-Wing fixtures remain independent inputs. The generated scalar check,
export tool and measurements stay in Rust.
The original six features had 160 lines and the bindings 378. The new runner took
0.74 s locally. The baseline unit tests took 0.01 s and the hybrid
target included the generated scalar check.

The two native [fingerprint](../crates/crypto/tests/features/keys/fingerprints.feature)
tests became five examples. For bytes 0 through 31, an independent
Python SHA-384 calculation reproduced all three suite-tagged peer
fingerprints and the invitation and contact verifiers. Each field,
including the domain, has a big-endian 64-bit length prefix. The suite
is a big-endian 16-bit field. Both compact cases check redacted debug
output. The Crypto runner passed 45 scenarios and 133 steps on macOS.

**Mutation limit.** The generated removal of `CompactSecret::drop`
survived. The implementation calls `zeroize` there. A safe public
interface cannot observe the bytes of a value after destruction.
Review that call when changing the representation. The verifier and
debug checks establish no guarantee about erasure after drop.

### Protocol

[ADR 0053](adr/0053-proto-and-crypto-behaviour-tests.md), started on
2026-12-10 with body validation. Nine envelope tests and both
commitment tests have moved. Twelve signing scenarios cover strict
decoding, sender and receiver agreement, peeking, retry keys, author,
domain, suite and tampering. Nine commitment rows preserve the existing
Classic pins and record the current bytes for two more suites with
the same synthetic inputs. These new pins detect drift within this
implementation. Wrong expectations reported `Crypto(InvalidSignature)`
at `signing.feature:27` and the computed digest at `pinned.feature:8`.
The 65 new feature lines use 243 lines of bindings. The local behaviour
target went from 2.26 s to 2.61 s.

Six more native tests moved to 47 scenarios covering addressing, span
boundaries, profiles and delegation. The existing message-size outline
also covers the oversized text assertion. The new cases check ordered
overlap, mismatched avatar formats and both sides of the chain limit.
The [introduction scenarios](adr/0078-private-references-and-introductions.md#verification)
are separate from the migration.

The four revision tests, two hybrid tests and two sealing and wrap tests
from `protocol.rs` became 21 scenarios. [Revisions](../crates/proto/tests/features/content/revisions.feature)
check detached header signatures and IDs, changed ciphertext, forks,
both inclusive edit boundaries, stream and author, a missing or different
retraction target and the reason byte limit. [Sealing](../crates/proto/tests/features/keys/sealing.feature)
checks chain, key and position, wrap context, both ends of an
encapsulation and the largest hybrid update. All three suites exercise
detachment and wrapping. The Protocol runner passed 488 scenarios and
1,839 steps on macOS.

Seven native wire tests from `protocol.rs` became
[sync datagram scenarios](../crates/proto/tests/features/wire/sync.feature).
They check that the default writer emits sync 11, keep round trips of
envelope batches, forks, and summaries at sync 9 to 11, and cover the
sync 9 loss of bare positions, refusal of an empty datagram
and of a version this build does not read, payload cut and join, keyless
batches, run signatures, batch bounds named from `limits.rs`, and the
sync 11 summary fingerprint size. The fetch round trip uses the same
steps. `the_sync_9_mirror_follows_the_sync_tag` stays in Rust: a byte
layout check against an internal tag. The unsupported-version mutation
checks that the rejection scenarios can detect a wrong decoder decision.

The 20 native tests of `migration.rs` became 112 scenarios in
[`migration/`](../crates/proto/tests/features/migration), eight features
that the tag `migration` selects. The benchmark
`benchmark_largest_migration_evidence` stays in Rust: measurement. The
obligations come from [Migration](identity-recovery.md),
[Succession](succession.md) and the rustdoc of `airc_proto::migration`
and `airc_proto::owner`.

| Native test | Now |
|---|---|
| `mixed_suite_certificate_round_trips_with_subset_independent_id` | `certificates.feature`, first rule; the round trip and the next version are rows of `files.feature` |
| `a_partition_cannot_certify_competing_cutoffs_with_one_double_voter` | `certificates.feature`, first rule |
| `signatures_cannot_be_moved_to_a_different_history_or_successor` | `certificates.feature`, *A vote is for one proposal* |
| `policy_cannot_reduce_the_quorum_duplicate_owners_or_replace_the_pin` | `policies.feature`; the pin is in `certificates.feature`, *The pinned policy authorizes a cutover* |
| `a_direct_cutover_requires_both_contacts` | `certificates.feature`, *A direct cutover needs the votes of both contacts*; the threshold of 1 is a row of `policies.feature` |
| `a_peer_without_the_successor_suite_can_authenticate_the_cutover` | `certificates.feature`, *A replica can verify a cutover to a suite that it does not have* |
| `an_oversized_certificate_cannot_be_constructed_or_decoded`, `decoding_internal_fields_does_not_bypass_portable_vote_order` | `certificates.feature`, last rule |
| `migration_history_commits_to_a_canonical_source_and_exact_heads`, `direct_migration_history_allows_an_empty_cut_and_limits_the_author_count` | `history.feature`; the next version and an added byte are rows of `files.feature` |
| `migration_history_v1_matches_an_independently_encoded_fixture` | `history.feature`, *The version 1 file does not change*. The file is `tests/fixtures/migration-history-v1.bin` |
| `bootstrap_approvals_bind_the_source_policy_and_each_original_anchor`, `bootstrap_rejects_unbounded_counts_before_reading_entries`, `bootstrap_decode_rejects_noncanonical_electorates` | `bootstrap.feature`; the round trip is a row of `files.feature` |
| `migration_roster_commits_to_a_canonical_successor_and_seats`, `a_direct_successor_roster_seats_the_two_parties_its_id_names` | `rosters.feature`; the round trip and the next version are rows of `files.feature` |
| `a_history_archive_seals_its_keys_to_one_kem_key_and_checks_its_envelopes`, `a_history_manifest_binds_its_parts_and_refuses_other_versions` | `archives.feature`; other versions and an added byte are rows of `files.feature` |
| `policy_proposal_and_vote_files_round_trip_and_refuse_other_versions` | `files.feature` |
| `an_owner_statement_file_carries_its_path_and_asks_only_its_signers` | `owner-statements.feature`; the round trip and the next version are rows of `files.feature` |

- **Exact refusals.** Most native tests accepted any error. Each scenario
  states the reason.
- **Gaps closed.** Each of the 12 file formats refuses version 0, an
  empty file and an added byte. The native tests offered version 0 to
  none. A part with the right source and index and other entries is
  refused by its commitment. A policy refuses a threshold above the number
  of voters and a direct channel with three voters.
- **Second case.** *One contact cannot certify the cutover* and the rows
  of each outline use only the steps of their first scenario.
- **Failure output.** The expected position 131 failed at
  `tests/features/migration/history.feature:34:7`, matched at
  `tests/behaviour/migration_evidence.rs`, with `left: 130` and
  `right: 131`. An empty tag selection failed.
- **Mutations.** 13 [patches](../crates/proto/tests/mutations) each remove
  one rule: the fault bound, the threshold, repeated votes, the pin, a
  linked suite that is not present, a missing anchor, the order of
  authors, the successor ID, a repeated identity, an entry of another
  group, a part commitment, the format version, and the signers of a
  statement. Each made at least one migration scenario fail.
- **Limits.** The native file test also gave each policy, proposal and
  vote file of version 2 to the readers of the other two. That check
  does not have a scenario: a reader refuses the version byte before it
  reads the rest. The scenario for the secret epoch key searches the file
  for the whole key and cannot find a part of it. No scenario covers the
  files for abandonment, unlock, successor activation or lists of
  approvals.
- **Size and time.** The features have 549 lines and the bindings
  1,682. The native tests had about 1,070 lines without the benchmark. On the
  same Linux host the migration scenarios took 4.8 s, and the
  20 native tests took 0.4 s.

Twelve of the 19 native tests that were left in `protocol.rs` became
scenarios for [envelopes](../crates/proto/tests/features/envelope) and
[channels](../crates/proto/tests/features/channel). The tags `envelope`
and `channel` select these features, and the signing and run features
keep their own tags. The obligations come from [Envelope](protocol.md#envelope),
[Encoding](protocol.md#encoding), [Bodies](protocol.md#bodies),
[Channels](protocol.md#channels) and the rustdoc of `airc_proto::Envelope`
and `airc_proto::ForgeLink`.

| Native test | Now |
|---|---|
| `log_position_rules` | `envelope/header.feature`, the rules for the previous entry, the previous control entry and the parents |
| `auth_is_required_exactly_outside_direct_channels_and_genesis` | `envelope/header.feature`, *A group channel entry has ACL references, and a genesis and a direct channel entry have none* |
| `sub_channel_tag_is_signed_and_limited_to_group_content` | `envelope/header.feature`, *Only content of a group channel can be in a sub-channel*; a reference of another suite is a row of the suite rule |
| `genesis_must_match_channel_and_author` | `envelope/header.feature`, last rule |
| `only_acl_operations_travel_unencrypted` | `envelope/bodies.feature`; a key request in a sub-channel is a row of `envelope/header.feature` |
| `membership_and_cards_are_control_entries` | `envelope/bodies.feature`, first rule |
| `demotions_use_version_18_and_keep_earlier_envelopes_compatible` | `envelope/versions.feature` |
| `forwards_keep_their_version_and_chat_moves_to_version_21` | `envelope/versions.feature`; a source of another suite was already in `body/messages.feature`, and the text of a forward is a row of `content/targets.feature` |
| `forge_settings_take_envelope_version_20_and_plain_addresses` | The versions are in `envelope/versions.feature`, the addresses in `channel/forge.feature`, and the repositories in `body/sub-channels.feature` and `channel/forge.feature` |
| `group_channel_id_is_idempotent_in_the_genesis` | `channel/identity.feature`, first rule |
| `direct_channel_is_symmetric_and_has_no_acl` | `channel/identity.feature`; the refused operations are in `body/membership.feature` and the addressing in `content/targets.feature` |
| `key_carrying_operations_are_checked_without_state` | The first epoch is in `body/genesis.feature`, the removal and the direct channel in `body/membership.feature` |

- **Bodies.** The version and the header steps take a body from the
  steps of `body/`, so a row names a body and not its fields. Eight
  bodies, the form of the recipients of a key update, and the recipients
  of a first epoch were added to `tests/behaviour/body.rs`.
- **Author and reader.** The author seals and signs the entry, and a
  reader opens the envelope, opens the body and checks it against the
  version. When the author is refused, a reader must refuse the entry
  made without the checks of the author, for the same reason. A key
  update whose recipients have the form of another version is the
  exception: the author states the reason, and a reader cannot decode the
  entry. Its scenarios state both.
- **Gaps closed.** The version table has rows for history keys at version
  19, for each body that this build writes in versions 21 and 23, and for
  a version below the oldest. Each control body has a row. The first
  epoch, each operation that a direct channel refuses, the order and
  number of ACL references, the number of parents, and a genesis after log
  position 0 had few cases or none. A forge address and a forge
  repository are accepted at the size limit and refused above it. The
  forge setting of a sub-channel has rows.
- **Failure output.** Version 20 for a message failed at
  `tests/features/envelope/versions.feature:16:7` with `left: 21` and `right: 20`. An empty tag selection
  failed.
- **Mutations.** 13 [patches](../crates/proto/tests/mutations) each
  remove or change one rule: the order of parents, the previous entry as a
  parent, the presence of ACL references, a control entry in a
  sub-channel, an unsealed body, a key request in a direct channel, an
  operator grant in version 15, the bodies of version 18, the kind of a
  status, the order of the members in a direct channel ID, a genesis for
  another channel, the observers of the first epoch, and user information
  in a forge address. Each made at least one scenario fail.
- **Limits.** A clear body in version 23 other than a channel policy has
  no row: a reader refuses its signature before it checks the body. The
  rustdoc of `Envelope::addresses` states that each entry of the other
  member of a direct channel addresses the reader. The code excludes a
  body without text, such as a reaction. The scenarios state only the
  bodies with text.
- **Size and time.** The five new features have 635 lines and the two new
  bindings 331. The 12 native tests and their helpers had 660 lines. On
  the same Linux host the scenarios with the tags `envelope` and
  `channel` took 4.3 s.

Seven native tests remain in `protocol.rs`: the largest post-quantum
bodies, a grant with a delegation chain, the size and the wraps of a
version 22 key update, the bytes of a role, two encodings, and the
introduction frames. The tests in `crates/proto/src` also remain.

- **First family.** `tests/features/body/`: the stateless rules of the
  bodies, in eight features with 63 rules and 336 scenarios. A
  `cargo-mutants` run on `body/validate.rs` and `limits.rs` chose it:
  the crate's tests missed 146 of 248 mutants, because no test offered
  an invalid body of these kinds
  ([ADR 0054](adr/0054-mutation-testing.md#verification)).
- **Step language.** Eight steps bind every body scenario, and one
  more states a quorum threshold. `Given <body> in
  a group channel` names a body that the protocol accepts. `And its
  <field> is <value>` sets a field, `And it has <count> <items>` gives
  it a number of items, and `And its <field> has <count> bytes` gives a
  field a size. `When the author writes the body` writes it, and three
  `Then` steps state the outcome. The forms of a value and of a count
  are in the documentation of `tests/behaviour/body.rs`: numbered
  identities and messages in ascending order, `of another suite`, a
  channel, a quoted text, a number, `the longest + 1` for the limit of
  the field, and `the most` or `1 more than the most` for the limit of
  the items.
- **Author and reader.** The author writes with the public interface: a
  membership operation and a sealed body are signed in an envelope and
  verified; every other body is sealed for its log position and opened
  again. When the author is refused, the binding makes the entry
  without the author's checks, signed or sealed as the documents state,
  and a reader must refuse it for the same reason. Each feature states
  this in its description.
- **Contract sentences added.** Public doc comments now state rules that
  the code enforced and no document stated: the index and size of an
  attachment piece, observers without the creator, the mailbox
  endpoint, a contract name and token that are not empty, the number of
  slots, the last log position of an `EntryRef`, one target or more in
  a sub-channel mention notice, the source and cutover of history keys,
  and the characters of a sub-channel name. `docs/protocol.md` now
  states that a rekey in a direct channel starts an epoch, and that
  each attachment piece but the last has the piece size.
- **Limits.** No scenario states the value of a limit. A scenario
  states a boundary by name, or a relation: a piece of the piece size
  goes in one entry, and each default is in the range that a channel
  may set. No scenario depends on elapsed time or storage space.
- **Generated mutants.** After the first features, `body/validate.rs`
  has no missed mutant. `limits.rs` has 51, each a changed value of one
  of 27 constants. 45 are values of arbitrary limits and stay missed:
  only a test that repeats the literal can catch them. 6 change a
  constant that is derived from others
  (`MAX_OWNER_STATEMENT_FILE_BYTES`, `MAX_OWNER_ENDORSEMENTS`); the
  relation is an obligation of owner records and belongs to their
  features. A run that added `quorum.rs`, `subchannel.rs`, and
  `rotation.rs` missed 20 more: 10 in `Threshold::required`, 8 in the
  validity of a seat rotation consent, 1 in a quorum statement, and 1
  in forge repository paths. Each has scenarios now, and the run
  with them misses only the 51 in `limits.rs`.
- **Not covered.**
  - Canonical encoding has not moved.
  - A list of recipients, dependents, or observers that is out of
    order in a key update: the binding sorts the wraps, so a scenario
    states only a recipient that appears two times.
  - The statements of quorum evidence and of a certificate piece are
    valid statements of the author. No scenario offers a statement of
    another suite or of another channel.

### Mailbox

[ADR 0049](adr/0049-mailbox-behaviour-tests.md), started on 2026-12-19
with offline delivery and completed for its 10 tests on 2026-12-22.

- **Native baseline.** At `8a7d0ea2` on Linux with Rust 1.100.1,
  `cargo test --locked -p airc-mailbox` passed 5 tests in 0.06 s.
  `cargo test --locked -p airc-cli --test cli mailbox` passed 9 tests and
  ignored 4 in 22.21 s.
- **Classification.** All 10 tests of the ADR are scenarios. The metrics
  exporter test, 3 later process tests, and the 4 ignored process tests
  stay in Rust. The ADR does not classify them.
- **Features.** `offline-delivery.feature`, `status.feature`,
  `storage-ceiling.feature`, `compaction.feature` and
  `retraction.feature` under `crates/cli/tests/features/mailbox/`;
  `channels/retention.feature` beside them;
  `crates/mailbox/tests/features/ceiling.feature`, whose bindings run in
  `src/storage/behaviour.rs`.
- **Second case.** *A restarted mailbox keeps a stored message while both
  members are offline* uses only the steps of the first scenario.
- **New cases.** One byte below the ceiling, exactly nine tenths of it,
  and the write-ahead log in the measured size. Status files that are
  malformed or of version 0. Key files of version 0, endpoint keys of
  another version, and empty keys. `mailbox run` refuses a key file of
  another version, and a refusal leaves the file as it was. A stalled
  mailbox stores a revocation, a role change, and a mailbox
  authorization. A retracted message keeps its header.
- **Mutations.** Three patches in `crates/mailbox/tests/mutations` and
  eight in `crates/cli/tests/mutations` each failed at the `Then` that
  states the rule, with two exceptions. *Replaces a key file of another
  version* also makes `mailbox run` start, so those rows fail at the
  30-second limit of the command. *Stores at the maximum* also fails the
  `Given` that makes a stall. Each CLI patch ran with the tag of its
  feature.
- **Failure output.** The expected held entry `"Wrong report"` failed at
  `tests/features/mailbox/storage-ceiling.feature:36:7`, matched at
  `tests/cli/behaviour/gherkin/mailbox.rs`, with the messages of the
  scenario and `expected "Wrong report"`. A kept body reports
  `it has the header and the body`. With `--all` in place of the retention
  time, `channels/retention.feature:43:7` failed because Bob reads
  "Earlier report".
- **Limits.** *The mailbox does not store … in 5 seconds* cannot detect a
  mailbox that stores the message later. The erasure step cannot find a
  part of a ciphertext shorter than 16 bytes. The retention scenario
  checks that Bob reads the later message and not the earlier one; the
  native test compared the full list. The compaction scenario is tagged
  `@unix`, because the fixture kills the mailbox on other hosts.
- **Product fix.** The [mailbox reference](mailbox.md#mailbox-state-directory)
  says that a file of another version is refused and the mailbox does not
  start. `mailbox run` replaced a status file of another version with
  version 1. It now refuses the file and leaves it as it was; the status
  file rows of `status.feature` state this for `mailbox run`.
- **Size.** The features have 386 lines and the bindings have 1,103,
  offline delivery included. The migration removed about 420 lines of Rust tests.
- **Run time.** By tag: status 2.62 s, storage ceiling 23.47 s,
  compaction 1.80 s, retraction 5.33 s, peer authentication 7.08 s,
  retention 2.92 s. The `cli` target passed 120 tests in 120.45 s, with
  87 scenarios and 811 steps in its runner.

| Native assertion | Now |
|---|---|
| Members offline in turn exchange messages across a restart that keeps the endpoint, with no `keys.json` | `offline-delivery.feature`, first rule |
| Status before the first run reports a suite `0003` key, not running, 0 bytes, in text and plain output | `status.feature`: *The operator reads the keys two times* and *A mailbox that never ran* |
| Members who require peer authentication pin the key, report `authenticated` with that key, and exchange messages across a restart that keeps the endpoint and the key; status reports `running` | `offline-delivery.feature`: *Members who pin the mailbox key* |
| Keys are created once, read back, of suite `0003`, with format version 1 | `status.feature`, first rule |
| A key file of another version or length is refused | `status.feature`, third rule |
| A status file of another version is refused; an absent one gives no ceiling | `status.feature`, fourth rule and *A mailbox that never ran* |
| The ceiling stalls at the maximum, resumes below nine tenths, and records both | `ceiling.feature` |
| A stalled mailbox refuses new entries of two groups, serves a held entry, logs the warning, and stores the refused entries after a restart | `storage-ceiling.feature`: *Members of two channels use a stalled mailbox* |
| A stalled mailbox stores a retraction and a grant | `storage-ceiling.feature`: control-entry outline |
| Status and metrics report the ceiling, the stall, and the first commit; metrics name no channel and no address | `storage-ceiling.feature`: *The operator reads the storage state* |
| Busy compaction is logged; the checkpoint and the message stay | `compaction.feature` |
| A retracted body leaves the database and its write-ahead log | `retraction.feature` |
| Retention keeps the grant epoch across a restart, and a fetched message at position 0 does not enter history | `channels/retention.feature` |

### Local API

[ADR 0051](adr/0051-api-behaviour-tests.md), started on 2026-12-19 with
invitation tokens. A native test stays until each of its assertions is
mapped.

- **Native baseline.** At `44855deb`, `cargo test --locked -p airc-api`
  passed 55 tests and ignored 2, on Linux with Rust 1.100.1. The library
  target passed 53 tests in 1.21 s.
- **Classification.** The two invitation tests of `src/text.rs` stay in
  Rust. Their encoding and parse-back observations of versions 1, 2, and 3
  are also rows of `text/invitation.feature`. The other library tests and
  the representation tests stay for later families. The retained process
  test of ADR 0051 is unchanged.
- **First family.** `text/invitation.feature`: an invitation of version 1,
  2, or 3 keeps its encoding and parses back. The Examples rows hold the
  literal tokens. A second case, using the same parse step, refuses a
  version 2 token whose peer authentication key is of another suite.
- **Assertion map.**
  - Version 1 encoding and parse-back of
    `an_invitation_keeps_its_encoding_and_parses_back`: the version 1 row.
  - Version 2 encoding and parse-back of that test: the version 2 row.
  - Version 3 encoding and parse-back of
    `an_invitation_of_version_3_carries_the_inviter_s_name`: the version 3
    row.
  - A peer authentication key of another suite is refused: the refusal
    scenario.
  - Still only in the native tests: `parse_peer_auth_key` of a hybrid key
    and of the same bytes under another suite; a version 3 layout with
    version byte 2, or a version 2 layout with version byte 3; a name
    without a peer authentication key left out of the written token; a
    rewritten version 3 token without its name equals the version 2 token;
    a broken name signature; a name signed by another identity.
- **Failure output.** Changing the last digit of the version 1 token
  failed at `tests/features/text/invitation.feature:21:7`, matched at
  `tests/behaviour.rs`, with `left` the written token ending in `bc31`
  and `right` the expected token ending in `bc30`. An empty tag selection
  failed with `no scenario matches AIRC_API_SCENARIO=no-such-tag`.
- **Limits.** The scenarios do not check the invitation secret in
  isolation: parse-back compares the whole invitation. Compact invitations
  stay in `src/text/compact.rs`.
- **Size.** The feature has 37 lines. The bindings and runner have 126
  lines. The two native invitation tests remain.
- **Run time.** The behaviour target passed 4 scenarios and 14 steps in
  0.06 s. After the family, `cargo test --locked -p airc-api` passed 56
  tests and ignored 3.

#### Peer address and contact tokens

Written on 2026-12-22, from `8a7d0ea`.

- **Obligations.** The rustdoc of `src/text.rs` and the
  [text forms](daemon.md#text-forms): a token is a prefix and the canonical
  encoding of its value; a contact token parses as one version only; a name
  that another identity signed, or whose signature does not verify, is
  refused.
- **Families.** `text/peer-address.feature` has 4 parse-back rows and 7
  refusal rows. `text/contact.feature` has 2 parse-back rows and 3 refusal
  rows. The refusal rows of the peer address close a gap that ADR 0051
  lists.
- **Assertion map.** The two native tests are removed.
  - `a_peer_address_keeps_its_encoding_and_parses_back`: the row with a
    relay URL and two socket addresses.
  - `a_contact_token_of_version_1_parses_unchanged_and_version_2_round_trips`:
    the encodings and the parse-back are the rows of version 1 and 2. The
    broken name, the name of another identity, and version byte 3 are the
    refusal rows. The binding compares `contact` with `named_contact`
    without a name. The check that `is_token` accepts a contact token moved
    to `every_token_written_has_a_listed_prefix_and_the_shape_of_a_token`.
- **Shared steps.** The steps that write, compare, parse, and refuse a
  token name the kind of value. The invitation feature is unchanged. The
  runner has 8 matchers.
- **Token source.** The peer address tokens come from a separate Python
  encoder, not from the crate. The contact parse-back tokens record the
  current bytes. The contact refusal tokens change one field of the
  version 2 token.
- **Mutations.** The scenarios fail under each of the 4
  [mutations](../crates/api/tests/mutations). Two of them also fail a
  retained native invitation test, because invitations and contacts use one
  name check.
- **Failure output.** Changing the last digit of the version 1 token failed
  at `tests/features/text/contact.feature:20:7`, matched at
  `tests/behaviour.rs`, with the written and the expected token.
- **Limits.** The delegation chain of each contact is empty, as in the
  native test. No row states whether a reader accepts uppercase
  hexadecimal, because the contract of a token does not.
- **Size.** The two features have 87 lines. The bindings and runner have
  228 lines for the three token families.
- **Run time.** The behaviour target passed 20 scenarios and 58 steps in
  0.12 s.

## Native baselines

The baselines below use the existing Rust tests at `2063a5d`, with
default crate features on macOS. These counts establish the reference
suite before migration.

| Crate | Passed | Ignored |
|---|---:|---:|
| `airc-store` | 18 | 0 |
| `airc-keys` | 11 | 0 |
| `airc-daemon` | 55 | 4 |
| `airc-state` | 16 | 0 |
| `airc-runtime` | 10 | 2 |
| `airc-gui` | 167 | 3 |

`airc-store` has 19 tests; `a_backup_uses_the_exact_unix_path` runs
only on Linux.

The concurrent run failed
`connected_button_switches_local_daemons_and_keeps_their_drafts_separate`.
The complete GUI baseline passed on a serial rerun. The test shell used
a soft file descriptor limit of 4096 for the daemon fixtures. Whether
the failure is a flaky test or a resource limit is not established.
ADR 0046 requires it to be resolved before its migration uses this baseline.
[Daemon window tests](../crates/gui/src/app/tests/daemon_window.rs)

### MCP

[ADR 0048](adr/0048-mcp-behaviour-tests.md) starts with the protocol
over stdio. The native baseline at `44855deb` passed
`the_server_follows_the_protocol` in 0.10 s, the full `mcp` target
(48 passed, 2 ignored) in 51.41 s, and `airc-mcp` (8 passed) in 0.02 s
on Linux, excluding compilation.

- **First family.** `protocol.feature` covers initialization, ping,
  JSON-RPC errors by method and code, a malformed line followed by a
  ping, version negotiation, excluded tools, argument refusals, the
  missing daemon, and exit status. Each request is named, and the
  binding matches the answer by JSON-RPC ID. The `tools/list` snapshot
  stays in the native test. The tool-name list and schema loop stay
  there until a later family removes them.
- **Second case.** *An unanswered notification leaves the stream in
  step* uses the ping steps of the first family.
- **Native test.** `the_server_follows_the_protocol` stays until every
  assertion is mapped. Participants, refusals, provenance, waits,
  helpers, and coordination stay native.
- **Failure output.** A wrong expected JSON-RPC code failed at
  `tests/features/mcp/protocol.feature:57:7` with request `R1` and
  actual code `-32602`. A tag that no scenario carries failed with
  `no scenario matches AIRC_MCP_SCENARIO=missing_tag`.
  The feature has 135 lines and the bindings 380 lines, including the
  runner. The native protocol test is 212 lines and still holds the
  snapshot. The protocol scenarios passed 22 scenarios and 131 steps in
  0.82 s. The full `mcp` target then passed 49 tests with 3 ignored in
  50.71 s.
- **Assertion map.** Initialization, ping, JSON-RPC errors, malformed
  lines, version negotiation, excluded tools, argument refusals, the
  missing daemon, the path-free error, the empty resource list, the
  cancelled notification, and exit status map to `protocol.feature`.
  The snapshot stays native.

[Feature](../crates/cli/tests/features/mcp/protocol.feature) ·
[Bindings](../crates/cli/tests/mcp/behaviour.rs)

### Integration

[ADR 0040](adr/0040-integration-behaviour-tests.md) starts with MCP task
exchange over stdio. The feature preserves the pending wait's request
identity, the returned task and result IDs, provenance, and a ping while
the wait is pending. The second scenario reuses the same wait steps and
observes an empty wait after acknowledgement. The native mixed test
stays for the families ADR 0048 owns. Desktop notifications are not
migrated.
[Study](integration-behaviour-study.md#mcp-assertion-map)
