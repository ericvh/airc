Feature: Hidden retractions and thread roots

  A reader can no longer read the text of a message after a hidden retraction.
  A reader sees a placeholder if the message is the root of a thread with replies.
  The placeholder keeps the thread and its replies attached to the same root.

  @thread_placeholder
  Scenario: A hidden thread root keeps a placeholder and an isolated message disappears
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben sends these messages:
      | Message         |
      | Standalone note |
      | Thread topic    |
    And the replicas synchronize
    When Alice sends "Reply" as a reply to "Thread topic"
    And these participants make retraction requests and get these results:
      | Participant | Message         | Request | Result     |
      | Alice       | Standalone note | hide    | Moderation |
      | Alice       | Thread topic    | hide    | Moderation |
    And the replicas synchronize
    Then Ben does not read "Standalone note"
    And Ben sees a placeholder for "Thread topic"
    And the thread for Ben at "Thread topic" keeps its root and one reply
