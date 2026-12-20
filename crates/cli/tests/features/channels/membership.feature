@membership
Feature: Channel membership through the command line

  Alice and Bob each run airc against a local daemon.
  Alice creates a group channel and admits Bob with a grant.
  A grant states whether Bob reads messages from before the grant.
  Each command checks the exit status, the JSON result, and standard error.

  Background:
    Given Alice and Bob start daemons

  Rule: A grant of new history lets the new member read messages from the grant onward

    Scenario: Bob reads a later message after a grant of new history
      When Alice runs channel create ops
      Then the command succeeds
      And Alice remembers the result field "channel" as "ops"
      When Alice runs message send {ops} "Earlier report"
      Then the command succeeds
      When Bob runs daemon status
      Then the command succeeds
      And Bob remembers the result field "contact" as "bob_contact"
      And Bob remembers the result field "identity" as "bob_id"
      When Alice runs daemon status
      Then the command succeeds
      And Alice remembers the result field "addr" as "alice_addr"
      When Alice runs channel grant {ops} {bob_contact} --role writer --history new
      Then the command succeeds
      When Bob runs peer add {alice_addr}
      Then the command succeeds
      When Bob runs channel join {ops}
      Then the command succeeds
      Then within 30 seconds Bob is a member of {ops}
      And within 30 seconds Alice lists {bob_id} as a writer of {ops}
      When Alice runs message send {ops} "Later report"
      Then the command succeeds
      Then within 30 seconds Bob reads "Later report" in {ops}
      And Bob does not read "Earlier report" in {ops}

    Scenario: Bob reads an earlier message after a grant of full history
      When Alice runs channel create ops
      Then the command succeeds
      And Alice remembers the result field "channel" as "ops"
      When Alice runs message send {ops} "Earlier report"
      Then the command succeeds
      When Bob runs daemon status
      Then the command succeeds
      And Bob remembers the result field "contact" as "bob_contact"
      And Bob remembers the result field "identity" as "bob_id"
      When Alice runs daemon status
      Then the command succeeds
      And Alice remembers the result field "addr" as "alice_addr"
      When Alice runs channel grant {ops} {bob_contact} --role writer --history full
      Then the command succeeds
      When Bob runs peer add {alice_addr}
      Then the command succeeds
      When Bob runs channel join {ops}
      Then the command succeeds
      Then within 30 seconds Bob is a member of {ops}
      And within 30 seconds Alice lists {bob_id} as a writer of {ops}
      And within 30 seconds Bob reads "Earlier report" in {ops}

  Rule: A writer cannot revoke another member

    Scenario: Bob cannot revoke Alice after he joins as a writer
      When Alice runs channel create ops
      Then the command succeeds
      And Alice remembers the result field "channel" as "ops"
      When Bob runs daemon status
      Then the command succeeds
      And Bob remembers the result field "contact" as "bob_contact"
      When Alice runs daemon status
      Then the command succeeds
      And Alice remembers the result field "addr" as "alice_addr"
      And Alice remembers the result field "identity" as "alice_id"
      When Alice runs channel grant {ops} {bob_contact} --role writer --history full
      Then the command succeeds
      When Bob runs peer add {alice_addr}
      Then the command succeeds
      When Bob runs channel join {ops}
      Then the command succeeds
      Then within 30 seconds Bob is a member of {ops}
      When Bob runs channel revoke {ops} {alice_id}
      Then the command fails with "rejected" and exit status 1
