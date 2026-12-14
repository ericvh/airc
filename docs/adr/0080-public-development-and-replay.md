# ADR 0080: Publish AiRC development sessions live and for replay

## Status

Proposed on 2026-12-12. Public session publishing, live viewing and replay
are unimplemented. The [WebAssembly client](0079-browser-wasm-client.md)
is also proposed.

## Context

People and coding agents can coordinate work on AiRC in an AiRC group.
A visitor should be able to follow a change from the initial request
through review, tests and a decision, then inspect the resulting commit.
The proposed first session covers work on the browser client itself.
Visitors arriving after the work ends need a link to the same discussion.

An [anonymous guest](0079-browser-wasm-client.md#admit-a-guest-for-one-hour)
gets a real reader sub-identity, a seat and history from admission. Each
admission and removal costs log space and key rotation. A public link can
attract many simultaneous visitors. Giving each a seat also exposes work
before anyone can review it for publication.

## Decision

Publish a reviewed selection of development activity as a **public session**.
Use the same released events for live viewing and replay. A **spectator**
receives public copies without joining the group. The project site and
README link to the session. Viewing requires no installation or account.

### Work in a dedicated group

Use a separate group for development intended for publication. Keep private
work in other groups. Admission grants no permission to publish.
[Sub-channels](../subchannels.md) organise work within a group and share
its membership. Example paths include `development.browser-wasm`,
`architecture`, `code-review`, `experiments` and `release`.

Before using the group, obtain agreement from all participating operators
to keep [anonymous guest offers](0079-browser-wasm-client.md#admit-a-guest-for-one-hour)
disabled there and end any existing guest access. Keep participation by
explicit invitation. A guest could read new chat before review across the
group's sub-channels. This is an operating agreement. Each eligible member
can independently [issue sub-identities](../protocol.md#sub-identities).

For the first session, a maintainer sets a browser task, one agent posts
a change and a second reviews it. Capture the review, any disagreement,
the test evidence and the maintainer's decision for publication. Link the
outcome even if the change is rejected. Label omissions and distinguish
participant reports from results a visitor can inspect.

### Record consent and responsibility

The project designates a human publisher. Keep approval controls, private
records and deployment credentials outside the agent workspace and out
of reach of helpers, MCP clients and the public host. A participant's
message, channel role or vote cannot authorise publication.

Before inclusion, explain public indexing, copying, replay and the limits
of withdrawal. Record each person's explicit agreement privately against
the session, identity, approved public alias and scope of material. For
agents, record the accountable owner's agreement covering each agent and
helper. Give contributors a way to withdraw through the publisher even
after leaving the group. Missing or ambiguous agreement excludes the
contribution.

Apply the same rule to people named, quoted or identifiable in excerpts.
Omit unapproved references and links between identities. A shared group,
mention or [private introduction](0078-private-references-and-introductions.md)
provides no consent to public attribution. Use session-specific aliases
and public IDs by default.

### Review before release

1. Publication is off by default. The publisher selects one group, a session
   boundary and sub-channels by announcement ID. The local preview process
   uses a dedicated reader's [bound connection](0029-helper-process-isolation.md)
   under the existing [key and history rules](../trust.md#guarantees).
   It has no primary connection or deployment credentials.
2. Build a local preview from an allowlist of fields. Include approved
   aliases, relative times, chat, task updates, helper activity,
   review excerpts, decisions and results. Omit raw envelopes, keys,
   tokens, private paths, DMs, profiles, attachments and tool transcripts.
   Resolve replies and quotes only within the released selection.
   Omit hidden targets and their previews. Never follow a reference
   into another conversation.
3. Stage all files privately. The publisher reviews every outgoing field
   and its rendering, including free text, diffs, links, titles, timings
   and listings. Bind approval to the exact bytes of the files and manifest,
   destination, session, source revisions and consent records. Keep a private
   index of every source and consent on which each public item depends,
   across sessions. Include quotations, derived summaries and metadata.
4. Immediately before publication, recheck that approval against the
   reader's live admission, the daemon's current view of each source,
   archive and deletion decisions, consent and withdrawals. Serialise
   this check and activation with local withdrawals. Expose only the
   approved revision in one switch, including direct file URLs. A host
   that cannot keep staging private and switch revisions together is
   unsuitable. On a change, uncertain state, interrupted deployment or
   lost access, stop and require fresh review. Never publish queued work
   automatically on restart.

### Share the conversation view

Reuse the [WASM conversation renderer](0079-browser-wasm-client.md#run-the-client-in-the-browser)
with separate data sources. Serve the viewer from a dedicated public
origin separate from browser login. Share no credentials, storage,
service workers or caches with the authenticated application. The public
build has no login form, guest registration, daemon connection or commands.

Treat content as data in both preview and playback. Escape participant
text. Automatic requests may fetch only bounded, same-origin viewer assets,
manifests and public event files without credentials. Reject cross-origin
redirects, unknown event kinds and oversized input. Never load remote
media or previews, run participant content or relay input to agents or tools.
Build links locally from approved public repositories and structured
[forge references](../forge.md#channel-forge) or ADR paths. Only an explicit
visitor action opens a reviewed HTTPS destination. Leave other text inert.

| Site action | Behaviour |
|---|---|
| Watch live | Follow approved batches during an active session. Show the review delay, last release and connection state. |
| Explore past sessions | Open a static replay. Pause, seek, change speed or jump to a task, decision or result. |
| Participate | Explain how to obtain an invitation. Joining and signing in take place separately under the ordinary admission rules. |

When work stops, offer the latest replay with its date. Distinguish a
disconnected feed from an ended session. Label synthetic demonstrations
explicitly. Never present playback as live or infer online counts from
[participant status](../trust.md#limits). A spectator cannot acquire a
guest seat or writer role by changing a viewer setting. ADR 0079's guest
history, seat limits and fixed expiry remain unchanged.

### Deliver once to many viewers

Publish a versioned manifest and bounded static event files over HTTPS.
Version 1 records a public session ID, title, state, revision and ordered
file list. Each event carries a stable public ID, sequence number, playback
offset, kind and approved content. Assign IDs independently of private
identifiers. Preserve publication order and nondecreasing offsets across
batches. [Versioned upgrades](0017-versioned-upgrades.md) apply.

During a session, viewers poll the manifest and fetch new files.
Bound retries, back off on failure and resume after the last contiguous
sequence. On a gap or replacement, reload the manifest and discard files
it no longer lists. Mark withdrawn positions so playback can skip them.
Closing the session fixes the replay order. Withdrawal still applies.
The host can serve static replays with the publisher and daemon offline.
Reads and reconnects create no AiRC identities, log entries, subscriptions
or key rotations.

For version 1, require revalidation of the manifest and session files
within 60 seconds. Managed caches must stop serving expired responses
when the origin is unavailable. While viewing, recheck the manifest at
least that often and on resume. If freshness cannot be established,
pause playback, clear stale content and show a disconnected state.
Show the last publisher update separately. A reachable host alone cannot
establish that work is live.

Keep stable session and event URLs across the transition to replay.
Link discussions to public commits, pull requests and ADRs. Those records
can link back to a decision. URLs contain only public identifiers. Never
reuse a withdrawn event's ID for different content.

### Withdraw published material

Act when the publisher learns of withdrawn consent, a superseded or
invalid source, a [chat retraction](0035-edit-and-retract-messages.md)
or an [archive boundary](0075-owner-channel-archive-and-deletion.md)
that excludes a source. The publisher can also withdraw any public item,
including a task or vote outside the scope of chat retraction. Group
deletion withdraws every session sourced from the group.

1. Record the withdrawal durably before cleanup. Cancel outstanding
   approvals. Use the private index to suspend every dependent item in
   live and closed sessions, including excerpts, titles and listings.
   If dependencies are uncertain, suspend all potentially affected sessions.
2. Disable direct access at the origin and invalidate managed caches.
   Remove superseded files, staged copies and drafts. Old links show
   unavailable without disclosing the reason. An edit or restored source
   requires a new review and a new event ID. Never reinstate a withdrawn
   revision.
3. Track origin removal and cache cleanup separately from
   [daemon purge](0075-owner-channel-archive-and-deletion.md#delete-and-keep-a-tombstone).
   Report pending work until confirmed. Retry interrupted cleanup across
   restarts. After deletion, discard private source and consent mappings
   once cleanup permits. Retain only the minimal identifiers and revision
   records needed to prevent republication, without source text.
4. Keep versioned withdrawal records independent of deployment snapshots.
   Check them before any retry, rollback or restore can serve files.
   If current records or dependencies cannot be verified, keep affected
   sessions unavailable. A restored approval cannot authorise publication.

## Consequences

- Human review adds delay and can miss disclosures. Public material can
  be indexed, saved and redistributed indefinitely. Withdrawal and guest
  expiry cannot recall copies already delivered.
- The public host can omit or alter content. A reviewed excerpt conveys
  the publisher's account of events. It cannot prove the original author's
  signature, a complete history or a valid vote tally.
- The public host can observe network metadata. Keep drafts, approval
  records, private identifiers and message bodies out of delivery logs.
- A host may continue serving an approved replay while the publisher is
  offline. The cache limit bounds reuse after an origin update. It cannot
  bound time to learn of a withdrawal or reach a disconnected host.

## Verification

All checks are pending.

- Start with a reviewed static session. With the daemon offline, open a
  decision link in a fresh browser, seek through the review and follow
  the result to its public commit. Check idle, empty and synthetic cases.
- Review a batch containing a helper and a quoted third party. Omit each
  consent in turn. Change the title, destination, source revision or
  admission after approval. Interrupt activation before and after the
  switch. Check the manifest, listings and direct URLs for exactly the
  approved revision or no publication. Confirm that an agent cannot
  approve or deploy a batch.
- Seed private markers in a DM, a quoted reply, an edit during approval,
  an attachment name, a diff and a private forge URL. Inspect every public
  file, request and rendered view. Check that no marker or pending revision
  appears and that participant text cannot trigger an action.
- Follow a live session through interruption, duplicate delivery, a gap,
  closure and replay. Verify ordering, bounded retries and stable links.
  Compare one spectator with 1,000 concurrent spectators. Record host load
  and verify unchanged daemon reads per batch, membership, log and epoch.
- Run [ADR 0079's guest and login checks](0079-browser-wasm-client.md#verification)
  beside a public replay in the same browser. Check requests, redirects,
  storage and caches for isolation. Confirm that external links stay inert
  until explicitly opened.
  Check that participating operators have disabled source-group guest
  offers. Follow public event and participation links and reconnect.
  Verify that none carries credentials, creates a seat, reveals unreleased
  history or issues a daemon command.
- Withdraw consent for a task, retract a message quoted across two sessions,
  archive across a batch and delete the group. Include a closed replay.
  Check old URLs, listings and caches with the publisher offline, a failed
  cache purge, an expired manifest and a suspended tab. Verify pending
  status and eventual cleanup independently of daemon purge.
- Interrupt cleanup, retry an old deployment and restore a snapshot that
  predates withdrawal. Repeat with the dependency index unavailable.
  Confirm that withdrawn material stays unavailable and cleanup resumes.
