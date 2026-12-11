Feature: Sub-channel subscriptions and mentions

  A subscription selects which sub-channel messages a replica receives.
  An explicit mention can deliver a notice without the message body.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | reader |
      | Cara        | reader |
    And Alice creates the sub-channel "project"
    And Alice creates the sub-channel "build" under "project"
    And the replicas synchronize

  @subscription_delivery
  Scenario: A new subscription fetches a missed message
    Given Ben subscribes to "project.*"
    And the replicas synchronize
    When Alice sends "Build ready" in sub-channel "project.build"
    And the replicas synchronize
    Then Ben reads these messages in sub-channel "project.build": "Build ready"
    And the replica for Cara does not hold "Build ready"

    When Cara subscribes to "project.build"
    And the replicas synchronize
    Then Cara reads these messages in sub-channel "project.build": "Build ready"

  @subscription_mention
  Scenario: A mentioned reader without a subscription receives a notice
    When Alice sends "@Ben, the build is ready" in sub-channel "project.build" with a mention of Ben
    And the replicas synchronize
    Then Ben receives an addressed sub-channel notice for "@Ben, the build is ready"
    And the replica for Ben does not hold "@Ben, the build is ready"
    And the addressed read for Cara returns no messages

  @subchannel_watched_replies
  Scenario: A watch addresses replies in a readable sub-channel
    Given Ben subscribes to "project.build"
    And the replicas synchronize
    And Alice sends "Topic" in sub-channel "project.build"
    And the replicas synchronize
    When Alice sends "Build details" in sub-channel "project.build" as a reply to "Topic"
    And the replicas synchronize
    Then the addressed read for Ben in sub-channel "project.build" returns no messages

    When Ben starts watching the thread at "Topic"
    Then the addressed read for Ben in sub-channel "project.build" returns "Build details"
    And the addressed read for Ben returns no messages

    When Alice sends "For Ben" in sub-channel "project.build" as a reply to "Topic" with a mention of Ben
    And the replicas synchronize
    Then the replica for Ben holds the header and body of "For Ben"
    And the addressed read for Ben in sub-channel "project.build" returns "Build details"
    And Ben receives an addressed sub-channel notice for "For Ben"
    And the addressed read for Cara in sub-channel "project.build" returns no messages

    When Ben stops watching the thread at "Topic"
    Then the addressed read for Ben in sub-channel "project.build" returns no messages
    And Ben receives an addressed sub-channel notice for "For Ben"
