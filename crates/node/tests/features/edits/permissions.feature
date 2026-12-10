Feature: Permission to edit messages

  An author can edit a message while the channel policy permits edits.
  An admin can disable edits for the channel.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize

  @edit_author
  Scenario: Only the author can edit a message
    Given Alice sends "Meeting time"
    And the replicas synchronize
    When Ben changes the text of "Meeting time" to "New meeting time"
    Then the node rejects the edit because only the author can edit

  @edit_policy_admin
  Scenario: A writer cannot disable edits
    When Ben tries to disable edits
    Then the node rejects the policy change because of the role

  @edit_policy
  Scenario: Disabling edits prevents an author from correcting a message
    Given Ben sends "Meeting time"
    When Alice disables edits
    And the replicas synchronize
    And Ben changes the text of "Meeting time" to "New meeting time"
    Then the node rejects the edit because the channel policy disables edits
