Feature: Hidden retractions and thread roots

  A reader can no longer read the text of a message after a hidden retraction.
  If a thread still refers to the message as its root, the reader sees a placeholder.
  The placeholder keeps the thread and its replies attached to the same root.

  @thread_placeholder
  Scenario: A hidden thread root keeps a placeholder and an isolated message disappears
    Given Alice creates a channel
    And Ben joins as a writer
    When the replicas synchronize
    And Ben sends these messages:
      | Message         | Mention    |
      | Standalone note | No mention |
      | Thread topic    | No mention |
    And the replicas synchronize
    And Alice sends "Reply" as a reply to "Thread topic"
    And the replicas synchronize
    Then the node gives these results for retraction requests:
      | Participant | Message         | Request | Result     |
      | Alice       | Standalone note | hide    | Moderation |
      | Alice       | Thread topic    | hide    | Moderation |

    When the replicas synchronize
    Then Ben does not read "Standalone note"
    And Ben sees a placeholder for "Thread topic"
    And the thread for Ben at "Thread topic" keeps its root and one reply
