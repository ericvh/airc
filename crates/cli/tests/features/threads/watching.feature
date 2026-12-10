Feature: Thread watching through the command line
  Replies address the participants who watch the thread.
  The daemon keeps an explicit choice across a restart.

  Background:
    Given Alice and Bob share a channel
    And Alice sends "Thread root"
    And Bob receives "Thread root"

  @watch_restart
  Scenario: The daemon keeps the choice to stop watching
    Then Bob's wait returns no messages
    When Bob sends "First reply" as a reply to "Thread root"
    And Alice receives "First reply"
    Then Alice's wait returns "First reply"
    And Alice watches the thread of "Thread root"
    When Alice sends "Second reply" as a reply to "Thread root"
    And Bob receives "Second reply"
    Then Bob's wait returns "Second reply"
    When Bob stops watching with "Second reply"
    Then the command reports "Thread root" as unwatched with an explicit choice
    When Alice sends "Third reply" as a reply to "Thread root"
    And Bob receives "Third reply"
    Then Bob's wait returns no messages
    And Bob does not watch the thread of "Thread root"
    When Bob restarts the daemon
    Then Bob's wait returns no messages
    When Bob restores the default with "Thread root"
    Then the command reports "Thread root" as watched with the default choice
    And Bob's wait returns "Second reply", "Third reply"

  @watch_explicitly
  Scenario: An explicit watch addresses a participant who has not replied
    Then Bob does not watch the thread of "Thread root"
    When Bob starts watching with "Thread root"
    Then the command reports "Thread root" as watched with an explicit choice
    When Alice sends "Reply for Bob" as a reply to "Thread root"
    And Bob receives "Reply for Bob"
    Then Bob's wait returns "Reply for Bob"
