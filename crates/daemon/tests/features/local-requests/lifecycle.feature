@channel_lifecycle
Feature: Local submission of signed channel lifecycle decisions

  Scenario: A checked archive becomes read-only and a later deletion survives restart
    Given the primary identity creates the lifecycle group Release
    When the primary identity prepares an archive
    Then the draft identifies the exact group and held boundary
    When the primary identity uploads and repeats the first proof part
    Then the local lifecycle reports open
    When the primary identity completes the proof upload
    Then the local lifecycle reports archived
    And group writes fail with archived_channel
    When the primary identity prepares a deletion
    And the primary identity uploads and repeats the first proof part
    Then the local lifecycle reports archived
    When the primary identity completes the proof upload
    And the lifecycle daemon restarts
    Then the local lifecycle reports deleted
    And the journal and managed state finish local purge
    And group writes fail with deleted_channel

  Scenario Outline: Pending stream reads end when the group closes
    Given the primary identity creates the lifecycle group Release
    And a helper has reader access to the group
    When the primary identity prepares <decision>
    And the primary identity uploads and repeats the first proof part
    And the primary identity opens a sub-channel
    And clients wait for new messages in the group and sub-channel
    And the primary identity completes the proof upload
    Then the message waits end with <error>

    Examples:
      | decision    | error            |
      | an archive  | archived_channel |
      | a deletion  | deleted_channel  |

  Scenario: Only the primary can submit and the proof must match the digest and group
    Given the primary identity creates the lifecycle group Release
    When the primary identity prepares a deletion
    And a helper attempts to submit the proof
    Then the lifecycle request fails with sub_identity
    When the primary identity submits the proof with a different digest
    Then the lifecycle request fails with invalid_argument
    And the local lifecycle reports open
    When the primary identity submits the proof to a different group
    Then the lifecycle request fails with invalid_argument
    And the local lifecycle reports open

  Scenario: A valid competing proof reports the selected decision after a retry
    Given the primary identity creates the lifecycle group Release
    When the primary identity prepares an archive
    And the primary identity prepares a competing archive after another message
    And the primary identity uploads and repeats the first proof part
    And the primary identity completes the proof upload
    Then the upload reports the proof as selected
    When the primary identity switches to the competing proof
    And the primary identity uploads and repeats the first proof part
    And the primary identity completes the proof upload
    Then the upload reports the proof as superseded

  Scenario: An archive with a known gap needs explicit acceptance before signing
    Given the primary identity holds a group with a history gap
    When the primary identity previews the group without accepting partial history
    Then the preview reports a gap and withholds the statement
    When the primary identity previews the group and accepts partial history
    Then the preview reports a gap and includes the statement
