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

  Rule: A restored replica enforces a deletion as soon as it holds the proof

    @restore_deletion
    Scenario: A backup taken after purge supplies the deletion to an older backup
      Given the primary identity creates the lifecycle group Release
      And a member backs up the group with a message and a countdown and goes offline
      When the primary identity prepares a deletion
      And the primary identity completes the proof upload
      Then the journal and managed state finish local purge
      When the owner restores a backup taken after purge
      Then the restored daemon holds the signed deletion and refuses group reads
      When the member restores the older backup offline
      Then the member can read the message and the countdown remains
      When the member reconnects to the restored owner with desktop cleanup blocked
      Then the restored daemon holds the signed deletion and refuses group reads
      And the owner sees the member's proof receipt alone
      When the member releases the desktop settings lock
      Then the journal and managed state finish local purge
      And the member's countdown is gone
      And the owner sees the member's proof receipt and signed deletion claim
      When the lifecycle daemon restarts
      Then the restored daemon holds the signed deletion and refuses group reads

  Rule: Only the issuing daemon can answer an unused invitation after deletion

    @offline_issuer
    Scenario Outline: A <format> invitation waits for its issuer while another holder is online
      Given the issuer has given the invitee an unused <format> invitation
      And another member holds the signed deletion while the issuer is offline
      When the invitee tries to join and exchanges messages with the holder in another group
      Then the invitation remains pending without membership or a deletion proof
      When the invitee starts another join after the other holder goes offline
      And the issuer returns and the invitee reconnects
      Then the invitee receives the signed deletion and cannot read the group
      And the journal and managed state finish local purge
      And the channel list omits the deleted group and shows the other join as pending
      When the stopped invitee has a stale join record from before deletion
      Then backup refuses to copy the stale join record
      When the invitee starts again
      Then the journal and managed state finish local purge
      And the channel list omits the deleted group and shows the other join as pending
      And the invitee can back up the journal

      Examples:
        | format  |
        | full    |
        | compact |

  Rule: Deletion preserves the original expiry of each unused compact invitation

    @compact_expiry
    Scenario: The issuer removes only the expired verifier after restart
      Given the issuer gives the invitee two compact invitations with different expiry times
      When the primary identity prepares a deletion
      And the primary identity completes the proof upload
      And the lifecycle daemon restarts
      Then the local lifecycle reports deleted
      And the issuer keeps both verifiers until the first invitation expires
      And the issuer removes only the first verifier
      When the invitee tries the expired invitation
      Then the join fails with invitation_expired without a deletion proof
      When the invitee uses the other invitation
      Then the invitee receives the signed deletion and cannot read the group

  Rule: An expired compact invitation leaves the archive proof pending

    @archive_invitation_expiry
    Scenario: The invitee loses the retry token while the issuer is offline
      Given the issuer gives the invitee two compact invitations with different expiry times
      When the primary identity prepares an archive
      And the primary identity completes the proof upload
      And the invitee tries the first invitation
      Then the join reports archived_channel
      And the invitee awaits history for the signed archive without membership
      When the issuer goes offline
      Then the join stays pending with its retry token until the first invitation expires
      And the invitee discards the retry token and lists the join as expired
      And the invitee awaits history for the signed archive without membership
      When the lifecycle daemon restarts
      Then the invitee lists the expired join and cannot resume it
      And the invitee awaits history for the signed archive without membership
      When the issuer returns and deletes the group
      And the invitee uses the other invitation
      Then the invitee receives the signed deletion and cannot read the group
