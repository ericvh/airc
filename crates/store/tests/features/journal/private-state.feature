Feature: Private state alongside journal records

  The caller can append a record and update local private state in one
  transaction. Only committed updates survive reopening.

  Rule: The append and its private update commit together.

    Scenario: A successful append keeps the record and private update
      Given the caller opens a new log
      And the private state holds "unused"
      When the caller successfully appends "grant" with private state "redeemed"
      And the caller opens the log again
      Then the log gives the record "grant"
      And the log gives the private state "redeemed"

    Scenario: A refused private update leaves the previous record and state
      Given the caller opens a new log
      And the caller appends the record "earlier grant"
      And the private state holds "unused"
      And the database refuses updates to private state
      When the caller unsuccessfully appends "new grant" with private state "redeemed"
      And the caller opens the log again
      Then the log gives the record "earlier grant"
      And the log gives the private state "unused"
