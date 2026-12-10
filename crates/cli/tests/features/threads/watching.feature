Feature: Thread watching through the command line

  Replies address the participants who watch the thread.
  The daemon keeps an explicit choice across a restart.

  Background:
    Given Alice and Bob share a channel
    And Alice sends "Thread root"
    And Bob receives "Thread root"

  @watch_restart
  Scenario: The daemon keeps the choice to stop watching
    Then Bob's message wait returns no messages

    When Bob sends "First reply" as a reply to "Thread root"
    Then Alice receives "First reply"
    And Alice's message wait returns "First reply"
    And Alice watches the thread at "Thread root"

    When Alice sends "Second reply" as a reply to "Thread root"
    Then Bob receives "Second reply"
    And Bob's message wait returns "Second reply"

    When Bob stops watching the thread at "Second reply"
    Then the watch command for Bob reports "Thread root" as unwatched with an explicit choice

    When Alice sends "Third reply" as a reply to "Thread root"
    Then Bob receives "Third reply"
    And Bob's message wait returns no messages
    And Bob does not watch the thread at "Thread root"

    When Bob restarts the daemon
    Then Bob's message wait returns no messages
    And Bob does not watch the thread at "Thread root"

    When Bob restores the default watch for the thread at "Thread root"
    Then the watch command for Bob reports "Thread root" as watched with the default choice
    And Bob's message wait returns "Second reply", "Third reply" in order

  @watch_explicitly
  Scenario: An explicit watch addresses a participant who has not replied
    Then Bob does not watch the thread at "Thread root"

    When Bob starts watching the thread at "Thread root"
    Then the watch command for Bob reports "Thread root" as watched with an explicit choice

    When Alice sends "Reply for Bob" as a reply to "Thread root"
    Then Bob receives "Reply for Bob"
    And Bob's message wait returns "Reply for Bob"
