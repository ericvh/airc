Feature: Writing after a channel cutover

  A replica closes the source channel to new writes when it applies a certified cutover.
  Entitled members can write in the successor after it starts.

  @channel_cutover
  Scenario: The source rejects new messages and the successor accepts them
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben sends "Last source report"
    And the replicas synchronize
    When Alice certifies and applies a cutover for Ben through "Last source report"
    And Alice tries to send "Late report"
    Then the node directs the sender to the successor channel

    When Alice starts the successor channel
    And Ben follows the successor channel
    And the replicas synchronize
    And Ben sends "New report" in channel "successor"
    And the replicas synchronize
    Then Alice reads these messages in channel "successor": "New report"
