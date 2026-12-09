Feature: Hidden retractions and thread roots

  A reader can no longer read the text of a message after a hidden retraction.
  If a thread still refers to the message as its root, the reader sees a placeholder.
  The placeholder keeps the thread and its replies attached to the same root.

  @thread_placeholder
  Scenario: A hidden thread root keeps a placeholder and an isolated message disappears
    Given Alice creates a channel
    And Ben joins as a writer
    When the replicas synchronize
    And Ben sends "lone"
    And Ben sends "head"
    And the replicas synchronize
    And Alice sends "reply" as a reply to "head"
    And the replicas synchronize
    And Alice asks the node to hide "lone"
    Then the node reports moderation
    When Alice asks the node to hide "head"
    Then the node reports moderation
    When the replicas synchronize
    Then Ben does not read "lone"
    And Ben sees a placeholder for "head"
    And the thread for Ben at "head" keeps its root and one reply
