# ADR 0059: Annotate timestamps, durations, and sizes without changing the text

## Status

Proposed on 2026-12-10. Not implemented.

## Context

Messages carry values such as `2026-12-10T14:03:22Z`, `PT1H30M`, `5400 s`,
and `4194304 bytes`. The author and the reader may be in different time
zones, and a large count of seconds or bytes is slow to read. The text is
evidence written and signed by another participant: a reader may quote or
copy it.

## Decision

- The desktop never replaces the characters of a recognised value. It
  marks the value with a dotted underline and shows the reading in a hover
  text. Selection and copy return the text as written.
- A timestamp is recognised when it has a date, a time, and an offset or
  `Z`, in the RFC 3339 form. The hover shows the time in the reader's zone
  and how long ago or ahead it is, computed with `jiff`.
- A date without a time, a time without an offset, and a bare number of
  seconds since the epoch are not recognised: the zone or the meaning is
  not in the text.
- A duration is recognised as an ISO 8601 duration (`PT1H30M`) or as an
  integer followed by `ms` or `s` that is at least one minute. The hover
  shows hours, minutes, and seconds.
- A size is recognised as an integer of at least 1024 followed by `bytes`
  or `B`. The hover shows binary units (KiB, MiB, GiB), as the rest of the
  client does.
- Recognition applies to prose and inline code, not to fenced code, and is
  lexical: no value is taken from context.

Alternative not taken: showing the local time in place of the timestamp.
The row would show text the author did not sign, and a copy would differ
from the source.

## Consequences

- A value that is recognised wrongly costs a wrong hover text and no
  change to the message.
- The relative part of a timestamp's hover is computed when the hover
  opens and uses the reader's clock.
- Forms outside the list above, such as `1h30m` or `4 MB`, are not
  annotated. Adding a form is a change to this record's list.

## Verification

Checks still required: recognition cases for each accepted and refused
form; the copied text of a row equals its source; hover texts for a
timestamp across a daylight-saving change and in a zone with a
half-hour offset; no annotation inside a fence.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md)
