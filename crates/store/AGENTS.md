# airc-store

- One checkpoint and an append-only tail of opaque records. The caller decides what a record is.
- An append is one transaction with `synchronous = FULL`: on the device before it returns, or absent.
- `VERSION` (in `src/lib.rs`) is SQLite's `user_version`. `Log::open_upgrading` brings a database of any version from `OLDEST` on to `VERSION`; other versions are refused.
- A change of `VERSION` adds an arm to `step` for the previous version, leaves `OLDEST` as it is, and has a test that builds a database of the previous version with that version's SQL and opens it. An arm reads the old layout with SQL written in the arm, not with functions that later versions change. What the caller stored is rewritten by the caller's `Upgrade`: the daemon's is in `Journal::open_at`.
- An upgrade is one transaction per version, after a copy of the database is written beside it. The copy is never removed here.
- A checkpoint is one value and a set of keyed rows. A checkpoint transaction replaces the value, applies the row changes it is given, and clears the tail. Rows it does not name are kept. The caller selects what remains in the replica and asks the store to compact discarded pages.
- The checkpoint value is stored zstd-compressed. Rows and records are stored as given: they are mostly ciphertext.
- `secure_delete` is on: what a checkpoint replaces or deletes is overwritten. A body that a retraction discarded leaves the file at the next checkpoint and compaction; the test builds a row, replaces it, and searches the database and its write-ahead log for the old bytes.
