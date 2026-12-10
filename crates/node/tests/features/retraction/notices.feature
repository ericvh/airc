Feature: Moderation notices to authors and issuers

  A moderation retraction sends a notice to the message author or the issuer of its helper.
  The notice waits if the moderator cannot write the direct channel.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize

  @helper_issuer_retraction
  Scenario: An issuer can retract its helper's message
    Given Ben adds Kit as a helper
    And Kit sends "Helper report"
    And the replicas synchronize
    When Ben asks the node to retract "Helper report"
    Then the node reports a self retraction
    When the replicas synchronize
    Then the replica for Alice holds only the header of "Helper report"

  @helper_moderation_notice
  Scenario: The issuer receives the notice for a moderated helper message
    Given Ben adds Kit as a helper
    And Ben sends "Writer report"
    And Kit sends "Helper report"
    And the replicas synchronize
    When Alice asks the node to retract "Helper report"
    Then the node reports moderation
    When the replicas synchronize
    Then Ben receives a moderation notice from Alice for "Helper report"
    And the replica for Alice holds only the header of "Helper report"

  @pending_moderation_notice
  Scenario: A notice reaches the former member after they rejoin
    Given Ben sends "Old report"
    And the replicas synchronize
    When Alice revokes the access of Ben
    And the replicas synchronize
    And Alice asks the node to retract "Old report"
    Then the node reports moderation
    And the node for Alice keeps a pending notice for Ben about "Old report"

    When Alice gives Ben the writer role with access to the full history
    And the replicas synchronize
    And Ben sends "Confirm my key"
    And the replicas synchronize
    And Alice processes pending notices
    And the replicas synchronize
    Then Ben receives a moderation notice from Alice for "Old report"
