# airc-daemon

Reference: [docs/daemon.md](../../docs/daemon.md).

- The local API's types, client, and transport are in [airc-api](../api/AGENTS.md); request handlers are in `src/server`, one function per operation. A new request gets a row in the `requests!` table (`server/requests.rs`): its authority, whether it changes local state, and its handler.
- Datagrams received and scheduled work outside requests are in `server/background.rs`. Owner contacts, the transportless node for offline checks of owner evidence, and the offline writer of a stopped daemon's journal are in `src/owner_contacts.rs`; `daemon check` is `src/check.rs`; `daemon backup` is `src/backup.rs`; the program check (ADR 0032) is `src/program.rs`.
- Card and status checks are `airc_proto::Card::check` and `Status::check`; the daemon adds only what needs the identity, such as the delegation's kind.
- Error codes are stable identifiers. A new failure gets a code and a row in `daemon.md`.
- A journal write that fails stops the daemon: an entry sent and not recorded becomes a fork after restart.
- Files in the state directory are replaced atomically through `airc_state::replace` and have mode 0600.
- The key file is [airc-keys](../keys/AGENTS.md); the journal and the event driver are [airc-runtime](../runtime/AGENTS.md).
- Diagnostics go through `tracing`.
- Daemon behaviour features live in `tests/features/`. The offline migration
  and backup targets use public daemon and journal operations. Their
  `cucumber` dependency names `airc-testing`. Select one scenario tag with
  `AIRC_DAEMON_SCENARIO` on the `migration` or `backup` target.
  Select the same way in the library's
  `state::saved::behaviour::scenarios` runner for saved-state upgrades
  and in `state::signing::behaviour::scenarios` for signing markers.
  Program replacement uses the library's `program::behaviour::scenarios`
  runner.
- Helper-key removal and the fixed-clock profile examples run in the
  library's `state::subs::behaviour::scenarios` and
  `server::profile::behaviour::scenarios` runners. The `local_requests`
  integration target runs the bound helper and profile socket
  examples as `authority::scenarios` and `profile::scenarios`.
- Owner contact file examples run in the library's
  `owner_contacts::behaviour::scenarios` runner. Owner contact startup and
  exchange examples run as `behaviour::scenarios` in the `owner_contacts`
  integration target. Delegation adoption examples run as
  `adoption::scenarios` in the same target. Use the runner's test filter
  when selecting a scenario tag.
  [Daemon step catalog](tests/features/step_catalog.md)
