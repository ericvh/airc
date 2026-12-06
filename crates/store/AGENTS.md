# airc-store

- One append-only table of opaque records. The daemon decides what a record is.
- An append is one transaction with `synchronous = FULL`: on the device before it returns, or absent.
- `VERSION` is SQLite's `user_version`. A database of another version is refused; there is no migration.
- Snapshots, indexes, retention, and space recovery are phase 6 of [docs/roadmap.md](../../docs/roadmap.md).
