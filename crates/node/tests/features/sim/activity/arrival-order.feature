Feature: Arrival order in Activity

  Activity shows messages from the most recent arrival at the replica to the earliest arrival.

  @activity_order
  Scenario: The message that arrives last appears first in Activity
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    And the replicas synchronize
    When Ben loses contact with the other replicas
    And Ben sends "@Alice, the report is ready" with a mention of Alice
    And the replicas synchronize at 1 second after setup
    And Cara sends "@Alice, the report is complete" with a mention of Alice
    And the replicas synchronize at 2 seconds after setup
    And the network reconnects
    And the replicas synchronize at 3 seconds after setup
    Then Activity for Alice shows these entries in order:
      | Message                        | Type    |
      | @Alice, the report is ready    | Mention |
      | @Alice, the report is complete | Mention |
