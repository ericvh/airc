@removal
Feature: Checkpoint privacy

  Rule: A retraction keeps the header and removes the ciphertext

    Scenario: Remove a chat from a checkpoint
      Given a checkpoint containing a sealed chat
      Then the journal contains the chat ciphertext
      When the author retracts the chat through the driver
      And I finish compaction
      Then no 16-byte sequence of the ciphertext remains in the database or WAL
      When I close the journal
      Then no 16-byte sequence of the ciphertext remains in the database or WAL
      When I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
      And only the message header survives restart

  Rule: A new checkpoint seals an older moderation notice

    Scenario: Keep the original upgrade backup and seal the live notice
      Given journal 28 with a clear moderation notice
      Then the clear reason is present in the live journal
      When I open the journal
      And I replace the clear notices twice
      Then the clear reason is absent in the live journal
      When I close the journal
      Then the clear reason is absent in the live journal
      When I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
      And the sealed checkpoint restores the original notice
      And the old backup alone contains the clear reason after copying
