# ADR 0051: Migrate local API behaviour tests to executable Gherkin

## Status

Proposed. `text/invitation.feature`, `text/peer-address.feature`, and
`text/contact.feature` are written. The other families remain pending. A
native test stays until each of its assertions is mapped.

## Context

`airc-api` owns the local API contract: types and their JSON names, the
client, line framing over the socket or pipe, the daemon registry, SSH
discovery, release detection, and the text forms of tokens and times.
[API crate contract](../../crates/api/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained encoding, release and discovery, SSH forwarding, presentation,
bounded input, and socket checks because they pin exact types, forms,
endpoints, and limits. Exact forms and limits are Examples rows, so under
the [decision rule](../crate-behaviour-migration.md#decision-rule) those
are not reasons to retain Rust. This ADR replaces that disposition. The
schema snapshot stays in the command-line tests.

The crate has 34 tests. Laid out as Examples rows, they show these gaps:

- JSON names are checked for one value each of four enumerations, with
  no read-back.
- Access-control summaries cover two of 22 body kinds.
- The response line limit has no over-limit row.
- The helper relay has no row for a forwarded reply or for unsolicited
  daemon bytes.
- The version check has no row for an older daemon.
- Peer addresses have no refusal rows.
- The request forms in `src/api/request.rs` have no in-crate test.

## Decision

Migrate the API tests into features under
`crates/api/tests/features/<subject>/`. Text forms use literal tokens in
Examples rows, which avoids the private `token()` builder. Registry and
SSH output parsing use crate-internal items, so their bindings run in
the crate's own test module, with a runner there; the others run in an
integration target.

| Source | Disposition |
|---|---|
| `src/api.rs`, `src/presentation.rs` | Outlines in `names/json-names.feature` and `presentation/summaries.feature`. |
| `src/text.rs`, 10 tests | Outlines in `text/tokens.feature`, `text/peer-address.feature`, `text/invitation.feature`, `text/contact.feature`, and `text/time-spans.feature`. |
| `src/client.rs`, 3 tests | Outlines in `client/version-check.feature` and `client/helper-relay.feature`, with a scripted daemon as a fixture. |
| `src/local.rs`, 4 tests | Outline in `local/line-limits.feature`. |
| `src/process.rs`: three time-limit tests | Scenarios tagged `@unix` in `process/time-limit.feature`. |
| `src/process.rs`: `a_reader_left_running_discards_what_it_reads_after_the_result_is_taken` | Rust: non-linear control. A reader thread is observed through atomics in an intermediate state, through private `spawn_reader` and `take`. |
| `src/attachment.rs`, `src/release.rs`, `src/api/runtime.rs`, `src/discovery.rs`, `src/ssh.rs` | Outlines and scenarios in `attachment/`, `release/versions.feature`, `runtime/peer-state.feature`, `discovery/registry.feature`, and `ssh/remote-discovery.feature`, with the fixture SSH host tagged `@unix`. |

New rows cover the gaps listed in the context, including one outline of
request forms by operation.

Start with `text/invitation.feature`. Add a refusal row from the same
steps. Apply the [BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show every text form and limit as a row, so a missing
variant, version, or refusal is visible. One Rust test remains. The
crate gains `airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

`cargo test --locked -p airc-api` runs the native baseline. Map each
assertion to a scenario observation or the retained test. Change an
expected token and check that the failure names the feature line and the
actual text. Review each binding against its step text.
[Mutations](../../crates/api/tests/mutations)

At `44855deb` the native baseline passed 55 tests and ignored 2.
`text/invitation.feature` passed 4 scenarios. Changing the last digit of
the version 1 token failed at `invitation.feature:21:7` with the written
token and the expected token. The native invitation tests stay until the
remaining assertions of those tests are mapped.
[Migration record](../crate-behaviour-migration.md#local-api)
