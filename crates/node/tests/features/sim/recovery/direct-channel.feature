Feature: Direct channels after owner recovery

  A certified cutover closes the source to new messages.
  The recovered key can send in a new direct channel with the other participant.
  The other participant can deliver the source history keys to the recovered key.

  @direct_recovery
  Scenario: The recovered owner exchanges new messages and regains access to the source
    Given Alice and Ben exchange "Before the recovery" and "Reply" in a direct channel
    When Alice recovers to a new owner key
    And Alice and Ben certify and apply the direct channel cutover
    And Ben tries to send "Too late" in the direct source
    Then the source directs Ben to the direct successor

    When Alice sends "After the recovery" with the recovered key
    And the direct replicas synchronize
    And Ben sends "Welcome back" in the direct successor
    And the direct replicas synchronize
    Then Alice and Ben read the direct successor messages in this order:
      | Message            |
      | After the recovery |
      | Welcome back       |
    And the original key for Alice reads no messages in the direct successor
    And the recovered key for Alice reads no messages in the direct source

    When Ben delivers the source history keys to Alice's recovered key
    And the direct replicas synchronize
    Then Alice's recovered key reads the direct source messages in this order:
      | Message             |
      | Before the recovery |
      | Reply               |
