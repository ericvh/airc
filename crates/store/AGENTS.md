# airc-store

- One checkpoint and an append-only tail of opaque records. The caller decides what a record is.
- An append is one transaction with `synchronous = FULL`: on the device before it returns, or absent.
- `VERSION` is SQLite's `user_version`. A database of another version is refused; there is no migration.
- A checkpoint is one value and a set of keyed rows. A checkpoint transaction replaces the value, applies the row changes it is given, and clears the tail. Rows it does not name are kept. The caller selects what remains in the replica and asks the store to compact discarded pages.
- The checkpoint value is stored zstd-compressed. Rows and records are stored as given: they are mostly ciphertext.
