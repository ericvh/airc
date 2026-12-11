@private_state
Feature: Private state alongside journal records

  The caller can append a record and update local private state in one
  transaction. Join progress and the invitation's private state are separate values.
  Only committed updates survive closing and reopening the same log.

  Rule: The append and its private updates commit together.

    Scenario: A successful append keeps the record and both private updates
      Given the caller opens a new log
      And the private state holds "unused"
      When the caller appends "grant" with join progress and private state "redeemed"
      Then the append succeeds
      When the caller opens the log again
      Then the log gives the record "grant"
      And the log gives the private state "redeemed"
      And the log gives join progress "awaiting grant"

    Scenario: A refused second private update preserves earlier records and state
      Given the caller opens a new log
      And the caller appends the record "earlier grant"
      And the private state holds "unused"
      And the database refuses updates to private state
      When the caller appends "new grant" with join progress and private state "redeemed"
      Then the append is refused by the second private update
      When the caller opens the log again
      Then the log gives the record "earlier grant"
      And the log gives the private state "unused"
      And the log gives no join progress

  Rule: A checkpoint leaves committed private state in the log

    Scenario: The caller checkpoints after committing join progress
      Given the caller opens a new log
      When the caller appends "grant" with join progress and private state "redeemed"
      Then the append succeeds
      When the caller opens the log again
      Then the log gives the record "grant"
      When the caller writes the checkpoint "after admission"
      And the caller opens the log again
      Then the log gives the checkpoint "after admission"
      And the log gives no records
      And the log gives the private state "redeemed"
      And the log gives join progress "awaiting grant"
