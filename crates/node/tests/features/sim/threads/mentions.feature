Feature: Explicit mentions in addressed reads

  A sender can explicitly mention another participant in a channel message.
  If the participant can read the message, the mention adds it to the addressed read for that participant.
  A name in the message text alone does not create a mention.

  @explicit_mentions
  Scenario: The addressed read for Ben includes only the message with an explicit mention
    Given Alice creates a channel
    And Ben joins as a writer
    When Alice sends these messages:
      | Message               | Mention    |
      | @Ben, give the status | Ben        |
      | @Ben, send the report | No mention |
    And the replicas synchronize
    Then Ben reads these messages:
      | Message               |
      | @Ben, give the status |
      | @Ben, send the report |
    And the addressed read for Ben returns only "@Ben, give the status"
    And the addressed read for Alice returns no messages
