Feature: Channel history after owner recovery

  A new key can receive source entries before it can read their contents.
  The recovered owner can receive the history keys from an entitled member.
  A history archive can also give the recovered device access.

  @recovered_owner_history
  Scenario: An entitled observer gives the recovered owner access to earlier history
    Given a device has the recovered key for a channel with a certified cutover and pinned owner history
    When the recovered device follows the source channel
    And the recovery replicas synchronize
    And the recovered device starts the successor channel
    And the recovery replicas synchronize
    Then the recovered device holds the encrypted body of "Before the recovery" and reads no source messages

    When the observer delivers the source history keys
    And the recovery replicas synchronize
    Then the recovered device reads "Before the recovery" in the source history

  @new_key_source_delivery
  Scenario: A device receives the source message before it receives the key
    Given a device has the recovered key for a channel with a certified cutover and pinned owner history
    When the recovered device follows the source channel
    And the recovery replicas synchronize
    Then the recovered device holds the encrypted body of "Before the recovery" and reads no source messages

  @recovered_history_archive
  Scenario: A device reads the source history after importing an archive
    Given a device has the recovered key for a channel with a certified cutover
    When the observer creates a history archive for the recovered key
    And the recovered device imports the history archive
    Then the recovered device reads "Before the recovery" in the source history
