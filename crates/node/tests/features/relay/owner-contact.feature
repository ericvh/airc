Feature: Owner key history through a relay

  A pinned contact can learn an owner key recovery through a relay.
  The contact can verify the recovered key without a shared channel.

  @relay_owner_recovery
  Scenario: A pinned contact learns the recovered key without a shared channel
    Given Alice uses the relay
    And Ben uses the relay
    And Alice holds a recovered owner key
    And Ben pins the original enrollment of that owner
    And Alice shares the owner key history with Ben
    Then Ben sees the original owner key

    When Ben watches the owner at the endpoint for Alice
    Then Ben learns the recovered owner key
    And the replicas for Alice and Ben have no channels
