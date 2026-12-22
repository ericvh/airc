@ceiling
Feature: The storage ceiling of a mailbox

  A mailbox measures its journal together with the write-ahead log.
  The operator sets the storage ceiling, in bytes.
  A stalled mailbox refuses new entries.
  The status file records the ceiling and the time when a stall started.

  Rule: A mailbox stalls when its journal holds the ceiling

    Scenario Outline: A mailbox with <journal> bytes in its journal <state>
      Given a mailbox with a ceiling of 1000 bytes
      When the mailbox measures a journal of <journal> bytes at 5 ms
      Then the mailbox <state>
      And the status file records a ceiling of 1000 bytes and <stall>

      Examples:
        | journal | state               | stall              |
        | 999     | stores new entries  | no stall           |
        | 1000    | refuses new entries | a stall since 5 ms |
        | 1001    | refuses new entries | a stall since 5 ms |

    Scenario: The write-ahead log counts toward the ceiling
      Given a mailbox with a ceiling of 1000 bytes
      When the mailbox measures a journal of 600 bytes with a write-ahead log of 400 bytes at 5 ms
      Then the mailbox refuses new entries

  Rule: A stalled mailbox stores new entries again when its journal holds less than nine tenths of the ceiling
    A stall keeps the time when it started.

    Scenario Outline: A stalled mailbox with <journal> bytes in its journal <state>
      Given a mailbox with a ceiling of 1000 bytes
      And the mailbox stalled at 5 ms
      When the mailbox measures a journal of <journal> bytes at 6 ms
      Then the mailbox <state>
      And the status file records a ceiling of 1000 bytes and <stall>

      Examples:
        | journal | state               | stall              |
        | 950     | refuses new entries | a stall since 5 ms |
        | 900     | refuses new entries | a stall since 5 ms |
        | 899     | stores new entries  | no stall           |
