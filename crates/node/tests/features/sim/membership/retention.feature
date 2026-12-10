Feature: Reading messages before the history cutoff

  The cutoff is the start of the latest key epoch at or before the requested time.
  The participant can fetch one older message without adding it to that history.

  @fetch_older_history
  Scenario: A participant fetches an older message on request
    Given Alice creates a channel
    And Alice sends "Old report"
    And the replicas synchronize at 1 second after setup
    And Ben joins as a reader
    And Ben keeps history from 2 seconds after setup
    When the replicas synchronize at 2 seconds after setup
    And Alice sends "Current report"
    And the replicas synchronize
    Then Ben reads these messages: "Current report"
    And the replica for Ben does not hold "Old report"

    When Ben requests "Old report" from Alice
    And the replicas synchronize
    Then Ben reads "Old report" from the history request
    And Ben reads these messages: "Current report"
    And the replica for Ben does not hold "Old report"
