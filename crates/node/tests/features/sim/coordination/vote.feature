Feature: Quorum vote deadlines

  A quorum vote has a threshold for approval and a deadline.
  The vote can remain open while it waits for ballots.
  The quorum can reject the proposal at its deadline if it has too few yes votes.

  @quorum_deadline
  Scenario: The replicas reject the proposal at the deadline after one yes vote
    Given Alice creates a channel
    And Ben, Cara and Dan join as writers
    When Alice opens the vote "Publish?" for writers with a two-thirds threshold and a 1000 millisecond deadline
    And the replicas synchronize
    And Ben votes yes on "Publish?"
    And the replicas synchronize
    Then Alice sees that "Publish?" is open with 1 yes vote

    When the replicas process quorum decisions at 999 milliseconds after setup
    Then Alice sees that "Publish?" is open with 1 yes vote

    When the replicas process quorum decisions at 1000 milliseconds after setup
    Then Alice, Ben, Cara and Dan see that "Publish?" is rejected
