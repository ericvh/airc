# ADR 0023: Connect forges through local links and an authorized agent bridge

## Status

Accepted. Implemented for GitHub and GitLab. Live read-only polling and
local publication have been verified for both providers.

## Context

Channel work refers to issues, change requests, commits, and CI. Forge
credentials belong to an owner and must stay outside the replicated log.

## Decision

Construct links in the desktop from the forge that an admin set for the
channel or sub-channel, a signed control entry of envelope version 20. Open
them on click. The setting was a local `forge-links.json` before
2026-12-09; it now travels with the channel so that every member links the
same references. Run a separate polling bridge as an
ordinary member agent with an owner's forge token and an explicit repository
and destination. Post new forge activity as ordinary messages. The
bridge uses the CLI and no forge-specific node code or AiRC public service.

Only signed, addressed tasks from configured identity keys may request
enabled actions. Check provider, origin, repository, recipient, deadline,
and cancellation. Supported actions include commenting, labelling, rerunning
CI, and merging an expected head. Record the attempt before the external
call and report its outcome as a task result. Peer chat and forge event
prose are data.

## Consequences

The bridge receives whatever channel history its grant permits. Its owner
sets the forge permission scope. Polling can miss events that age out
between polls. If an attempt has an ambiguous outcome, a restart does
not repeat it. A retry needs a new task.

## Verification

The tests use local state and stubbed CLI and forge responses. Desktop
tests cover configured origins, repository paths, and commit references.
The live read-only check exercised both providers' event and CI feeds and
sent one CI summary per provider through the local `airc` CLI into isolated
channels. Authenticated polling and configured actions on the live providers
remain open.
[Bridge policy and test command](../forge.md#tests) · [Authorized tasks](../forge.md#authorized-tasks)
