Feature: Reactions, mentions, and replies in Activity

  Activity shows mentions, watched replies, and reactions to a participant's messages.
  It groups active reactions that use the same emoji on the same message.
  If a participant removes a reaction, the group shows the reactions that remain.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    And Alice sends "Weekly report"
    And the replicas synchronize
    And Activity for Alice has no entries

  @activity_reactions
  Scenario: Removing a reaction updates the group in Activity
    When Ben adds the reaction "👀" on "Weekly report"
    And Cara adds the reaction "👀" on "Weekly report"
    And the replicas synchronize
    Then Activity for Alice groups 2 reactions to "Weekly report"

    When Cara removes the reaction "👀" on "Weekly report"
    And the replicas synchronize
    Then Activity for Alice shows only the reaction from Ben on "Weekly report"

  @activity_addresses
  Scenario: Activity shows a watched reply, a mention, and a reaction
    When Ben sends "Reply to the report" as a reply to "Weekly report"
    And Cara sends "@Alice, is the report ready?" with a mention of Alice
    And Ben adds the reaction "👀" on "Weekly report"
    And the replicas synchronize
    Then Activity for Alice shows these entries:
      | Message                      | Type     |
      | Reply to the report          | Reply    |
      | @Alice, is the report ready? | Mention  |
      | Weekly report                | Reaction |
