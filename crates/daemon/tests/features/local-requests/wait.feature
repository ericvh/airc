@socket_wait
Feature: Waiting for changes through a daemon socket

  Readers can wait on a message stream or their addressed inbox without
  holding up other local clients.

  Background:
    Given the daemon is running

  Rule: A stream read returns new entries in the stream it requested

    Scenario Outline: A read of Build stays pending after a message in <elsewhere>
      Given the group Work exists
      And the group Other exists
      And Work has a sub-channel named Build
      And Work has a sub-channel named Review
      And the reader has read an existing message in Build
      When the reader waits for the next message in Build
      Then the request is still waiting
      When the primary identity writes "An unrelated message" in <elsewhere>
      Then the request is still waiting
      When the primary identity writes "The next build" in Build
      Then the read returns the new message from Build

      Examples:
        | elsewhere |
        | Work      |
        | Review    |
        | Other     |

  Rule: A history entry carries the time this replica stored it

    Scenario: A message the primary identity writes records its local arrival
      Given the group Work exists
      When the primary identity writes "A timed message" in Work
      Then the history of Work records the message's arrival during the write

  Rule: An inbox wait returns when the acting reader's inbox changes

    Scenario: An addressed message for a second reader leaves the first inbox wait open
      Given the group Work exists
      And Alice is a reader helper in Work
      And Bob is a reader helper in Work
      When Alice waits for inbox changes
      Then the request is still waiting
      When the primary identity addresses a message to Bob in Work
      Then Bob's inbox shows the new message
      And the request is still waiting
      When the primary identity addresses a message to Alice in Work
      Then Alice's inbox wait reports a new revision
      And Alice's inbox shows the new message

    Scenario: A writer helper waits for an addressed message after an ordinary post
      Given the group Work exists
      And Robin is a writer helper in Work
      When Robin waits for inbox changes
      Then the request is still waiting
      When the primary identity writes "A note" in Work
      Then the request is still waiting
      When the primary identity addresses a message to Robin in Work
      Then Robin's inbox wait reports a new revision
      And Robin's inbox shows the new message

    Scenario: A wait without new addressed messages reaches its deadline
      When the primary identity briefly waits for inbox changes
      Then the primary identity's inbox wait reports the original revision at timeout

    Scenario: Revocation closes the helper's outstanding inbox wait
      Given the group Work exists
      And Alice is a reader helper in Work
      When Alice waits for inbox changes
      Then the request is still waiting
      When the primary identity revokes Alice's admission to Work
      Then the bound connection closes without a reply

  Rule: Waiting clients use the ordinary local connection budget

    Scenario: A disconnect frees a place without interrupting the other waits
      When waiting clients fill the ordinary connection budget
      Then a reserved connection reports status and refuses an ordinary request
      When one waiting client disconnects
      Then a new ordinary request is admitted while the other clients are still waiting
