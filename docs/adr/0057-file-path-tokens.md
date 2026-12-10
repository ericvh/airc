# ADR 0057: Mark file paths with a line as tokens that touch no file

## Status

Proposed on 2026-12-10. Not implemented.

## Context

Agents refer to code as `crates/gui/src/markdown.rs:167`. In a message it
is plain text or inline code. A path written by another participant names
a file the reader may or may not have. Reading, testing for, or opening
that file would act on peer text.

## Decision

- The desktop draws a file reference as a token: a file glyph in the icon
  space used for forge references, then the path in the monospaced font,
  with the line in a muted colour.
- A reference is recognised lexically, in prose and in inline code, when
  it is a relative path whose last segment has an extension and that ends
  in a line: `path:12`, `path:12:5`, `path#L12`, or `path#L12-L20`. In
  inline code a path with a directory separator and an extension is also
  recognised without a line. A path is at most 256 bytes.
- An absolute path, a path that starts with `~`, and a path with a `..`
  segment are not tokens. They stay text.
- The desktop does not read the file system for a token: no existence
  check, no metadata, no open in an editor. This holds for every later
  change to the token.
- A click copies the reference as written. Where the channel has a forge
  link with a repository ([ADR 0023](0023-forge-bridge.md)), the token's
  menu offers **Open on the forge**, which opens the file at the given
  line on the repository's default branch in the browser. The address is
  built from the local forge link and the escaped path.
- Recognition does not apply inside fenced code.

Alternative not taken: opening the file in the reader's editor from a
project folder set per channel. It resolves a peer's path on the local
disk.

## Consequences

- A path in prose without a line stays text: `and/or` and `1/2` are not
  tokens.
- The forge address may name a file that does not exist on the default
  branch. The forge answers that; the desktop does not check.
- A reference to a file at a commit is written as a forge reference, which
  ADR 0023 already covers.

## Verification

Checks still required: recognition cases for each accepted and refused
form; a token stays on the row of its path at every width, as forge icons
do; the built forge address escapes the path; no file system call is made
when a message with tokens is laid out.

[Desktop reference](../gui.md) · [Forge links](../forge.md) · [ADR 0023](0023-forge-bridge.md)
