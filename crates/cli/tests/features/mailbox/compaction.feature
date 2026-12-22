@mailbox_compaction @unix
Feature: Compaction of a mailbox journal at shutdown

  A mailbox writes a checkpoint and then compacts its journal when it stops.
  Another process that reads the journal can prevent the compaction.

  Rule: A failed compaction leaves the committed checkpoint available

    Scenario: Another process reads the journal while the mailbox stops
      Given Alice starts a daemon on loopback
      And Alice creates a channel
      And Alice authorizes the mailbox
      And Alice sends "Stored report"
      And the mailbox holds the header and body of "Stored report"
      And another process reads entries after the last checkpoint of the mailbox journal
      When the mailbox stops
      Then the log of the stopped mailbox contains "database compaction failed"
      When the other process stops reading
      Then the mailbox journal has a checkpoint and no later entries
      And the mailbox holds the header and body of "Stored report"
