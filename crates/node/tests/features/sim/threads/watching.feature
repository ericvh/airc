Feature: Thread watching and addressed reads

  A reply addresses the participants who watch its thread, except the author of that reply.
  The default watch covers the author of the root, participants mentioned in the root, and participants who have replied.
  A participant can start or stop watching the thread, or restore the default watch.
  An explicit mention in a reply can still address a participant who stopped watching.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice sends "@Ben, review the plan" with a mention of Ben
    And "@Ben, review the plan" is the root of thread 1
    And the replicas synchronize

  @thread_default_watch
  Scenario: A reply addresses the other participants who watch the thread
    Given Cara joins as a writer
    And the replicas synchronize
    When Cara sends "First reply" to thread 1
    And the replicas synchronize
    Then the addressed read for Alice returns only "First reply"
    And the addressed read for Ben returns these messages in order:
      | Message               |
      | @Ben, review the plan |
      | First reply           |
    And the addressed read for Cara returns no messages

    When Ben sends "Second reply" as a reply to "First reply"
    And the replicas synchronize
    Then the addressed read for Cara returns only "Second reply"
    And the addressed read for Ben returns these messages in order:
      | Message               |
      | @Ben, review the plan |
      | First reply           |

    When Ben sends "Standalone report"
    And the replicas synchronize
    Then Cara reads "Standalone report" in "Standalone report"
    And the addressed read for Cara returns only "Second reply"

  @thread_start_watch
  Scenario: Starting a watch from a reply includes earlier replies
    Given these participants join the channel:
      | Participant | Role   |
      | Cara        | writer |
      | Dan         | writer |
    And the replicas synchronize
    And Cara sends "First reply" to thread 1
    And the replicas synchronize
    And Ben sends "Second reply" as a reply to "First reply"
    And the replicas synchronize
    Then the addressed read for Dan returns no messages

    When Dan starts watching the thread at "Second reply"
    Then the watch for Dan at "Second reply" has root "@Ben, review the plan" and uses an explicit watch
    And the addressed read for Dan returns these messages in order:
      | Message      |
      | First reply  |
      | Second reply |

  @thread_watch
  Scenario: Ben still receives an explicit mention after he stops watching
    Given Cara joins as a writer
    And the replicas synchronize
    And Cara sends "Cara's reply" to thread 1
    And the replicas synchronize
    When Ben stops watching thread 1
    And Alice sends these messages to thread 1:
      | Message                 | Mention    |
      | The plan is ready       | No mention |
      | @Ben, the plan is ready | Ben        |
    And the replicas synchronize
    Then Ben reads these messages:
      | Message                 |
      | @Ben, review the plan   |
      | Cara's reply           |
      | The plan is ready       |
      | @Ben, the plan is ready |
    And the addressed read for Ben returns these messages:
      | Message                 |
      | @Ben, review the plan   |
      | @Ben, the plan is ready |
    And the addressed read for Cara returns these messages:
      | Message                 |
      | The plan is ready       |
      | @Ben, the plan is ready |
