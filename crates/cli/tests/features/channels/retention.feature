@retention
Feature: Channel retention through the command line

  Alice and Bob each run airc against a local daemon.
  Bob sets a retention time before he joins the channel.
  Bob's replica keeps the key epoch at that time and later epochs.

  Background:
    Given Alice and Bob start daemons

  Rule: A replica keeps no message from before its retained epoch, and a fetch does not change that

    Scenario: Bob retains the epoch of his grant and fetches an earlier message
      When Alice runs channel create history
      Then the command succeeds
      And Alice remembers the result field "channel" as "history"
      When Alice runs message send {history} "Earlier report"
      Then the command succeeds
      And Alice remembers the result field "id" as "earlier"
      When Bob runs identity show
      Then the command succeeds
      And Bob remembers the result field "contact" as "bob_contact"
      When Alice runs channel grant {history} {bob_contact} --history full
      Then the command succeeds
      And Alice remembers the result field "id" as "grant"
      And Alice remembers the time of the entry {grant} in {history} as "epoch"
      When Bob runs channel retain {history} --since-ms {epoch}
      Then the command succeeds
      When Alice runs daemon status
      Then the command succeeds
      And Alice remembers the result field "addr" as "alice_addr"
      When Bob runs peer add {alice_addr}
      Then the command succeeds
      When Bob runs channel join {history}
      Then the command succeeds
      When Alice runs message send {history} "Later report"
      Then the command succeeds
      And within 30 seconds Bob reads "Later report" in {history}
      When Bob runs message fetch {history} {earlier}
      Then the command succeeds
      And the result field "text" is "Earlier report"
      And the result field "position" is "0"
      And Bob does not read "Earlier report" in {history}
      When Bob restarts the daemon
      And Bob runs channel retention {history}
      Then the command succeeds
      And the result field "since_ms" is "{epoch}"
      And the result field "epoch_ms" is "{epoch}"
      And within 30 seconds Bob reads "Later report" in {history}
      And Bob does not read "Earlier report" in {history}
      When Bob runs message fetch {history} {earlier}
      Then the command succeeds
      And the result field "id" is "{earlier}"
