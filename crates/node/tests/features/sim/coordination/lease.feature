Feature: Leases managed by an arbiter

  An arbiter can grant a waiting request when the current lease ends.
  The holder can request automatic renewal.

  Background:
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice opens the lease contract "Build" with a lease of 1000 milliseconds
    And the replicas synchronize

  @lease_reassignment
  Scenario: The arbiter grants the waiting request at expiry
    Given Cara joins as a writer
    And the replicas synchronize
    When Ben requests a lease from "Build" without automatic renewal
    And the replicas synchronize
    And Alice processes leases at 0 milliseconds after setup
    And the replicas synchronize
    Then Cara sees Ben hold the lease from "Build" until 1000 milliseconds after setup

    When Cara requests a lease from "Build" without automatic renewal
    And the replicas synchronize
    And Alice processes leases at 999 milliseconds after setup
    And the replicas synchronize
    Then Cara sees Ben hold the lease from "Build" until 1000 milliseconds after setup

    When Alice processes leases at 1000 milliseconds after setup
    And the replicas synchronize
    Then Cara sees Cara hold the lease from "Build" until 2000 milliseconds after setup

  @lease_restart_renewal
  Scenario: Automatic renewal resumes after the holder restarts
    When Ben requests a lease from "Build" with automatic renewal
    And the replicas synchronize
    And Alice processes leases at 0 milliseconds after setup
    And the replicas synchronize
    Then Ben sees Ben hold the lease from "Build" until 1000 milliseconds after setup

    When Ben restarts from the journal
    And Ben processes leases at 500 milliseconds after setup
    And the replicas synchronize
    And Alice processes leases at 500 milliseconds after setup
    And the replicas synchronize
    Then Ben sees Ben hold the lease from "Build" until 1500 milliseconds after setup
