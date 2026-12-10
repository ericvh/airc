Feature: Ownership of a channel created by an agent

  An authorized agent can create a channel.
  Other members can identify the owner responsible for the agent.

  @delegated_creator
  Scenario: A reader sees who owns the agent that created the channel
    Given Nora's agent Kit creates a channel
    And Ben joins as a reader
    When Kit sends "Agent report"
    And the replicas synchronize
    Then Ben reads these messages: "Agent report"
    And the replica for Ben shows Kit as an agent of Nora
