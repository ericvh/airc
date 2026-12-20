Feature: Messages written together are signed once

  Messages that one request writes are signed as a run: one signature over the root of a Merkle tree of their IDs. Each message carries the signature and its path to the root, so that it verifies alone, in a fork proof as anywhere else.

  Runs pay where a signature is longer than the path each entry carries in its place, as a hybrid one is. A classic signature is shorter, and a classic batch signs each message.

  Rule: A hybrid batch is signed once

    Background:
      Given Alice creates a hybrid channel
      And these participants join the channel:
        | Participant | Role   |
        | Ben         | writer |
      And the replicas synchronize

    @runs_delivered
    Scenario: A reader receives the messages of a batch signed once
      When Alice sends these messages as one batch:
        | Message |
        | One     |
        | Two     |
        | Three   |
      And the replicas synchronize
      Then the messages of Alice's batch share one run signature:
        | Message |
        | One     |
        | Two     |
        | Three   |
      And Ben reads these messages in order:
        | Message |
        | One     |
        | Two     |
        | Three   |
      And the replicas for Ben and Alice have the same valid entries

    @runs_fork
    Scenario: A different entry at a position of a run proves a fork
      When Alice sends these messages as one batch:
        | Message |
        | One     |
        | Two     |
        | Three   |
      And the replicas synchronize
      And Ben receives a different signed entry at the position of "Two" from Alice
      Then the replica for Ben knows Alice's log has forked

    @runs_retraction
    Scenario: A message of a run is retracted and the others keep their signature
      When Alice sends these messages as one batch:
        | Message |
        | One     |
        | Two     |
        | Three   |
      And the replicas synchronize
      And Alice asks the node to retract "Two"
      And the replicas synchronize
      Then Ben reads these messages in order:
        | Message |
        | One     |
        | Three   |
      And the replicas for Ben and Alice have the same valid entries

  Rule: A classic batch signs each message

    @runs_classic
    Scenario: A classic batch signs each message
      Given Dana creates a channel
      When Dana sends these messages as one batch:
        | Message |
        | Uno     |
        | Dos     |
      Then the messages of Dana's batch are each signed alone:
        | Message |
        | Uno     |
        | Dos     |
