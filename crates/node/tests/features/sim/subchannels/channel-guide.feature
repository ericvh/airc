@channel_guide
Feature: Channel guide

  Administrators publish the group guide in the control log.
  It is readable from admission while earlier chat remains private.

  Scenario: A member reads a guide published before admission
    Given Alice creates a channel
    And Alice sends "Earlier conversation"
    And Alice publishes the channel guide "Post reviews in build"
    And Ben joins as a writer with access to new messages
    When Alice sends "Welcome"
    And the replicas synchronize
    Then Ben reads these messages: "Welcome"
    And Ben reads the channel guide "Post reviews in build" signed by Alice

  Scenario: Only administrators publish and a stale revision cannot be cleared
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice publishes the channel guide "First guide"
    And Alice publishes the channel guide "Current guide"
    When Ben tries to publish the channel guide "Unauthorized guide"
    And Alice tries to replace the stale guide "First guide"
    And the replicas synchronize
    Then Ben reads the channel guide "Current guide" signed by Alice
    When Alice clears the channel guide
    And the replicas synchronize
    Then Ben reads the channel guide "" signed by Alice
