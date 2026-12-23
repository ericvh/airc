Feature: Channel history after owner recovery

  A device can hold the encrypted source entries before it has keys to read them.
  An entitled observer can deliver the history keys or create a history archive.

  Rule: The recovered device needs the keys to read the encrypted entries

    Background:
      Given a device holds the recovered key for a certified cutover with pinned owner history

    @new_key_source_delivery
    Scenario: The device receives the source message before it receives the key
      When the recovered device follows the source channel
      And the recovery replicas synchronize
      Then the recovered device holds the encrypted body of "Before the recovery"
      And the recovered device reads no messages in the source history

    @recovered_owner_history
    Scenario: The observer gives the recovered device access to earlier history
      When the recovered device follows the source channel
      And the recovery replicas synchronize
      And the recovered device starts the successor channel
      And the recovery replicas synchronize
      Then the recovered device holds the encrypted body of "Before the recovery"
      And the recovered device reads no messages in the source history

      When the observer delivers the source history keys
      And the recovery replicas synchronize
      Then the recovered device reads "Before the recovery" in the source history

  Rule: Deletion closes the source but keeps signed key deliveries in the successor

    Background:
      Given a device holds the recovered key for a certified cutover with pinned owner history
      When the recovered device follows the source channel
      And the recovery replicas synchronize
      And the recovered device starts the successor channel
      And the recovery replicas synchronize
      Then the recovered device holds the encrypted body of "Before the recovery"
      And the recovered device reads no messages in the source history

      When the observer delivers the source history keys

    @deleted_source_delivery
    Scenario: A delivery reaches the recovered device after source deletion
      When the recovered device records the source deletion before the delivery arrives
      Then the recovered device refuses history requests for "Before the recovery" in the deleted source
      When the recovery replicas synchronize
      Then the recovered device holds the signed delivery in the successor
      And the recovered device refuses history requests for "Before the recovery" in the deleted source
      When the recovered device purges the source
      Then the incremental checkpoint keeps only successor entries
      When the recovered device restarts from the incremental checkpoint
      Then the recovered device holds the signed delivery in the successor
      And the recovered device refuses history requests for "Before the recovery" in the deleted source

    @deleted_source_journal_replay
    Scenario: A journal replay before purge keeps the delivery and the deleted source closed
      When the recovered device records the source deletion before the delivery arrives
      And the recovery replicas synchronize
      Then the recovered device holds the signed delivery in the successor
      When the recovered device restarts from its journal
      Then the recovered device holds the signed delivery in the successor
      And the recovered device refuses history requests for "Before the recovery" in the deleted source

    @held_source_delivery
    Scenario: Deletion closes history that the recovered device could already read
      When the recovery replicas synchronize
      Then the recovered device holds the signed delivery in the successor
      And the recovered device reads "Before the recovery" in the source history

      When the recovered device records the source deletion after the delivery arrives
      Then the recovered device refuses history requests for "Before the recovery" in the deleted source
      And the recovered device holds the signed delivery in the successor
      When the recovered device purges the source
      Then the incremental checkpoint keeps only successor entries
      When the recovered device restarts from the incremental checkpoint
      Then the recovered device holds the signed delivery in the successor
      And the recovered device refuses history requests for "Before the recovery" in the deleted source

  Rule: An archive can supply history without pinned owner history

    Background:
      Given a device holds the recovered key for a certified cutover without pinned owner history

    @recovered_history_archive
    Scenario: The device reads the source history after importing an archive
      When the observer creates a history archive for the recovered key
      And the recovered device imports the history archive
      Then the recovered device reads "Before the recovery" in the source history

    @resume_history_archive
    Scenario: The device completes a multipart archive import after a restart
      When the observer creates a multipart history archive for the recovered key
      And the recovered device imports the archive manifest
      And the recovered device imports the first archive part
      Then the archive import is incomplete and adds entries

      When the recovered device restarts from its journal
      And the recovered device imports the archive manifest
      And the recovered device imports the first archive part
      Then the archive import is incomplete and adds no entries

      When the recovered device imports the remaining archive parts
      Then the archive import is complete
      And the recovered device reads "Before the recovery" in the source history

  Rule: A recovered device cannot resume an archive import after source deletion

    @deleted_source_archive
    Scenario: Deletion interrupts the import after the first part
      Given a device holds the recovered key for a certified cutover without pinned owner history
      When the observer creates a multipart history archive for the recovered key
      And the recovered device imports the archive manifest
      And the recovered device imports the first archive part
      Then the archive import is incomplete and adds entries

      When the recovered device records the source deletion
      Then the recovered device refuses the manifest and all archive parts for the deleted source
      And the recovered device refuses history requests for "Before the recovery" in the deleted source

      When the recovered device restarts from its journal
      Then the recovered device refuses the manifest and all archive parts for the deleted source
      And the recovered device refuses history requests for "Before the recovery" in the deleted source
