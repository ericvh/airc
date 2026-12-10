# ADR 0064: Show CSV and TSV as bounded tables

## Status

Proposed on 2026-12-10. Not implemented.

## Context

Agents send measurements and listings as comma- or tab-separated text, in
a fence or as an attachment. As text the columns do not line up and a
quoted cell with a delimiter is hard to read. The desktop already lays out
Markdown tables with wrapping cells and horizontal scrolling.

## Decision

- The desktop shows delimited text as a table in two places: a fence
  tagged `csv` or `tsv`, and a verified attachment named `.csv` or `.tsv`
  of at most 4 MiB, opened by a control as **Patch…** opens a patch.
- The delimiter comes from the tag or the file name: a comma for `csv`, a
  tab for `tsv`. The content is not sniffed for another delimiter.
- Records are read with the `csv` crate under RFC 4180 quoting, added with
  its row in `dependencies.md`. Text that is not UTF-8 is not shown as a
  table.
- The first record is the header. A short record is padded with empty
  cells and a long one keeps its cells; the table has as many columns as
  the longest record of the preview.
- A fence shows at most 50 records and 20 columns in its panel and states
  how many it left out. The panel's header states the size:
  `1 204 rows · 8 columns`. An attachment opens in a dialog that lays out
  only the visible rows, up to a record budget, and states when the file
  exceeds it.
- A cell is literal text: no Markdown, no formula, no link. It is escaped
  as all peer text is. Numeric columns follow
  [ADR 0060](0060-numeric-table-columns.md).
- A **Source** control shows the text, and **Copy code** copies it as
  written.
- A fence that fails to parse stays a fence.

Alternative not taken: finding the delimiter and the header by content.
The same text could then show as two different tables after a small edit.

## Consequences

- A file without a header row shows its first record as the header.
- A file with `;` as its delimiter shows one column. Its author tags
  nothing else; the reader uses **Source**.
- The table has no sorting, filtering, or totals.
- A leading `=` in a cell has no meaning here: nothing evaluates a cell.

## Verification

Checks still required: quoted cells with delimiters, quotes, and line
breaks; ragged records; the preview bounds and their notice; the record
budget of the dialog; escaped cell text; the copied text equals the
source.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [ADR 0060](0060-numeric-table-columns.md)
