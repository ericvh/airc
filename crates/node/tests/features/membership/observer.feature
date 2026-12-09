Feature: Access for permanent observers

  A channel can have a permanent observer.
  An observer can read the channel history. Revocation does not remove that read access.
  An admin can give the observer a writer role so that the observer can send messages.

  @observer
  Scenario: The observer keeps read access after revocation and can send after a writer grant
    Given Alice creates a channel with Helen as a permanent observer
    And Alice sends "one"
    When the replicas synchronize
    Then Helen reads these messages in order: "one"
    When Alice asks the node to revoke the access of Helen
    And Alice sends "two"
    And the replicas synchronize
    Then Helen reads these messages in order:
      | Message |
      | one     |
      | two     |
    And the replicas for Alice and Helen show Helen as a permanent reader

    When Helen tries to send "hello"
    Then the node rejects the send request because of the role
    When Alice gives Helen the writer role with access to the full history
    And the replicas synchronize
    And Helen sends "hello"
    And the replicas synchronize
    Then Alice reads these messages in order:
      | Message |
      | one     |
      | two     |
      | hello   |
