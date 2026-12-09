Feature: Expiry and renewal of helpers

  A helper has a limited lifetime. Its issuer can extend the lifetime with a renewal.
  The issuer can remove a helper when its lifetime ends.
  An admin can remove an expired helper after the grace period if the issuer has not removed it.

  # Review whether relative times would make expiry and the admin grace period easier to see.
  @helper_expiry @manual_review
  Scenario: Renewal keeps one helper active while the other helper expires
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Ben adds Kit as a helper
    And Ben adds Lou as a helper
    When the replicas synchronize
    When Ben renews Kit at 1800000 milliseconds after admission
    And Alice tries to renew Lou at 1800000 milliseconds after admission
    Then the node rejects the renewal because the member did not issue the helper

    When Ben checks for expiry at 3599999 milliseconds after admission
    And the replicas synchronize
    Then the replica for Alice shows Lou as a member
    When Ben checks for expiry at 3600000 milliseconds after admission
    And the replicas synchronize
    Then the replica for Alice shows Lou as removed
    And the replica for Ben shows Lou as removed
    And the replicas for Alice and Ben show that Kit expires at 5400000 milliseconds after admission
    When Kit sends "still here"
    And the replicas synchronize
    Then Alice reads these messages in order: "still here"

    When Alice checks for expiry at 5401000 milliseconds after admission
    And the replicas synchronize
    Then the replica for Ben shows Kit as a member
    When Alice checks for expiry at 5430000 milliseconds after admission
    And the replicas synchronize
    Then the replica for Alice shows Kit as removed
    And the replica for Ben shows Kit as removed
    And Alice reads these messages in order: "still here"
