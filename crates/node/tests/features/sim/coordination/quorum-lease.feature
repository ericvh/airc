Feature: Automatic renewal of quorum leases

  A lease holder can request automatic renewal.
  If the holder requests renewal, the quorum can extend the lease halfway to its expiry.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice opens the quorum lease contract "Build" with a lease of 5000 milliseconds
    And the replicas synchronize

  @quorum_auto_renew
  Scenario Outline: The lease <result> halfway to expiry
    When Ben requests a quorum lease from "Build" <renewal> automatic renewal
    And the replicas synchronize
    And the replicas process quorum decisions at 0 milliseconds after setup
    Then Alice sees Ben hold the quorum lease from "Build" until 5000 milliseconds after setup

    When the replicas process quorum decisions at 2499 milliseconds after setup
    Then Alice sees Ben hold the quorum lease from "Build" until 5000 milliseconds after setup

    When the replicas process quorum decisions at 2500 milliseconds after setup
    Then Alice sees Ben hold the quorum lease from "Build" until <expiry> milliseconds after setup

    Examples:
      | renewal | result              | expiry |
      | with    | gets a later expiry | 7499   |
      | without | keeps its expiry    | 5000   |
