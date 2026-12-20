@restart
Feature: Checkpoint recovery

  Rule: Replaying a checkpoint and its tail preserves every message and the replica state

    Scenario: Restart three times as the journal grows
      Given a driver recording a new group
      When the driver records 50 messages beyond the minimum interval per round for 3 rounds with a restart after each
      Then the database stays below three times the held bytes and the WAL within one MiB

  Rule: A periodic checkpoint is due at the larger interval

    Scenario Outline: Reach the <interval> interval
      Given a driver recording a new group
      When the driver records up to one before the <interval> checkpoint interval
      Then all messages since the checkpoint remain in the tail
      When the driver records one more chat
      And I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records

      Examples:
        | interval     |
        | minimum      |
        | proportional |

    Scenario: A failed periodic checkpoint preserves the previous recovery point
      Given a driver recording a new group
      When the driver records up to one before the minimum checkpoint interval
      And SQLite refuses to clear the tail on the next chat
      Then the driver reports the checkpoint failure
      And reopening recovers the preceding checkpoint and tail

  Rule: A busy database delays compaction

    Scenario: Retry after the reader releases its snapshot
      Given a driver recording a new group
      When a reader blocks compaction of a new checkpoint
      Then background compaction eventually truncates the WAL after the reader leaves
      When I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
