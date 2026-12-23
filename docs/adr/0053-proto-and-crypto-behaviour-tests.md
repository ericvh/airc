# ADR 0053: Migrate protocol and cryptography behaviour tests to executable Gherkin

## Status

Proposed. The protocol crate has its runner and the features of
`body/`, written first because a mutation run showed that no test
offered an invalid body of those kinds
([ADR 0054](0054-mutation-testing.md)). The runner also covers
[channel lifecycle statements and proofs](../../crates/proto/tests/features/lifecycle).
[Signed envelopes](../../crates/proto/tests/features/envelope/signing.feature)
and [commitments](../../crates/proto/tests/features/commitments/pinned.feature)
now run through the Protocol runner, along with
[group targets and profiles](../../crates/proto/tests/features/content)
and [delegation chains](../../crates/proto/tests/features/delegation/chains.feature). [Crypto](../../crates/crypto/tests/features)
covers all production suites, registry, display, hybrid vectors and
[fingerprints](../../crates/crypto/tests/features/keys/fingerprints.feature).
Protocol also covers [revisions](../../crates/proto/tests/features/content/revisions.feature)
and [sealing](../../crates/proto/tests/features/keys/sealing.feature).
[Wire compatibility](../../crates/proto/tests/features/wire/sync.feature)
and [channel migration](../../crates/proto/tests/features/migration)
now run through the Protocol runner, along with the
[header, versions and bodies of an envelope](../../crates/proto/tests/features/envelope)
and [channel IDs and forge settings](../../crates/proto/tests/features/channel).
Canonical encoding, seven tests of `protocol.rs` and the tests in
`crates/proto/src` remain open.

## Context

