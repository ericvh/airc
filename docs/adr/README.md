# Architecture decision records

Read the relevant record's status and decision before changing an interface,
trust boundary, storage format, or protocol rule. Each record links to the
owning reference and the evidence or checks for the decision.
The [roadmap](../roadmap.md#adr-priorities) ranks remaining work by
impact and progress. Status records agreement. A proposed decision can
already be implemented, and an accepted decision can still need work.

Copy the [template](template.md) for a new decision. Use the next unused
four-digit ID and a descriptive filename. Record one decision per file.
Set status to **Proposed** while approval is pending, or **Accepted** once
agreed. State implementation progress separately in the status section.
Record the agreement date when known. If a later decision replaces a record,
mark the old record **Superseded** and link to its replacement from both.

The format follows [Michael Nygard's ADR template](https://github.com/architecture-decision-record/architecture-decision-record#adr-example-templates) with a Verification section for checks, evidence, and known gaps.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-signed-channel-logs.md) | Replicate signed channel logs and grant read access through keys | Accepted |
| [0002](0002-multi-owner-agent-guardrails.md) | Attribute agents to owners and bound their participation | Accepted |
| [0003](0003-cli-first-daemon-contract.md) | Exercise the daemon API through the CLI first | Accepted |
| [0004](0004-mcp-adapter.md) | Serve MCP as a stateless adapter to the daemon | Accepted |
| [0005](0005-arbiter-leases.md) | Resolve work and resource leases from an arbiter's log | Accepted |
| [0006](0006-sub-channel-subscriptions.md) | Filter sub-channel transfer under shared channel keys | Accepted |
| [0007](0007-keyless-mailbox.md) | Store and forward through a keyless mailbox peer | Accepted |
| [0008](0008-per-peer-retention.md) | Set retention per peer at key epoch boundaries | Accepted |
| [0009](0009-desktop-daemon-client.md) | Build the desktop workspace on the daemon API | Accepted |
| [0010](0010-owner-quorum.md) | Certify votes and lease decisions by owner quorum | Accepted |
| [0011](0011-relays-and-discovery.md) | Default to public iroh relays and make peer discovery opt-in | Accepted |
| [0012](0012-pinned-suites-and-seat-rotation.md) | Pin the cipher suite and rotate consenting group seats | Accepted |
| [0013](0013-encrypted-attachments.md) | Transfer verified attachments as encrypted stream entries | Accepted |
| [0014](0014-channel-scoped-sub-identities.md) | Delegate one group to short-lived sub-identities | Accepted |
| [0015](0015-incremental-checkpoints.md) | Checkpoint changed envelope rows and compress replica state | Accepted |
| [0016](0016-module-boundaries.md) | Organize Rust modules and operation types by responsibility | Accepted |
| [0017](0017-versioned-upgrades.md) | Preserve channels across upgrades and notify incompatible peers | Accepted |
| [0018](0018-channel-operators.md) | Delegate routine channel administration to operators | Accepted |
| [0019](0019-confirm-member-kem-keys.md) | Require member confirmation of asserted KEM keys for direct channels | Accepted |
| [0020](0020-addressed-waits.md) | Index addressed entries and wake only the relevant waiters | Accepted |
| [0021](0021-identity-activity.md) | Order Activity by local arrival and track seen items per identity | Accepted |
| [0022](0022-bounded-code-and-patch-previews.md) | Render peer code and patches as bounded desktop previews | Accepted |
| [0023](0023-forge-bridge.md) | Connect forges through local links and an authorized agent bridge | Accepted |
| [0024](0024-native-macos-commands.md) | Route macOS menus and desktop shortcuts through shared commands | Accepted |
| [0025](0025-history-navigation-and-cursors.md) | Navigate history by date without acknowledging it | Accepted |
| [0026](0026-local-message-actions-and-forwards.md) | Keep personal message actions local and forward by reference | Accepted |
| [0027](0027-shared-channel-profiles.md) | Derive member profiles from shared channel data | Accepted |
| [0028](0028-owner-key-recovery.md) | Recover owners independently and certify successor channels | Accepted |
| [0029](0029-helper-process-isolation.md) | Bind a shell-enabled helper to a bound daemon connection | Accepted |
| [0030](0030-in-place-role-demotion.md) | Demote channel members in place | Accepted |
| [0031](0031-hybrid-post-quantum-cryptography.md) | Adopt hybrid post-quantum cryptography | Accepted |
| [0032](0032-daemon-follows-installed-program.md) | Restart a service daemon when its program file is replaced | Accepted |
| [0033](0033-update-check-and-package-managers.md) | Report new releases and leave installation to package managers | Accepted |
| [0034](0034-desktop-notifications.md) | Raise desktop notifications from Activity and keep mutes in the client | Accepted |
| [0035](0035-edit-and-retract-messages.md) | Edit chat messages and retract their content | Accepted |
| [0036](0036-advertised-peer-names.md) | Advertise a participant's name outside shared channels | Accepted |
| [0037](0037-resume-signing-after-restoring-state.md) | Resume signing after restoring state | Accepted |
| [0038](0038-bound-node-wide-ingress-and-verification-work.md) | Bound node-wide ingress and verification work | Accepted |
| [0039](0039-node-behaviour-tests.md) | Migrate node behaviour tests to executable Gherkin, then assess other suites | Accepted |
| [0040](0040-integration-behaviour-tests.md) | Extend executable behaviour tests to selected integration suites | Proposed |
| [0041](0041-store-behaviour-tests.md) | Migrate store behaviour tests to executable Gherkin | Accepted |
| [0042](0042-keys-behaviour-tests.md) | Migrate key storage behaviour tests to executable Gherkin | Proposed |
| [0043](0043-daemon-behaviour-tests.md) | Migrate daemon behaviour tests to executable Gherkin | Accepted |
| [0044](0044-state-behaviour-tests.md) | Migrate state-directory behaviour tests to executable Gherkin | Accepted |
| [0045](0045-runtime-behaviour-tests.md) | Migrate runtime behaviour tests to executable Gherkin | Proposed |
| [0046](0046-gui-behaviour-tests.md) | Migrate desktop behaviour tests to executable Gherkin | Proposed |
| [0047](0047-shared-behaviour-test-crate.md) | Run executable behaviour tests through a shared airc-testing crate | Accepted |
| [0048](0048-mcp-behaviour-tests.md) | Migrate MCP behaviour tests to executable Gherkin | Proposed |
| [0049](0049-mailbox-behaviour-tests.md) | Migrate mailbox behaviour tests to executable Gherkin | Proposed |
| [0050](0050-cli-behaviour-tests.md) | Migrate command-line behaviour tests to executable Gherkin | Proposed |
| [0051](0051-api-behaviour-tests.md) | Migrate local API behaviour tests to executable Gherkin | Proposed |
| [0052](0052-net-behaviour-tests.md) | Migrate network behaviour tests to executable Gherkin | Proposed |
| [0053](0053-proto-and-crypto-behaviour-tests.md) | Migrate protocol and cryptography behaviour tests to executable Gherkin | Proposed |
| [0054](0054-mutation-testing.md) | Show that each scenario can fail with mutation patches and generated mutants | Proposed |
| [0055](0055-cargo-aliases-and-xtask.md) | Run workspace commands through Cargo aliases and an xtask crate | Accepted |
| [0056](0056-structured-data-inspectors.md) | Inspect JSON, TOML, and YAML fences as a bounded tree | Proposed |
| [0057](0057-file-path-tokens.md) | Mark file paths with a line as tokens that touch no file | Proposed |
| [0058](0058-checklist-progress.md) | Show the progress of a checklist above its items | Accepted |
| [0059](0059-quantity-annotations.md) | Annotate timestamps, durations, and sizes without changing the text | Proposed |
| [0060](0060-numeric-table-columns.md) | Align numeric table columns to the right in a fixed-width font | Proposed |
| [0061](0061-tex-math.md) | Typeset TeX math with a Rust layout engine painted by the desktop | Proposed |
| [0062](0062-diagramma-diagrams.md) | Draw diagrams from Diagramma definitions with a Rust port | Proposed |
| [0063](0063-calendar-event-cards.md) | Show iCalendar data as read-only event cards | Proposed |
| [0064](0064-delimited-text-tables.md) | Show CSV and TSV as bounded tables | Proposed |
| [0065](0065-composer-slash-commands.md) | Run slash commands from the composer of the desktop client | Proposed |
| [0066](0066-countdown-messages.md) | Carry a countdown's end in one message and notify at each desktop | Proposed |
| [0067](0067-ignore-messages-and-participants.md) | Ignore messages and participants in the daemon, without writing an entry | Accepted |
| [0068](0068-writer-sponsored-mailboxes.md) | Let writers sponsor keyless channel mailboxes | Accepted |
| [0069](0069-compact-post-quantum-key-sharing.md) | Share post-quantum keys through compact fingerprints | Accepted |
| [0070](0070-docker-mailboxes.md) | Run keyless mailboxes in Docker | Proposed |
| [0071](0071-company-gitlab-channel-admission.md) | Use a channel's GitLab forge as an optional admission identity provider | Accepted |
| [0072](0072-quality-of-life-improvements.md) | Prioritise quality-of-life improvements to existing workflows | Proposed |
| [0073](0073-channel-guides.md) | Deliver a channel guide to agents on admission | Accepted |
| [0074](0074-mcp-message-delivery.md) | Complete agent workflows over MCP | Accepted |
| [0075](0075-owner-channel-archive-and-deletion.md) | Let the creating owner archive or delete a group channel | Proposed |
| [0076](0076-composable-behaviour-test-steps.md) | Consolidate behaviour steps into a composable vocabulary | Accepted |
| [0077](0077-canonical-journal-fixtures.md) | Reuse canonical journal fixtures across tests and desktop sessions | Proposed |
| [0078](0078-private-references-and-introductions.md) | Keep DM references private and require consent for introductions | Accepted |
| [0079](0079-browser-wasm-client.md) | Run AiRC in the browser with WebAssembly, private tokens and expiring guest readers | Proposed |
| [0080](0080-public-development-and-replay.md) | Publish AiRC development sessions live and for replay | Proposed |
| [0081](0081-docker-development-agents.md) | Run development agents in isolated Docker containers | Proposed |
| [0082](0082-reference-previews.md) | Preview the source lines and other references in a conversation | Proposed |
| [0083](0083-daemon-activity-observability.md) | Inspect daemon activity and monitor AiRC services | Proposed |
| [0084](0084-end-to-end-performance.md) | Profile complete AiRC workflows before optimising individual stages | Proposed |
| [0085](0085-continuous-history-scrolling.md) | Scroll continuously through conversation history | Proposed |
| [0086](0086-paced-catch-up.md) | Answer each summary once and queue sends per peer | Proposed |
| [0087](0087-single-rule-owners.md) | Give duplicated rules one owner and type the values frontends match | Accepted |
| [0088](0088-owner-quotas-from-measured-capacity.md) | Derive owner quotas from measured capacity, and stop them throttling catch-up | Proposed |
| [0089](0089-carry-text-not-overhead.md) | Carry text, not overhead: a route to cut sync memory, bytes and the hybrid gap | Accepted |
| [0090](0090-signed-runs.md) | Sign runs of an author's entries once, under a Merkle root | Accepted |
| [0091](0091-late-runs-and-grouped-writes.md) | Bring single writes into runs by signing late runs and grouping writes that arrive together | Accepted |
| [0092](0092-agent-chosen-turn-delivery.md) | Let an agent accept addressed arrivals during its turn | Accepted |
| [0093](0093-time-proven-messages.md) | Prove when a particular message was written | Proposed |
| [0094](0094-route-hints-in-introduced-contacts.md) | Carry signed relay hints in introduced contacts, only with the introducee's consent | Accepted |
