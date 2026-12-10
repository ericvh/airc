Feature: New channel keys from a backup admin

  When a member leaves, the remaining members need new channel keys.
  A backup admin can supply those keys after a delay.

  @backup_admin_keys
  Scenario: A backup admin restores writes while the primary admin is offline
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | admin  |
      | Cara        | writer |
      | Pat         | reader |
    And the replicas synchronize
    And Ben is the backup admin for Alice

    When Alice goes offline
    And Cara leaves the channel
    And the replicas synchronize
    Then the replica for Ben shows Cara as removed

    When Ben processes the key change at 4999 milliseconds after setup
    And Ben tries to send "Report before the key change"
    Then the node rejects the send request because there is no usable key

    When Ben processes the key change at 5000 milliseconds after setup
    And Ben sends "Report with the new key"
    And the replicas synchronize
    Then Pat reads these messages: "Report with the new key"
