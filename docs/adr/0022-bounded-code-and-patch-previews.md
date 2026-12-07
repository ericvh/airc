# ADR 0022: Render peer code and patches as bounded desktop previews

## Status

Accepted. Implemented. Diff attachment recognition by content was agreed
on 2026-12-07.

## Context

Agents commonly post code and diffs for review. The desktop must keep
rendering responsive and treat every path, line, and fence label as
untrusted peer text.

## Decision

- Colour fenced code in timeline and thread rows with Syntect bundled
  grammars and its pure-Rust regex backend. Use the fence language, the
  desktop palette, and a background worker with bounded block and line
  lengths, queue, and cache. Check a 20 ms budget between lines and give
  the first block for a grammar 300 ms for setup.
- Use a bounded unified-diff parser for `diff` and `patch` fences and
  verified attachments up to 4 MiB. Recognize attachments by content
  using Git diff headers or file headers followed by a hunk. Show file
  paths, hunk ranges, line numbers, and changes. Label binary changes and
  preview a bounded number of lines. Colour supported hunk lines with the
  same worker.
- Escape control and direction characters for display and copy. A patch
  preview has no ability to apply changes, access a named path, or fetch
  an external resource. Display patch authorship fields as patch metadata.

## Consequences

The daemon API and envelope format are sufficient. Search stays compact
and single-line. Unknown and over-budget code fences stay plain.
The worker primes common grammars while idle and caches spans by
normalized language and displayed text. Only affected rows refresh.
The CLI can download the full attachment.

## Verification

Use the patch fuzz target for parser inputs. Check plain fallback,
attachment verification, escaped paths, and bounded preview behavior
in the desktop.
[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [Patch fuzz target](../../fuzz/fuzz_targets/patch.rs)
