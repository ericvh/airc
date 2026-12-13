@record
Feature: Driver records

  Rule: Each append keeps the previous entries in order

    Scenario: An empty event after different record kinds
      When I open the journal
      Then the journal tail has 0 records
      When the driver records an envelope
      And the driver records a fork
      And the driver records a renewal
      And the driver records nothing
      And I open the journal
      Then the journal tail has 3 records
      And the journal tail matches the driver records in order

    Scenario: A mixed batch is one driver event
      When I open the journal
      And the driver records all three kinds together
      And the driver records nothing
      And I open the journal
      Then the journal tail has 3 records
      And the journal tail matches the driver records in order

  Rule: A driver that gives the IDs of its envelope records writes each entry once

    The append writes the entry's checkpoint row and a record that names
    it. The next checkpoint writes no row for the entry, and a restart
    reads the entry from its row.

    Scenario: A chat recorded with its ID is written once, as its row
      Given a driver recording a new group
      When the driver records a chat with its ID
      Then the next checkpoint writes no row for the chat
      When I open the journal
      Then the journal tail names the chat's row
      And the chat's row leaves out its author's key, which a row of the channel holds
      And the chat survives

  Rule: Retention changes checkpoint the replica immediately

    Scenario: Change retention before the periodic checkpoint
      Given a driver recording a new group
      When the driver sets the retention cutoff to 42
      And I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
      And the restored retention cutoff is 42

    Scenario: A retention change between two chats checkpoints the entire event
      Given a driver recording a new group
      When the driver records two chats with a retention cutoff of 42 between them
      And I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
      And the restored retention cutoff is 42
      And both chats after the cutoff survive in order

  Rule: An interrupted append cannot commit part of a driver event

    Scenario: The second write in a batch fails
      When I open the journal
      And the driver records a renewal
      And the journal refuses the second write of the next mixed batch
      Then the driver reports the refused write
      When I open the journal
      Then the journal tail has 1 record
      And the journal tail matches the driver records in order
