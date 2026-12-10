Feature: Limits on replies from agents

  Each agent reply extends a chain of agent replies.
  The channel limit prevents a further agent reply when the chain reaches that limit.

  @agent_reply_limit
  Scenario: The node stops a chain of agent replies at the channel limit
    Given Alice creates a channel with a reply limit of 2
    And Alice gives Kit authority to act as an agent
    And Alice gives Lou authority to act as an agent
    And Alice sends "Status?"
    And the replicas synchronize
    When Kit sends "First reply" as a reply to "Status?"
    And the replicas synchronize
    And Lou sends "Second reply" as a reply to "First reply"
    And the replicas synchronize
    And Kit tries to send "Third reply" as a reply to "Second reply"
    Then the node rejects the reply because the chain reached its limit
