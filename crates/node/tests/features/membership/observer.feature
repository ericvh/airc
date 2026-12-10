Feature: Access for permanent observers

  A channel can have a permanent observer.
  An observer can read the channel history. Revocation does not remove that read access.
  An admin can give the observer a writer role so that the observer can send messages.

  Background:
    Given Alice creates a channel with Helen as a permanent observer

  @observer
  Scenario: A permanent observer keeps read access after revocation
    Given Alice sends "First report"
    And the replicas synchronize
    Then Helen reads these messages: "First report"

    When Alice asks the node to revoke the access of Helen
    And Alice sends "Second report"
    And the replicas synchronize
    Then Helen reads these messages:
      | Message       |
      | First report  |
      | Second report |
    And the replicas for Alice and Helen show Helen as a permanent reader

  @observer_writer
  Scenario: A writer grant lets a permanent observer send
    Given the replicas synchronize
    When Helen tries to send "Observer report"
    Then the node rejects the send request because of the role

    When Alice gives Helen the writer role with access to the full history
    And the replicas synchronize
    And Helen sends "Observer report"
    And the replicas synchronize
    Then Alice reads these messages: "Observer report"
