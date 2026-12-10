# ADR 0061: Typeset TeX math with a Rust layout engine painted by the desktop

## Status

Proposed on 2026-12-10. Not implemented. The choice of engine depends on
the trial under Verification.

## Context

The Markdown parser can report inline math (`$…$`) and display math
(`$$…$$`). The option is off, so math is shown as its source. TeX is a
macro language written by another participant: expansion can be made
unbounded, and some commands name addresses or files. The desktop has no
web view and no JavaScript engine.

Rust libraries for TeX math, as their own documents described them on
2026-12-10; none was run for this record:

| Library | Output | Limit for this use |
|---|---|---|
| [RaTeX](https://github.com/erweixin/RaTeX) 0.1 | A display list of glyphs, rules, and paths; PNG and SVG writers | Version 0.1; licence read from a fork's README (MIT), not from the crate |
| [latex-rust](https://github.com/baselogic/LaTeX-Rust) | SVG, PNG, and egui shapes | Its egui feature targets egui 0.28; the workspace uses 0.38. Listings disagree on its version |
| `katex-rs`, `pulldown-latex` | HTML or MathML | Need a browser engine to draw |
| [ReX](https://github.com/grafeia/ReX) | Glyph draw calls | Its README says it is for testing only |
| Typst | Its own layout | Not TeX syntax without a converter; a large dependency |

## Decision

- Turn on the parser's math option. Inline math follows the parser's
  rule, under which `$5 and $10` is not math. Display math is `$$…$$` or a
  fence tagged `math`.
- Lay math out with RaTeX: its parser and layout crates produce a display
  list, and the desktop paints that list with egui in the text colour of
  the row. The math fonts it needs are bundled with the client. The
  library and the fonts are added with their rows in `dependencies.md`.
- If the trial fails, the same decision holds with the engine's PNG output
  as a texture per formula, scale, and colour, or with another library of
  the table. The rules below do not depend on the engine.
- Layout runs on the background worker with a time budget, a bound on the
  source of a formula and on formulas per message, and the engine's bound
  on macro expansion. A formula that fails, or exceeds a bound, is shown
  as its source in the monospaced font, as today.
- A command that names an address or a file, such as `\href`, `\url`, or
  `\includegraphics`, draws its argument as text or fails the formula. No
  formula opens, fetches, or reads anything.
- Selection and copy return the TeX source.

## Consequences

- The client's size grows by the math fonts and the engine. The trial
  measures both.
- Commands outside the engine's coverage show as source.
- A formula is not searchable by its rendered symbols; search reads the
  source.
- A `$` pair that the parser reads as math where the author meant
  currency shows as math. The author escapes the sign.

## Verification

Trial still required before this record is accepted: the licence of the
crate and of its fonts; that layout and types build without the PNG and
SVG writers; a fuzz target over the parser and layout for panics, stack
depth, and time; the size added to the client; the painted result against
the engine's own PNG for a set of formulas at 1× and 2×.

Checks still required after it: the bounds, the fallback, the refused
commands, and the copied text.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [ADR 0022](0022-bounded-code-and-patch-previews.md)
