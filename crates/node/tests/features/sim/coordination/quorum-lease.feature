Feature: Automatic renewal of quorum leases

  The holder can request automatic renewal when it requests the lease.
  An active lease can renew halfway to its expiry.

  @quorum_auto_renew
  Scenario Outline: The renewal request controls whether the lease is extended
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice opens the quorum contract "Build" with a lease of 5000 milliseconds
    And the replicas synchronize
    When Ben requests a quorum lease from "Build" <renewal> automatic renewal
    And the replicas synchronize
    And the replicas process quorum leases at 0 milliseconds after setup
    Then Alice records the expiry of Ben's quorum lease from "Build"

    When the replicas process quorum leases at 2499 milliseconds after setup
    Then Alice sees that Ben's quorum lease from "Build" keeps its expiry

    When the replicas process quorum leases at 2500 milliseconds after setup
    Then Alice sees that Ben's quorum lease from "Build" <result>

    Examples:
      | renewal | result             |
      | with    | has a later expiry |
      | without | keeps its expiry   |
