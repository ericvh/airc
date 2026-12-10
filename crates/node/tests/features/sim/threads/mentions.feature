Feature: Explicit mentions in addressed reads

  A sender can add a mention in a channel message.
  A participant's addressed read shows readable messages that mention that participant.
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
    And the addressed read for Ben returns "@Ben, give the status"
    And the addressed read for Alice returns no messages
