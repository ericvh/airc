Feature: Limits on message delivery

  A replica can limit how many entries it accepts from each owner at a time.
  Further synchronization delivers deferred messages as the allowance returns.

  @delivery_quota
  Scenario: The replica receives deferred messages after its allowance returns
    Given Alice creates a channel
    And Ben joins as a reader
    And the replicas synchronize
    And Ben accepts 2 messages immediately and 1 per second from each owner
    And Alice sends these messages:
      | Message       |
      | First report  |
      | Second report |
      | Third report  |
      | Fourth report |
    When the replicas synchronize
    Then Ben reads 2 messages

    When the replicas synchronize at 1 second after setup
    Then Ben reads 3 messages

    When the replicas synchronize at 2 seconds after setup
    Then Ben reads these messages:
      | Message       |
      | First report  |
      | Second report |
      | Third report  |
      | Fourth report |

  @delivery_quota_before_verification
  Scenario: The replica refuses an entry over the allowance before it checks the signature
    Given Alice creates a channel
    And Ben joins as a reader
    And the replicas synchronize
    And Ben accepts 0 messages immediately and 0 per second from each owner
    When Ben goes offline
    And Alice sends "Unchecked"
    And Ben comes online
    And Ben receives "Unchecked" from Alice with a damaged signature
    Then Ben has refused 1 entry over its quota
