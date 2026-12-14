@introduction @recipient
Feature: Recoverable exchange of the chosen contacts

  Scenario Outline: A lost <suite> relay is retried without regenerating the contact
    Given Charlie saves a <suite> request from Alice
    And Charlie approves using Cedar and Alice obtains both approvals
    When both recipients restart and exchange their sealed contacts twice
    And the local handoffs are lost and both recipients restart without redelivery
    Then Bob knows only Cedar's chosen contact and Cedar knows Bob's
    And Bob and Cedar can read their new direct message but Alice and Charlie cannot

    Examples:
      | suite        |
      | Classic      |
      | Post-Quantum |
      | Hybrid       |
