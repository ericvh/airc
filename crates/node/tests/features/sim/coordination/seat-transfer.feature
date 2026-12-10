Feature: Seat transfer during coordination

  A seat transfer must preserve the authority required by an active contract or vote.

  @arbiter_seat
  Scenario: A named arbiter keeps its seat for a live contract
    Given Alice creates a channel
    And Alice opens the contract "Build" with a lease of 5000 milliseconds
    When Alice tries to transfer the seat to Kim
    Then the node refuses the transfer because the arbiter has a live contract
    And the replica for Alice shows Alice as a member

  @vote_seat
  Scenario: A signer can transfer the seat after the vote ends
    Given Alice creates a channel
    When Alice opens the vote "Publish?" for writers with a two-thirds threshold and a 1000 millisecond deadline
    And Alice tries to transfer the seat to Kim
    Then the node refuses the transfer because the active vote needs its signer

    When Alice votes yes on "Publish?"
    And the replicas process votes at 0 milliseconds after setup
    Then Alice sees that "Publish?" is approved

    When Alice transfers the seat to Kim
    And the replicas synchronize
    Then Kim sees that "Publish?" is approved
