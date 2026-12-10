# ADR 0056: Inspect JSON, TOML, and YAML fences as a bounded tree

## Status

Proposed on 2026-12-10. Not implemented.

## Context

Agents paste API responses, configuration, and tool output as JSON, TOML,
or YAML. A fence shows them as coloured text
([ADR 0022](0022-bounded-code-and-patch-previews.md)): the reader cannot
fold a branch or see the shape of a long document. The text is written by
another participant. A message's text is at most 16 KiB
(`MAX_TEXT_BYTES`).

## Decision

- A fence tagged `json`, `toml`, `yaml`, or `yml` that parses is shown by
  an inspector in its code panel. The desktop owns this; the daemon API and
  the envelope do not change.
- The panel's header states the root: `object · 14 keys`,
  `array · 120 items`, or `table · 6 keys`. The body is a tree with the
  first level open and deeper levels closed. A scalar shows its value and
  kind; a container shows its count.
- A **Source** control switches between the tree and the coloured text.
  **Copy code** copies the source as written in both views.
- Parsing runs on the background worker that colours code, under its block
  bound and time budget, and the result is cached with the highlighted
  spans.
- JSON is read with `serde_json` and YAML with `serde_yaml_ng`, both
  already in the workspace. TOML is read with the `toml` crate, added with
  its row in `dependencies.md`.
- A YAML alias is shown as a reference to its anchor and is not expanded.
  A tag is shown as text and selects no behaviour. The tree stops at a
  fixed node count and depth and states that it was cut.
- A fence that does not parse, or exceeds a bound, stays a coloured fence.
  No error is shown: the author may have meant a fragment.
- Keys and values are escaped as all peer text is. A string that holds a
  web address is a link under the existing `http` and `https` rule. Nothing
  else in the document is acted on.

Alternative not taken: recognising untagged fences by content. A fragment
of prose in braces would open as a tree.

## Consequences

- A number is shown as the parser reads it. A JSON integer beyond 64 bits
  or a decimal with more digits than a double keeps is shown rounded. The
  **Source** view is the authority. `serde_json`'s `arbitrary_precision`
  feature is not enabled: it changes the number type for the whole
  workspace, the local API included.
- A document with duplicate keys shows what the parser keeps.
- Attachments are outside this decision. Opening a verified `.json`,
  `.toml`, or `.yaml` attachment in the inspector needs its own size bound
  and is decided separately.
- The fold state of a tree is kept for the session and is not stored.

## Verification

Checks still required: a fuzz target for each parser entry with the node
and depth bounds; a YAML document of nested aliases stays within the
bounds; plain fallback for a fence that fails to parse; copy returns the
source bytes in both views; keys with control and direction characters are
escaped.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [ADR 0022](0022-bounded-code-and-patch-previews.md)
