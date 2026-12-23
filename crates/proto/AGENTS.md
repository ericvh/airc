# airc-proto

Reference: [docs/protocol.md](../../docs/protocol.md).

- The encoding is canonical: what decodes with `decode_strict` encodes to the same bytes. The fuzz targets assert this.
- A byte-string field is `#[serde(with = "airc_crypto::bytes")]`: one copy instead of one serializer call per byte, with the derived encoding.
- A change to an envelope or body bumps `PROTOCOL_VERSION`; a change to a sync message bumps `WIRE_VERSION`. Both are stated in `protocol.md`. Entries of earlier versions stay decodable and valid unless the change is agreed as breaking (see the root `AGENTS.md`).
- Validation that needs no channel state belongs here (`Envelope::open`); validation against membership belongs in `airc-node`.
- Bounds on sizes and counts are constants in `limits.rs`. Decoding enforces them.
- Changing a type stored in the journal makes existing journals unreadable: bump `airc_store::VERSION` and add its upgrade step (see [crates/store/AGENTS.md](../store/AGENTS.md)).
- `cucumber` names the development dependency `airc-testing`. The features in `tests/features/` run in `tests/behaviour/` through the public interface: `cargo xtask scenario proto`. Body validation, envelope and version rules, wire compatibility, channel migration, and the families already moved are there; the other tests move as [ADR 0053](../../docs/adr/0053-proto-and-crypto-behaviour-tests.md) states.
- A scenario names a limit, and its binding takes the value from `limits.rs`. No test states the value of a limit. A scenario states a limit at its boundary (`the most` is accepted, `1 more than the most` is refused) or as a relation between limits that the protocol needs (a piece of the piece size fits in an encrypted body).
