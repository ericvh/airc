# ADR 0085: Scroll continuously through conversation history

## Status

Proposed on 2026-12-12. The desktop implements automatic paging in
conversation and thread timelines. Verification remains open for native
trackpad momentum and the release scroll workload.

## Context

After opening a search result, a reader may want to follow the discussion
back to its cause and then forward to the present. Each page change
[resets the timeline](../../crates/gui/src/app/workspace.rs). Triggering
that reset on scroll would move the text under the reader and interrupt
trackpad momentum.

The [daemon](../../crates/daemon/src/server/social.rs) pages by local
read position. The [desktop](../../crates/gui/src/timeline/chronology.rs)
displays messages by timestamp. A late arrival can appear above an older
entry. The last row on screen cannot identify the end of local history.

## Decision

The desktop presents one continuous, bounded window of messages per
conversation or open thread. Keep paging internal to the client and daemon.

### Reading and returning to live messages

- Near the top, fetch earlier messages. Near the bottom, fetch newer
  messages. Wheel, trackpad, scrollbar and keyboard navigation use the
  same viewport checks. Remove the ordinary paging links. Show a small
  loading indicator at the affected edge only when the reader has to wait.
- Reuse the [round down-arrow button](../../crates/gui/src/timeline.rs)
  as the only **Jump to latest** control in each pane. Float it at the
  bottom centre of the message area, above the composer. Keep its size
  and position fixed across page changes. Remove **Latest** from the header.
- In the live view, show the button when the newest message is entirely
  below the viewport. Keep it visible throughout history, including
  short or empty results. Activating it resumes live updates at the
  current end without loading intervening pages. Until then, new arrivals
  preserve the reader's place.
- Resume following automatically when the reader scrolls to the bottom
  and the daemon confirms there is no newer page. If another message
  arrived during the request, merge it before confirming the end. A
  jump, a resize or a short page that fits on screen cannot by itself
  switch a history view to live. A downward gesture at an already visible
  end counts, even if the scroll offset cannot increase.
- Preserve [ADR 0025](0025-history-navigation-and-cursors.md). Fetching,
  merging and evicting pages never acknowledge messages. Apply the
  [existing read rules](../gui.md#search-and-unread-messages) only after
  painting the live end in a focused, eligible view. Respect **Mark unread**
  and preserve the **New** divider. An open thread can extend automatic
  acknowledgement only through consecutive replies. Keep explicit **Mark
  as Read** independent of prefetch.

### Loading and retaining history

Use the existing [timeline and thread requests](../../crates/gui/src/daemon.rs).
Start from the latest page or the context of a jump. Extend each edge
using exclusive `before` and `after` positions from that edge in read
order. Keep one thread root above its replies and page by reply positions
alone. A detached message without a local position has no paging boundary.

Allow one outstanding request per edge. Discard results from a previous
daemon, identity, stream, thread, filter or jump. Merge overlap by message
ID, apply current revisions and retractions, and refresh activity. Rebuild
the display order across the retained window by timestamp and then read
position. Recompute author groups and date dividers across page boundaries.

Before a merge or eviction, record a visible message ID and its offset
from the top of the viewport. Restore that offset before painting, carrying
forward any scrolling since the request began. If the message disappears,
use the nearest surviving visible neighbour. Reuse measured rows. Bound
retained pages and layout memory by evicting distant offscreen pages
opposite the direction of travel. Keep the visible rows and enough
boundary information to reload evicted history on reversal.

An empty page can mean that [ignore rules](0067-ignore-messages-and-participants.md)
hid every entry. If more history exists but no position advances, stop
automatic requests at that edge. Never infer a position from an omission
count or enable ignored content. To traverse a fully hidden page, the
daemon must supply a continuation independent of visible entries or scan
past it within a bounded request. Until then, indicate the gap and keep
the floating button available. On a request failure, retain the window and offer
**Retry** at that edge.

## Consequences

Readers can cross page boundaries without losing their place. Reversing
direction after eviction can require another local request. The scrollbar
represents the loaded window. Its size can change as messages arrive or
leave memory. The desktop needs separate state for the visible anchor,
the two paging boundaries and the read cursor.

## Verification

The viewport regression covers an exclusive page merge across out-of-order
timestamps with one logical pixel of tolerance. The bounded-window test
covers eviction and reversal, and the input test scrolls against a live
local daemon. These checks run with the display-free desktop harness.
Remaining field and workload checks follow.

1. Extend the [timeline tests](../../crates/gui/src/timeline/tests.rs).
   Scroll several pages in both directions with overlapping results,
   timestamp ties, late arrivals and images that change height. With no
   further input, the anchor must stay within one logical pixel. Check
   for duplicate rows, date dividers and thread roots.
2. Extend the [navigation tests](../../crates/gui/src/app/tests/navigation.rs).
   Jump from search, Activity, a date and first unread. Verify the cursor
   through prefetch, focus changes, a held unread mark, a short page,
   a reply gap and an arrival during the return to live. Exercise both
   scrolling to the end and activating **Jump to latest**. In both a
   conversation and a thread, verify that one bottom-centred button
   stays in place across page boundaries, disappears at the live end
   and never shifts the messages or adds a header action.
3. Delay, reorder and fail requests. Switch streams and filters mid-load.
   Check that stale responses cannot restore hidden rows, a fully ignored
   page cannot cause a request loop and retry preserves the anchor.
4. In the [desktop scroll profile](../gui-development.md#timeline-profile),
   traverse more history than the retention limit and reverse direction.
   Check bounded row and page counts, request counts and frame times.
   Verify trackpad momentum and keyboard navigation in a conversation
   and a narrow thread pane.
