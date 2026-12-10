Feature: Quorum vote deadlines

  A quorum vote has a threshold for approval and a deadline.
  The vote can remain open while it waits for ballots.
  If the deadline passes before enough eligible owners vote yes, the quorum can decide against the proposal.

  @quorum_deadline
  Scenario: The replicas reject the proposal at the deadline after one yes vote
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
      | Dan         | writer |
    When Alice opens the vote "Publish?" for writers with a two-thirds threshold and a 1000 millisecond deadline
    And the replicas synchronize
    And Ben votes yes on "Publish?"
    And the replicas synchronize
    Then Alice sees that "Publish?" is open with 1 yes vote

    When the replicas process votes at 999 milliseconds after setup
    Then Alice sees that "Publish?" is open with 1 yes vote

    When the replicas process votes at 1000 milliseconds after setup
    Then Alice, Ben, Cara and Dan see that "Publish?" is rejected
