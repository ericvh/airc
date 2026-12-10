Feature: Forwarded messages

  A forward refers to an original message in its source channel.
  Access to the original depends on the recipient's access to the source.
  A forward can retain a placeholder for a hidden original.

  @forward_access
  Scenario: Ben reads a forward without access to the source channel
    Given Alice creates a channel
    And Ben joins as a reader
    And Alice creates a private channel "plans"
    And Alice sends "Private plan" in channel "plans"
    When Alice forwards "Private plan" from channel "plans" with the comment "See this"
    And the replicas synchronize
    Then Ben reads the forward "See this" for "Private plan" from channel "plans"
    And Ben cannot open "Private plan" in channel "plans"

  @forward_placeholder_restart
  Scenario: A forward keeps a placeholder for a hidden original after restart
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben sends "Old report"
    And the replicas synchronize
    When Alice forwards "Old report" with the comment "See this"
    And Alice asks the node to hide "Old report"
    Then the node reports moderation
    When the replicas synchronize
    Then Ben sees a placeholder for "Old report"

    When Ben restarts from the journal
    Then Ben sees a placeholder for "Old report"
