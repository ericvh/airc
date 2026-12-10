Feature: Expiry and renewal of helpers

  A helper has a limited lifetime. The issuer can renew the helper to extend its lifetime.
  The issuer can remove a helper when its lifetime ends.
  An admin can remove an expired helper after the grace period if the issuer has not removed it.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize at 10 seconds after setup

  @helper_expiry
  Scenario: A renewed helper can send after its original lifetime ends
    Given Ben adds Kit as a helper
    When Ben renews Kit 30 minutes after admission
    And Ben checks for expiry of Kit 60 minutes after admission
    Then the replica for Ben shows Kit as a member

    When Kit sends "Renewed helper report" 61 minutes after admission
    And the replicas synchronize
    Then Alice reads these messages: "Renewed helper report"

  @helper_unrenewed_expiry
  Scenario: The issuer removes an unrenewed helper when its lifetime ends
    Given Ben adds Lou as a helper
    And the replicas synchronize
    Then the replica for Alice shows Lou as a member

    When Ben checks for expiry of Lou 60 minutes after admission
    And the replicas synchronize
    Then the replica for Alice shows Lou as removed

  @helper_grace_period
  Scenario: The admin can remove an expired helper after the grace period
    Given Ben adds Kit as a helper
    And the replicas synchronize
    When Alice checks for expiry of Kit 1 second after the default lifetime
    Then the replica for Alice shows Kit as a member

    When Alice checks for expiry of Kit 30 seconds after the default lifetime
    Then the replica for Alice shows Kit as removed
