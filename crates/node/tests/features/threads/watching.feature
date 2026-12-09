Feature: Thread watching and addressed reads

  A reply addresses the participants who watch its thread, except the author of that reply.
  The default watch covers the author of the root, participants mentioned in the root, and participants who have replied.
  A participant can start or stop watching the thread, or restore the default watch.
  An explicit mention in a reply can still address a participant who stopped watching.

  # Review whether default watches and explicit watch changes need separate examples.
  @thread_watch @manual_review
  Scenario: A participant who stops watching still receives an explicit mention
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | writer |
      | Cara        | writer |
      | Dan         | writer |
    When the replicas synchronize
    And Alice sends "root" with a mention of Ben
    And the replicas synchronize
    And Cara sends "first" as a reply to "root"
    And the replicas synchronize
    Then the addressed read for Alice returns only "first"
    And the addressed read for Ben returns these messages in order:
      | Message |
      | root    |
      | first   |
    And the addressed read for Cara returns no messages
    And the addressed read for Dan returns no messages
    When Ben sends "second" as a reply to "first"
    And the replicas synchronize
    Then the addressed read for Cara returns only "second"
    And the addressed read for Ben returns these messages in order:
      | Message |
      | root    |
      | first   |
    And the addressed read for Dan returns no messages
    When Dan starts watching the thread at "second"
    Then the watch for Dan at "second" has root "root" and uses an explicit watch
    And the addressed read for Dan returns these messages in order:
      | Message |
      | first   |
      | second  |
    And the watch for Ben at "root" has root "root" and uses the default watch

    When Ben stops watching the thread at "root"
    And Alice sends "third" as a reply to "root"
    And the replicas synchronize
    And Alice sends "fourth" as a reply to "root" with a mention of Ben
    And the replicas synchronize
    Then the addressed read for Ben returns these messages in order:
      | Message |
      | root    |
      | fourth  |
    And the addressed read for Cara returns these messages in order:
      | Message |
      | second  |
      | third   |
      | fourth  |
    And Ben has only the choice to stop watching "root"
    And Activity for Ben shows no watch for these messages:
      | Message |
      | root    |
      | third   |
    And Activity for Dan shows a watch for these messages:
      | Message |
      | root    |
      | third   |

    When Ben restores the default watch for the thread at "root"
    Then the watch for Ben at "root" has root "root" and uses the default watch
    And Ben has no explicit watch choices
    When Cara sends "aside"
    And the replicas synchronize
    Then "aside" does not address Alice
