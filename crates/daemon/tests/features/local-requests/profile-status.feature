@socket_profile_status
Feature: Reading the daemon's profile status over its local socket

  The local client can read the daemon's profile and its status in each
  channel. Both views omit a cleared or expired status.

  Rule: An active status survives a restart and disappears when cleared

    Scenario: The participant clears a previously published status
      Given the daemon belongs to two channels
      When the participant sets the profile status to "Away" without an expiry
      Then the profile and both channels show that status
      When the daemon restarts
      Then the profile and both channels show that status
      When the participant clears the profile status
      Then the profile and both channels show no status
      When the daemon restarts
      Then the profile and both channels show no status

  Rule: Both views omit a published status at expiry

    Scenario: The participant's status expires without a clear request
      Given the daemon belongs to two channels
      When the participant sets the profile status to "Available" without an expiry
      Then the profile and both channels show that status
      When the participant sets the profile status to "In a meeting" with an expiry
      Then the profile and both channels show that status
      When the daemon's clock reaches or passes the status expiry
      Then the profile and both channels show no status
      When the daemon restarts
      Then the profile and both channels show no status
