Feature: Owner key history through a relay

  A relay can deliver signed owner history.
  A pinned contact can verify a recovered key without a shared channel.

  @relay_owner_recovery
  Scenario: A pinned contact learns the recovered key without a shared channel
    Given Alice and Ben use the relay
    And Alice holds a recovered owner key
    And Ben pins the original enrollment of that owner
    And Alice shares the owner key history with Ben
    Then Ben sees the original owner key

    When Ben watches the owner's history at Alice's endpoint
    Then Ben learns the recovered owner key
    And the replicas for Alice and Ben have no channels
