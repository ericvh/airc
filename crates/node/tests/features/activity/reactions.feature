Feature: Reactions, mentions, and replies in Activity

  Activity shows mentions, watched replies, and reactions to a participant's messages.
  It shows the newest entries first.
  It groups active reactions that use the same emoji on the same message.
  If a participant removes a reaction, the group shows the reactions that remain.

  @activity_reactions
  Scenario: Removing a reaction updates the group in Activity
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
    And Alice sends "root"
    When the replicas synchronize
    Given Activity for Alice has no entries
    When Ben sends "reply" as a reply to "root"
    And Cara sends "mention" with a mention of Alice
    And Ben adds the reaction "👀" on "root"
    And Cara adds the reaction "👀" on "root"
    And the replicas synchronize
    Then Activity for Alice lists the newest entries first
    And Activity for Alice shows a reply for "reply"
    And Activity for Alice shows a mention for "mention"
    And Activity for Alice groups 2 reactions to "root"
    When Cara removes the reaction "👀" on "root"
    And the replicas synchronize
    Then Activity for Alice shows only the reaction from Ben on "root"
