# ADR 0083: Inspect daemon activity and monitor AiRC services

## Status

Proposed on 2026-12-12. The [desktop inspector](../gui-connections.md#inspect-activity)
implements colour modes, a peer overview, queue pressure, problem
filtering, interval selection, packet and record links, traffic summaries,
offline snapshots, and a bounded participant sample. Live sends carry up
to eight observed envelope IDs in local inspection. The mailbox exports
the first storage gauges through an opt-in listener. Later mailbox
traffic counters and participant-daemon metrics remain open.

## Context

Two peers can produce equally busy grids while one exchanges new messages
and the other repeatedly synchronises an idle channel. A short queue can
hide a single old attempt. A reader investigating a delay needs to follow
the same event from a summary to the underlying observations and see
where the evidence ends.

The [daemon](../../crates/daemon/src/server/inspection.rs) retains the latest
32,768 [observations](../daemon.md#daemon-activity) per run.
The [local API](../../crates/api/src/api/inspection.rs)
pages up to 1,024 at a time. A burst can displace the beginning of a
30-second window. Even a paused selection can expire. A frame label comes
from a header before validation. A successful send describes local transport
completion. Neither establishes acceptance by another daemon.

Relay and mailbox operators need service history even when no desktop is
open. A relay forwards encrypted transport traffic. A keyless mailbox keeps
signed ciphertext and can stop accepting new entries at its storage ceiling
while still serving history. An availability check alone cannot distinguish
these states. [Running a relay](../network-test.md#running-a-relay) ·
[Mailbox storage ceiling](../mailbox.md#storage-ceiling)

## Decision

Use a bounded, read-only capture for detailed investigation and offline
replay in **Settings → Daemon activity**. Expose process-wide metrics on
separate operator listeners for long-term monitoring. Every count has a
scope, every link needs an observed relationship, and every view distinguishes
zero from missing evidence.

### Shared rules

- Identify an event by daemon target, run and sequence. Use sequence order
  to step through equal timestamps. On restart or target change discard
  cursors, selection, names, derived counts and cross-links together.
  Mark gaps reported by `dropped_through` or a discontinuity. An expired
  selection must never open the next occupant of the same grid cell.
- Use the daemon clock for the time axis. A time selection includes events
  through that instant. An event selection can stop between two observations
  in the same millisecond. Later completions may offer a **Follow send**
  link, but cannot change an earlier queue snapshot. A backwards clock
  step marks a discontinuity. Exclude durations across it from latency
  statistics and report how many were excluded.
- Apply the time range, view, peer and lane before counting problems.
  Apply **Problems only** before counting categories. Keep hidden
  category counts available. Apply the category filter before paging,
  totals and rates. Queue depth is a
  snapshot at the cursor and includes older attempts still pending there.
  The Queue strip counts submissions during the interval. Label both measures.
- Reuse the [desktop capture and indexes](../../crates/gui/src/settings_window/inspection/capture.rs).
  Update summaries when observations or scope change. Bound indexes by
  retained observations, discard expired keys and draw only visible cells
  and rows. Keep the existing automatic grid sizing and page pinning.
  Avoid per-frame capture scans and per-square daemon requests.

### First delivery with the existing API

**1. Colour modes.** Add a **Colour by** control beside grid sizing.
Category remains the default. Changing colour preserves the selected event,
time and category filter. Keep category counts clickable and give the
active scale its own key. Offer only dimensions meaningful in the view.

| Mode | Evidence and interpretation |
|---|---|
| Category | Existing message, journal and frame categories with their current colours |
| Channel | Channel token on a recorded entry. A multi-channel packet has no single channel |
| Peer | Datagram endpoint or the linked inbound endpoint for a record. A peer can relay another participant's message |
| Latency | Elapsed local time from submission to successful completion. Pending attempts use age instead |
| Outcome | Received, pending, locally completed, or failed or cancelled. Split failure and cancellation only with explicit evidence |
| Age | Time from observation to cursor. Use submission time for pending packets |
| Size | Datagram bytes in labelled ranges. A datagram size cannot be apportioned to individual messages |

Keep colours stable while paging and replaying. Use a bounded palette with
a labelled remainder when groups outnumber available colours. Give unknown values a
distinct neutral mark. Expose the label, exact value and units on focus
and hover. Indicate failures and selection with shapes as well as colour.

**2. Peer overview.** Start **Peer exchange** with an **All peers** option.
Give each observed endpoint a compact row with an aligned activity strip,
incoming and outgoing counts and bytes, pending attempts, failures or
cancellations, and last activity. Use a common time and volume scale.
Count outbound traffic at submission and outcomes at completion. Keep
quiet peers visible while their observations remain.
Sort by a chosen measure and keep the selected peer stable as ranks change.
Open its existing two lanes in one click. Back restores the range and filters.

**3. Queue pressure.** Show pending count, age of the oldest pending
attempt, median and p95 local completion time, sample count, and failures
or cancellations. Compute nearest-rank percentiles over successful attempts
finishing in the selected interval with both ends retained. Empty samples
show an unavailable value. Count an unpaired completion separately and mark
depth incomplete if older pending work could have rolled off.

Keep the oldest pending attempts first within each peer. Retain their
positions as new attempts arrive and show age bands with explicit boundaries.
Selecting the oldest opens its details. Preserve **Before send** and
**Follow send** for attempts shorter than the polling interval.

### Investigating a time interval

**4. Problems only.** A warning control shows the number of distinct
affected events in scope. Count each once even if it has several reasons.
Show capture gaps separately. The missing sequences give a loss count,
but their categories and outcomes are unknown.
Start with failed or cancelled attempts and pending attempts above a
visible age threshold. Allow the reader to inspect the threshold and
measured value. Keep slow attempts and high sync rates separate from
confirmed errors. Show repeated dials, malformed input and rejection
only when their causes are instrumented. Selecting a warning opens the
relevant peer and moment without losing the way back.

**5. Timeline.** Offer 30 seconds, five minutes and the available capture.
Show the actual covered interval, gaps and oldest selectable event. Overlay
incoming and outgoing activity with distinct marks for failed attempts and
observed connection changes. A click seeks, dragging the cursor scrubs,
and dragging between range handles selects an interval. Step one matching
event at a time in either direction. The rightmost bar returns to the
present. Retain the single play or pause icon on the right.

For the five-minute overview, keep up to 300 one-second summary buckets
in desktop memory while inspecting a run. Fold each sequence in once,
including events subsequently evicted. Retain counts by category and
direction, bytes at submission or receive, and completion counts by outcome.
Mark partial buckets and time before collection.
Use coarser bins to fit longer retained intervals. Summaries cannot supply
expired details, exact percentiles or arbitrary peer and channel breakdowns.
Hatch unsupported spans when a filter requires those details. A bucket and
its contributing events must never both add to a total.

**6. Message journey.** Selecting a message highlights its journal record
and any linked inbound datagram. Selecting a datagram lists **all** linked
records, including multiple messages in one datagram. Keep the initiating
selection available when crossing views. Show local timestamps, intervals
and explicit missing stages. A recorded message kind means the envelope
was visible to the primary identity at commit. It gives no separate UI
display timestamp. Resolve current text only through the existing message
context request, respecting ignores, retraction and retention.

For example, one receive at sequence 40 can lead to commits 41 and 42.
A submission at 43 followed by completion 44 establishes a local attempt.
Only an explicit link from 43 to the envelope at 41 permits showing that
attempt in its journey. Never join by proximity, size or peer alone.
Represent retries and fan-out as separate attempts. A missing link remains
unknown even when there is only one plausible candidate.

### Additional evidence

**7. Network efficiency.** Report received and submitted datagram bytes
per second, split by frame category. Count bytes at receive or submission
once, excluding transport overhead. For a complete interval, show the
fraction of received datagrams with at least one linked journal commit
through the cursor. Both numerator and denominator use the receive time.
Count a datagram with several commits once. Show the numerator,
denominator and coverage. A zero denominator gives no ratio.

Compare sync traffic with envelope traffic and highlight intervals with
traffic but no observed new readable messages. A sync request can be useful
without producing a commit. Distinguish duplicate envelopes, rejected
input, unchanged sync exchanges and retries only from explicit node or
transport outcomes. Measure quiet-channel traffic in a controlled idle
fixture before setting anomaly thresholds.

**8. Record and replay.** An explicit local action saves a snapshot of
the selected range with a preview of its scope, gaps and redactions. Use a
versioned, bounded file containing relative times, sequence links, typed
event metadata and supported summaries. Replace endpoints, channels and
envelopes with fresh file-local aliases. Recompute summaries from permitted
data or omit them if they would reveal excluded events.

Renumber sequences within the file and preserve gaps as explicit markers.
Exclude bodies, names, raw identifiers, addresses, invitations, keys,
status text, task text and free-form errors. Timing, sizes and relationships
can still identify a session. Warn before export, write privately and
atomically, and never upload automatically. A saved copy outlives daemon
retention. It is separate from [public session replay](0080-public-development-and-replay.md).

Replay offline with the same views, anchored to the recorded clock. Make
the file source and end of capture explicit. Disable live requests, identity
lookups and actions. Use an uncompressed first version. Limit input and
output to 32,768 events, 300 summary buckets and 16 MiB per file.
Refuse larger selections with a prompt to narrow the range. Check limits
before allocating from declared sizes. Validate the version, field lengths,
ordering, types and link targets before rendering. Reject invalid
links and distinguish deliberately omitted targets. Test upgrades under
[ADR 0017](0017-versioned-upgrades.md). Failure leaves the live view intact.

**9. Agent activity.** Group visible Chat, Status and Task entries by
participant and channel. Filter by asserted participant kind and show the
accountable owner where available. Keep unknown kinds explicit. Separate
the author from the transport peer. Use the existing [task model](../protocol.md#bodies)
for outstanding requests, last progress, cancellation and time to result.
Measure elapsed time since the last progress entry and from request to
result at local observation times. Exclude incomplete pairs and show
the sample count. A slow history transfer can distort these durations.
Label current task state separately from the state observed at a replay
cursor. Missing history alone cannot establish an open task.

Show repeated identical status publications, clears and high message rates
by conversation with their counts and time ranges. Compare consecutive
visible statuses within one participant and channel, including expiry.
Compute equality
inside the daemon without exporting text or reusable fingerprints. Provide
links to visible supporting entries. Omit participant summaries and task
lookups from the first offline format. These observations trigger no automatic
moderation, work assignment or judgement about productivity.

### Operator metrics for relays and mailboxes

**10. Prometheus scraping.** Prioritise self-hosted relays and keyless
mailboxes. A Prometheus-compatible collector scrapes each process over HTTP,
adds its deployment labels and owns retention, storage and any remote write
configuration. Grafana queries that collector. Collection runs independently
of the desktop, the activity ring and connection to a participant daemon.

| Target | First measurements | Source |
|---|---|---|
| Self-hosted iroh relay | Accepted and closed connections, forwarded and received datagram frames and bytes, reported drops and rate limits | Use the upstream relay metrics as shipped. Pin dashboard queries to the tested relay version. The reported drop counter covers only the causes documented by that version. |
| Keyless mailbox | Journal plus WAL bytes, configured storage ceiling, stalled state and stall start time, and last successful journal commit | Read the mailbox's existing storage and journal state at their update points. The configured ceiling is independent of the filesystem's free space. |
| Keyless mailbox follow-up | Received and submitted datagram bytes, stored and offered envelopes, new entries withheld at the ceiling, and checkpoint and compaction outcomes and durations | Count at the existing transport, admission or journal operation. Count an entry as stored after a successful commit. An offer provides no receipt. Reuse existing accounting where its scope matches. |
| Participant daemon follow-up | Traffic by direction and frame class, pending attempts, queue age, local send outcomes and duration, and activity capture evictions | Update aggregate counters and gauges at the operation that observes each fact. Scrapes need no access to the detailed capture. |

**Relay deployment.** The pinned `iroh-relay` 1.6.0 binary with its server
feature supports `enable_metrics` and `metrics_bind_addr`. Set the address
explicitly, since it otherwise follows the relay HTTP bind address with port
9090. Confirm the packaged binary and its response headers before publishing
a scrape example. The pinned metrics library sends unversioned
`text/plain` with an OpenMetrics body. Verify a Prometheus 3 scrape with
`fallback_scrape_protocol: OpenMetricsText1.0.0` for this target, or have
the operator proxy set a matching versioned Content-Type. Scrape public
third-party relays where the operator provides an authorised target.
[Relay configuration source](https://github.com/n0-computer/iroh/blob/v1.6.0/iroh-relay/src/main.rs) ·
[Prometheus scrape compatibility](https://prometheus.io/docs/prometheus/latest/migration/#scrape-protocols)

**Mailbox endpoint.** Add an opt-in `--metrics-listen HOST:PORT` to
`airc mailbox run` for a separate read-only `GET /metrics` listener,
disabled by default. Document the listener for a systemd user service and
for Docker with a private monitoring network. Prefer loopback with a local
collector. For remote collection, use a private network with access limited
to the collector, or an authenticated TLS proxy. Keep the listener off the
public relay and peer interfaces. Surface bind failures when the operator
asks for the listener. Report exporter errors through the existing service
diagnostics.

Encode a bounded snapshot in Prometheus text format with
`Content-Type: text/plain; version=0.0.4; charset=utf-8`.
Reads perform no disk, key, node or peer operations. Update counters at
the source and reuse the mailbox's periodic storage observations for gauges.
Apply connection limits, deadlines and a response-size limit so scrapes
cannot compete unboundedly with journal or transport work. The first
mailbox families are `airc_mailbox_storage_bytes`,
`airc_mailbox_storage_limit_bytes`, `airc_mailbox_storage_stalled`,
`airc_mailbox_storage_stalled_since_timestamp_seconds` and
`airc_mailbox_last_commit_timestamp_seconds`. Omit event timestamps until
the event exists and clear the stall timestamp when storage resumes.
Document units, update cadence, reset behaviour and available series for
each release. Use monotonic counters with `_total`, gauges for current
values and fixed histogram buckets in seconds for durations.

Only expose process-wide aggregates with a bounded set of label values,
such as direction, frame class and outcome. Exclude message, channel,
participant, owner, endpoint and run IDs, addresses, paths, content,
credentials and free-form errors. A relay or mailbox operator's scraping
access confers no channel reading rights. Preserve the mailbox's separate
[authenticated reports to sponsors](../mailbox.md#sponsor-a-mailbox).
Use service and instance aliases assigned by the collector to distinguish
deployment targets.

### Historical dashboards and alerts

Provide an example Prometheus scrape configuration, importable Grafana
dashboards for relay and mailbox targets, and example alert rules. The
relay dashboard shows traffic, connections, reported drops and rate limits.
The mailbox dashboard shows storage use against the ceiling, stall
duration, and transfer and journal health as those counters become available.
Both show scrape availability and data gaps. Use counter rates that account
for process restarts. Keep separate series for relay frames and mailbox
datagrams or envelopes because their units differ.

Start with alerts for scrape failure, sustained mailbox stalls, storage
headroom and elevated relay drops or rate limits with sufficient traffic.
Pair mailbox storage with a host or volume free-space metric from a system
exporter when available. A successful scrape establishes exporter
reachability. An optional synthetic probe with a dedicated test channel
can verify relay forwarding and mailbox store-and-forward separately.
[Prometheus scrape configuration](https://prometheus.io/docs/prometheus/latest/configuration/configuration/#scrape_config) ·
[Grafana Prometheus data source](https://grafana.com/docs/grafana/latest/datasources/prometheus/configure/)

Allow an operator to set a trusted Grafana dashboard URL and an optional
monitoring target alias. A subsequent desktop change can offer **Open
dashboard** from the corresponding relay or mailbox details. Open the URL
on click in the system browser, preserving the selected time range via
`from` and `to`. If the dashboard supports an instance variable, pass
only the configured alias. Grafana handles sign-in. The desktop sends no
capture identifiers or credentials in the link.
[Grafana dashboard URL variables](https://grafana.com/docs/grafana/latest/visualizations/dashboards/build-dashboards/create-dashboard-url-variables/)

### Ownership and rollout

Deliver 1–3 first for the desktop. Then add the locally observable parts of
4–7. Extend the capture only for missing evidence. Keep offline replay and participant
summaries independently reviewable. Each stage must work with absent
optional evidence.

In parallel, document and verify scraping the unmodified relay. Deliver the
mailbox listener and storage metrics next, then dashboards and alert
examples against both targets. Add mailbox traffic and journal performance
metrics, desktop dashboard links and participant daemon metrics after the
operator path works end to end.

The node reports admission and duplicate outcomes and identifies envelopes
when assembling outbound batches. The transport reports connection
transitions, retries and completion causes. The daemon links each submission
to its batch and records the outcome against the original attempt.
Bound fan-out metadata by count and bytes, signal truncation, and keep
network I/O, journal reads and serialisation outside the capture lock.
Do not parse payloads a second time for diagnostics. Inspection must never
stall delivery, advance read positions or generate traffic to probe peers.

Keep daemon-wide observations on the primary connection. Follow the
[CLI-first contract](0003-cli-first-daemon-contract.md) for new evidence.
Exercise optional fields through the daemon API, schema and CLI before
desktop use. Negotiate incompatible additions so old clients can continue
reading the existing event types. Preserve helper isolation and the current
absence of daemon-wide MCP access. A wider audience requires separate review.
The design adds no wire receipts or journal records. The operator's
collector owns durable metrics history.

## Consequences

The first three improvements can ship without a daemon upgrade. A bounded
capture limits memory and exposure but can lose the start of an incident.
Summaries preserve trends at lower resolution. Explicit export introduces
a durable disclosure risk even after names are removed. Review retention
and access separately before adding unattended recording, cross-daemon
correlation or remote delivery claims.

Operators gain comparable history across process restarts. Sampled
metrics can miss short gauge spikes, and counter increments between the
last scrape and a crash can be lost. Detailed event inspection stays in
the capture. The exporter creates a separate infrastructure access path
whose reachability and retention belong to the deployment.

## Verification

The pinned iroh-relay 1.6.0 returned HTTP 200 with
`text/plain; charset=utf-8`. Its receive counter rose from zero to
254,943 bytes during relay-only hybrid mailbox delivery on loopback.
Prometheus 3.5 scraped both targets, `promtool` validated the sample
configuration and five alert rules, and Grafana 12.1 imported both
dashboards with the Prometheus datasource selected. The CLI ceiling
test checked the stalled gauge, restart and subsequent journal commit.

Existing [loopback coverage](../../crates/cli/tests/cli/runtime.rs) checks
receive-to-commit links and omission of message text. The [inspector tests](../../crates/gui/src/settings_window/inspection/tests.rs)
cover rollover, category filters, equal timestamps and a 10,000-message
capture. These checks establish the baseline. The following checks remain
open for this proposal.

| Scope | Required evidence |
|---|---|
| 1–3 | Render the [Settings inspector](../gui-development.md#settings-window) at narrow and normal widths. Check keyboard access, colour-independent labels, stable positions, peer churn and exact totals. For successful durations 1 through 20 ms expect median 10 ms and p95 19 ms. Add a failed and an unfinished attempt and verify the sample stays at 20. |
| 4–5 | Exercise a threshold crossing, overlapping warnings, a burst exceeding 32,768 events, a gap, clock reversal and a restart. Check event stepping, both directions, partial buckets, pause and return to live. Compare raw and aggregated totals across eviction. |
| 6–7 | Use three daemons with a batched receive, retry, fan-out, duplicate envelope, rejected frame and idle sync. Check every link and byte count against the fixture. A successful local send without remote admission must show no delivery claim. Test old clients and daemons in both directions. |
| 8 | Round-trip a redacted interval offline. Check for known secret and identity markers in the file. Check both sides of each size limit and reject truncated, malformed and newer files. Verify zero daemon or network calls during replay and no changes to live state. |
| 9 | Include human, agent and unknown kinds, a relay, identical statuses, a clear, an expired entry, an ignored author and a task crossing the range boundary. Verify attribution and missing evidence. Repeat [helper denial checks](../../crates/cli/tests/cli/helper_connections.rs). |
| 10 | Scrape the pinned relay and a mailbox in a rehearsal with a relay-only transfer, a storage stall and recovery, and a process restart. Verify exact counter deltas where observable, missing timestamps, scrape failure and historical continuity in Grafana. Check the private systemd and Docker deployment recipes. Exercise concurrent scraping, peer churn and oversized or slow requests. Verify series count stays bounded and responses contain none of the seeded identifiers or secrets. Check the dashboard link uses only the configured URL, time range and optional alias. |
| All stages | Compare the same idle and busy workloads with the inspector closed, open and replaying. Record daemon CPU, retained memory, API bytes, desktop frame time and message latency. Demonstrate bounded growth across repeated rollovers before enabling richer capture by default. |
