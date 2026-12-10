Feature: Changes to channel membership

  An admin can revoke access or lower a member's role.
  A former member's later messages stay outside the channel history.
  Removing an issuer also removes its helpers.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize

  @late_write_after_revocation
  Scenario: Messages sent offline after revocation stay out of history
    Given Ben sends "Earlier report"
    And the replicas synchronize
    When Ben loses contact with the other replicas
    And Alice revokes the access of Ben
    And the replicas synchronize
    And Ben sends "Late report"
    And the network reconnects
    And the replicas synchronize
    Then Alice reads these messages: "Earlier report"

  @issuer_revocation
  Scenario: Revoking an issuer removes its helper
    Given Ben adds Kit as a helper
    And Kit sends "Helper report"
    And the replicas synchronize
    Then the replica for Alice shows Kit as a member

    When Alice revokes the access of Ben
    And the replicas synchronize
    Then the replica for Alice shows Ben and Kit as removed
    And Alice reads these messages: "Helper report"

  @demotion_to_reader
  Scenario: A lower role lets a member and its helper read but prevents new writes
    Given Ben adds Kit as a helper
    And Kit sends "Helper report"
    And the replicas synchronize
    When Alice demotes Ben to a reader
    And the replicas synchronize
    Then Ben reads these messages: "Helper report"
    And Kit reads these messages: "Helper report"

    When Ben tries to send "Writer report"
    Then the node rejects the send request because of the role
    When Kit tries to send "Another helper report"
    Then the node rejects the send request because of the role
