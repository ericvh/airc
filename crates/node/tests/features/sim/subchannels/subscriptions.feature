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
