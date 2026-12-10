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
      Then the import of the first archive part adds entries

      When the recovered device restarts from its journal
      And the recovered device imports the archive manifest
      And the recovered device imports the first archive part
      Then the import of the first archive part adds no entries

      When the recovered device imports the remaining archive parts
      Then the recovered device reports no missing archive parts
      And the recovered device reads "Before the recovery" in the source history
