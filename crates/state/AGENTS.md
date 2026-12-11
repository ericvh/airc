# airc-state

Reference: [docs/daemon.md](../../docs/daemon.md#state-directory).

- The crate holds no SQLite, credential store, or transport code: the local API's clients link it.
- Files in the state directory are replaced through `replace`: written beside the target with mode 0600, synced, renamed, and the directory synced.
- A local file's format change lands with its upgrade step from the previous version and a test (root `AGENTS.md`). `upgrade` publishes a private backup before an upgrade writes.
- Settings files are YAML with a `version`; `settings` upgrades earlier versions and refuses newer ones. A schema has its own module under `settings/`, as `settings/daemon.rs` for `daemon.yaml`.
- `Error` carries the failures of every state-directory file. The journal's and the credential store's errors are boxed so that this crate does not depend on them.

- Behaviour features live in `tests/features/`. Public bindings run in
  the `behaviour` integration target. The `paths` test module runs
  relocation over the Unix socket or the daemon lock for the host.
  [Step catalog](tests/features/step_catalog.md) ·
  [Scenario commands](../../docs/adr/0044-state-behaviour-tests.md#verification)
