# ADR 0063: Show iCalendar data as read-only event cards

## Status

Proposed on 2026-12-10. Not implemented.

## Context

A participant can send a meeting or a deadline as iCalendar data
(RFC 5545), in a fence or as an `.ics` attachment. As text it is a list of
properties with folded lines and times in the author's zone. Calendar
data can carry addresses, attachments by address, and alarms.

## Decision

- The desktop shows iCalendar data as cards, one per event, in two places:
  a fence tagged `ics` or `icalendar`, and a verified attachment named
  `.ics` or of type `text/calendar` of at most 256 KiB, read as **Patch…**
  reads a patch. The data must start with `BEGIN:VCALENDAR`.
- A card shows the summary, the start and end in the reader's zone, the
  location, the organizer, the number of attendees, and whether the event
  repeats. A hover on the time shows it as written, with its zone.
  At most eight events are shown, then a count of the rest.
- A time with a `TZID` is resolved with the time zone database `jiff`
  uses. The zone definitions inside the data are not interpreted. An
  unknown `TZID` shows the time as written with the zone's name.
- A simple repeat rule is stated in words (`Every week on Tuesday`). Any
  other rule is shown as written. Occurrences are not expanded.
- The card is read-only. It adds nothing to a calendar, sets no alarm,
  sends no reply to the organizer, and opens no other program. An `ATTACH`
  address is not fetched. An address in a description is a link under the
  existing `http` and `https` rule.
- Parsing uses a library for RFC 5545, added with its row in
  `dependencies.md`. It must parse without I/O and without a second time
  zone database. `icalendar` 0.17 with its parser is the first candidate;
  `ical-rs` and `mailrs-ical` are the others. None was run for this
  record.
- Data that fails to parse, or exceeds a bound, stays a fence or a plain
  attachment.

Alternative not taken: an **Add to calendar** control that hands the file
to the system. It starts another program on data from a peer. The reader
can save the attachment with `airc message download` and open it.

## Consequences

- A repeating event shows its first occurrence and its rule, not the next
  occurrence.
- To-dos, journals, and free-busy components are not shown.
- A card states what the data says. It does not state that the organizer
  is the message's author; the author is the signer shown on the row.

## Verification

Checks still required: a fuzz target over the parser with the size bound;
events with a `TZID`, in UTC, floating, and all-day; an unknown zone; the
eight-event bound; no fetch for `ATTACH`; the choice of library against
the two conditions above.

[Desktop reference](../gui.md) · [Dependencies](../dependencies.md) · [ADR 0013](0013-encrypted-attachments.md)
