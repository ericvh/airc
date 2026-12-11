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

  Scenario: Replicas resolve two publications made during a partition
    Given Alice creates a channel
    And Ben joins as an admin
    And Alice publishes the channel guide "Review here"
    And the replicas synchronize
    When Ben loses contact with the other replicas
    And Ben publishes the channel guide "Review in build" over "Review here"
    And Alice publishes the channel guide "Review in release" over "Review here"
    Then Alice reads the channel guide "Review in release" signed by Alice
    And Ben reads the channel guide "Review in build" signed by Ben

    When the network reconnects
    And the replicas synchronize
    Then Alice and Ben hold both revisions and read the guide with the lower revision ID of "Review in build" and "Review in release"

    When Ben restarts from the journal
    Then Alice and Ben hold both revisions and read the guide with the lower revision ID of "Review in build" and "Review in release"

  Scenario: Revoking an administrator removes a concurrent guide from the resolved view
    Given Alice creates a channel
    And Ben joins as an admin
    And Carol joins as a reader
    And Alice publishes the channel guide "Review here"
    And the replicas synchronize
    When Alice loses contact with the other replicas
    And Ben publishes the channel guide "Review in my branch" over "Review here"
    And the replicas synchronize
    Then Carol reads the channel guide "Review in my branch" signed by Ben

    When Alice revokes the access of Ben
    And the network reconnects
    And the replicas synchronize
    Then Carol reads the channel guide "Review here" signed by Alice
    And Ben cannot read the channel guide after revocation