`airc-proto` owns envelopes, bodies, delegations, wire messages, frames,
migration evidence, and their limits and versions. `airc-crypto` owns
the cipher suites, the registry, and entropy.
[Protocol crate contract](../../crates/proto/AGENTS.md) ·
[Crypto crate contract](../../crates/crypto/AGENTS.md)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained wire and historical fixtures, exact digests and signatures,
format validation, hybrid vectors, generated checks, and microbenchmarks.
Under the [decision rule](../crate-behaviour-migration.md#decision-rule)
only generated checks and microbenchmarks are reasons. A fixture can be
loaded by a step and compared field by field, a validation case is a
row, and a pinned digest is a row with its inputs. This ADR replaces that
disposition. The fuzz targets under `fuzz/` are not tests and stay.

The initial assessment covered 83 protocol tests and 20 cryptography
tests. Laying them out as Examples rows exposed these gaps:

- Tests named for every suite cover Classic and Insecure only; the
  post-quantum and hybrid suites have no rows. Peer authentication
  refuses Classic only.
- The version table has no row for history keys at version 19, for the
  bodies written at version 21 other than chat, edit, and retract, or for
  a version below the legacy version.
- `is_control` is checked for 5 of 12 control bodies.
- The chain-link limit of three is not exercised.
- Mention spans have no row for spans that overlap in order; forge
  addresses have no accepted row at the length limit; avatar checks have
  no content-mismatch row for WebP or JPEG bytes in a PNG.
- Migration files are refused only for a newer version, not version 0.
- Commitments are pinned for suite 1 only, and the roster and history
  commitments are compared with a hash recomputed in the test.
- Only the Classic suite has unit tests in `airc-crypto`. Post-quantum
  and hybrid rows are missing for signing, foreign tags, KEM, AEAD,
  hashing, kept key pairs, and suite names. Low-order points cover only
  0, 1, and the zero point.

## Decision

Migrate the tests into features under
`crates/proto/tests/features/<subject>/` and
`crates/crypto/tests/features/<subject>/`. Fixtures move to files that a
step loads. Bindings use the public APIs and run in integration targets,
except name-frame domain separation and the peer-release size limit,
which use `pub(crate)` items and run in the protocol crate's own test
module. No binding spells the value of a limit: it takes the value from
the code by name ([ADR 0054](0054-mutation-testing.md)).

| Source | Disposition |
|---|---|
| `crates/proto/tests/protocol.rs`, 34 tests | Scenarios and outlines in `envelope/`, `content/`, `channel/forge.feature`, `keys/sealing.feature`, `delegation/chains.feature`, `wire/sync.feature`, and `encoding/canonical.feature`. |
| `protocol.rs`: `an_inline_digest_encodes_as_its_byte_vector` | Split. Encodings at fixed lengths become rows. The ordering check over 2,000 xorshift values stays in Rust: generated cases. |
| `crates/proto/tests/revisions.rs`, `hybrid.rs`, `commitments.rs` | Scenarios and outlines in `content/revisions.feature`, `envelope/versions.feature`, `keys/sealing.feature`, and `commitments/pinned.feature`. |
| `crates/proto/tests/migration.rs`, 20 tests | Scenarios and refusal outlines in `migration/`. The version 1 history fixture becomes a file. |
| `migration.rs`: `benchmark_largest_migration_evidence` | Rust: measurement. |
| `crates/proto/src`, 16 tests | Outlines in `wire/frames.feature`, `content/text.feature`, `identity/names.feature`, `identity/peer-auth.feature`, and `encoding/canonical.feature`. |
| `src/encoding.rs`: `byte_strings_keep_the_derived_encoding` | Rust. Its subject is a serde attribute on types the test declares; a step cannot declare a type, and rows add nothing. |
| `src/encoding.rs`: `strict_decoding_rejects_other_encodings_of_a_value` | Split. Byte rows become a strict-decoding outline. The `pub(crate)` `encode_after` check stays in Rust: an internal helper with no caller action. |
| `src/sync.rs`: `the_sync_9_mirror_follows_the_sync_tag` | Rust: a byte layout check against an internal tag. The downgrade a reader sees is a row of `wire/sync.feature`. |
| `crates/crypto/tests/hybrid.rs`, 6 tests | Outlines in `hybrid/vectors.feature` and `suites/`. The X-Wing vectors are an outline over vector files. |
| `hybrid.rs`: `ecdsa_signs_with_low_s_and_verification_accepts_high_s` | Rust: generated cases over 32 payloads with re-encoded scalars. |
| `hybrid.rs`: `export_composite_signatures_for_other_implementations` | Rust: an ignored export tool that writes generated signatures for the interoperability script. |
| `crates/crypto/tests/suite_costs.rs`, `digest_bytes.rs` | Rust: measurement. |
| `crates/crypto/src`, 10 tests | Outlines by suite in `suites/signatures.feature`, `suites/kem.feature`, `suites/aead-and-hash.feature`, `registry/registry.feature`, and `keys/display.feature`. |

New rows cover the gaps listed in the context. Suite outlines carry a
row for every production suite.

Start with `body/`, the stateless rules of the bodies: a mutation run
showed that the existing tests offered no invalid body of most kinds,
so these features add cases and move none. Then migrate the existing
tests, from `envelope/signing.feature`, an outline by suite, and add the
post-quantum and hybrid rows from the same steps. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show validation rules, versions, and suite coverage as
rows, so a missing suite, version, or refusal is visible. Seven Rust
tests remain: three measurements, two generated cases, and two internal
encoding checks. Two split checks remain: a generated ordering check and
an internal encoding helper. Both crates gain
`airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

## Verification

On macOS, 488 Protocol scenarios and 45 Crypto scenarios passed. Select
`revisions`, `sealing` and `wire` with `cargo xtask scenario proto`, and
`fingerprints` with `cargo xtask scenario crypto`. The [migration
record](../crate-behaviour-migration.md#protocol) describes the wire
and migration families and the original assertions retained in these
families.

On Linux with Rust 1.100.1, the 112 scenarios of `migration/` passed
in a run of 652 Protocol scenarios. `cargo xtask scenario proto migration`
selects them.

On Linux with Rust 1.100.1, the scenarios of `envelope/` and `channel/`
passed in a run of 937 Protocol scenarios. The tags `envelope` and
`channel` select the features that replace 12 tests of `protocol.rs`.

`cargo test --locked -p airc-proto` and
`cargo test --locked -p airc-crypto --all-features` run the native
baseline. Map each assertion to a scenario observation or a retained
test. Change an expected refusal reason and a pinned digest and check
that each failure names the feature line and the actual value. Review
each binding against its step text.
