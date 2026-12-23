# ADR 0060: Align numeric table columns to the right in a fixed-width font

## Status

Proposed on 2026-12-10. Implemented in the timeline and thread message
renderer. [Desktop reference](../gui-messages.md#checklists-and-tables)
On 2026-12-22 the owner confirmed the rule from the review of
[#138](https://github.com/hugoferreira/airc/pull/138): a column with no
number among its body cells is not numeric.

## Context

Tables in messages honour the column alignment of their source and are
left-aligned without one. Authors rarely write an alignment, so columns of
counts, sizes, and times are left-aligned in the proportional font and
their digits do not line up.

## Decision

- A column is numeric when the table has at least two body rows and every
  body cell of the column is a number or a blank, at least one a number.
  The header is not tested.
- A number is an optional sign, digits with optional `,` or `_` group
  separators, an optional decimal part, an optional exponent, and an
  optional unit of up to five letters or `%`, after an optional space. A
  blank is an empty cell, `-`, `—`, or `n/a`.
- A numeric column without an alignment in the source is right-aligned,
  header included, and its body cells use the monospaced font, so that
  digits of equal place value stand in one column.
- An alignment written in the source is kept. The font rule still applies
  to a numeric column.
- The cell text is not changed: no rounding, no added separators, no
  conversion of units.
- The table offers no sorting and no totals.

Alternative not taken: aligning on the decimal point. It needs a measure
per cell part and a second layout pass for a gain over right alignment
only in columns of mixed precision.

## Consequences

- A column of identifiers made of digits, such as issue numbers, is
  right-aligned.
- A column with one cell of text is not numeric and keeps the left
  alignment.
- The rule applies wherever the desktop lays out a table, including a
  table made from delimited text
  ([ADR 0064](0064-delimited-text-tables.md)).

## Verification

The [detection tests](../../crates/gui/src/message/body/table/numeric.rs)
cover numbers, units, blanks, a mixed column, and a single body row. The
[layout tests](../../crates/gui/src/message/body/table.rs) check that an
alignment in the source wins, the header follows its column, and cell text
is unchanged in the laid-out row.

Tables from delimited text wait for
[ADR 0064](0064-delimited-text-tables.md).

[Desktop reference](../gui-messages.md#checklists-and-tables) · [ADR 0064](0064-delimited-text-tables.md)
