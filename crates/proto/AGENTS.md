# airc-proto

Reference: [docs/protocol.md](../../docs/protocol.md).

- The encoding is canonical: what decodes with `decode_strict` encodes to the same bytes. The fuzz targets assert this.
- A change to an envelope or body bumps `PROTOCOL_VERSION`; a change to a sync message bumps `WIRE_VERSION`. Both are stated in `protocol.md`.
- Validation that needs no channel state belongs here (`Envelope::open`); validation against membership belongs in `airc-node`.
- Bounds on sizes and counts are constants in `limits.rs`. Decoding enforces them.
- Changing a type stored in the journal makes existing journals unreadable: bump `airc_store::VERSION`.
