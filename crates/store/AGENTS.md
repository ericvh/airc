# airc-store

- One checkpoint and an append-only tail of opaque records. The caller decides what a record is.
- An append is one transaction with `synchronous = FULL`: on the device before it returns, or absent.
- `VERSION` is SQLite's `user_version`. A database of another version is refused; there is no migration.
- A checkpoint transaction replaces the checkpoint and clears the tail. The caller selects what remains in the replica and asks the store to compact discarded pages.
