Feature: Delegation after owner recovery

  Recovery retires the former owner key.
  Existing channel history stays readable, but the retired key cannot authorize new grants.

  @retired_delegation
  Scenario: The node refuses a new grant from a retired key and preserves earlier history
    Given a delegate belongs to a channel under the original owner key
    And the delegate sends "Earlier report" before recovery
    When the owner recovers to a new key
    And the admin tries to admit another delegate of the retired key
    Then the node rejects the grant because the signing key is retired
    And the admin still reads "Earlier report"
