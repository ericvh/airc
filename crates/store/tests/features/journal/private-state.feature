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

  Rule: A conditional write fails if a different writer already changed the private state

    Scenario: A delayed approval cannot replace a withdrawal
      Given the caller opens a new log
      When the caller writes "pending" expecting no private state
      Then the conditional write succeeds
      When the caller writes "other" expecting no private state
      Then the conditional write is stale
      When the caller writes "withdrawn" expecting private state "pending"
      Then the conditional write succeeds
      When the caller writes "approved" expecting private state "pending"
      Then the conditional write is stale
      When the caller opens the log again
      Then the log gives the private state "withdrawn"

    Scenario: A delayed update cannot create an absent record
      Given the caller opens a new log
      When the caller writes "approved" expecting private state "pending"
      Then the conditional write is stale
      When the caller writes "pending" expecting no private state
      Then the conditional write succeeds
      And the log gives the private state "pending"

    Scenario: A block prevents a new conditional insert
      Given the caller opens a new log
      When the caller records a block
      And the caller attempts a guarded insert
      Then the conditional write is stale

    Scenario: A block also prevents a pending update or an unchanged retry
      Given the caller opens a new log
      When the caller attempts a guarded insert
      Then the conditional write succeeds
      When the caller attempts a guarded update
      Then the conditional write succeeds
      When the caller attempts a guarded retry
      Then the conditional write succeeds
      When the caller records a block
      And the caller opens the log again
      And the caller attempts a guarded update
      Then the conditional write is stale
      When the caller attempts a guarded retry
      Then the conditional write is stale
      And the log gives the private state "pending"

  Rule: A page lists private keys of one width in byte order

    Scenario: Continue a page from an exclusive key after a restart
      Given the caller opens a new log
      When the caller saves private keys of different widths out of order
      And the caller opens the log again
      Then two private keys fit the first page and one remains on the next

  Rule: A journal's committed private values can be read without opening its log

    Scenario: A read of the closed journal gives the committed private values
      Given the caller opens a new log
      When the caller appends "grant" with join progress and private state "redeemed"
      Then the append succeeds
      And a read of the closed journal gives the private state "redeemed"
      And a read of the closed journal gives join progress "awaiting grant"

    Scenario: A read of the closed journal gives nothing for an absent value
      Given the caller opens a new log
      And the private state holds "unused"
      Then a read of the closed journal gives no join progress
