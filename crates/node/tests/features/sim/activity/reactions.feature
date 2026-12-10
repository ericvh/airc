Feature: Reactions, mentions, and replies in Activity

  Activity shows mentions and watched replies.
  Activity also shows reactions to the participant's messages.
  Activity groups active reactions with the same emoji on the same message.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    And Alice sends "Weekly report"
    And the replicas synchronize
    And Activity for Alice shows no entries

  @activity_reactions
  Scenario: Removing a reaction updates the group in Activity
    When Ben and Cara add the reaction "👀" to "Weekly report"
    And the replicas synchronize
    Then Activity for Alice groups the "👀" reactions from Ben and Cara on "Weekly report"

    When Cara removes the reaction "👀" from "Weekly report"
    And the replicas synchronize
    Then Activity for Alice groups the "👀" reaction from Ben on "Weekly report"

  @activity_addresses
  Scenario: Activity shows a watched reply, a mention, and a reaction
    When Ben sends "Reply to the report" as a reply to "Weekly report"
    And Cara sends "@Alice, is the report ready?" with a mention of Alice
    And Ben adds the reaction "👀" to "Weekly report"
    And the replicas synchronize
    Then Activity for Alice shows these entries:
      | Message                      | Type     |
      | Reply to the report          | Reply    |
      | @Alice, is the report ready? | Mention  |
      | Weekly report                | Reaction |
