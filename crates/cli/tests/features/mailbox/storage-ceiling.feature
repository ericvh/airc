@mailbox_storage_ceiling
Feature: A mailbox at its storage ceiling

  An operator sets the storage ceiling of a mailbox when the mailbox starts.
  A mailbox whose journal holds the ceiling is stalled.
  A stalled mailbox refuses new messages of every channel that it serves.
  Members keep the refused messages and offer them again.

  Background:
    Given Alice starts a daemon on loopback
    And Alice creates the channel "busy"
    And Alice creates the channel "quiet"
    And Bob has an identity
    And Alice grants Bob membership of "quiet" with full history
    And Alice authorizes the mailbox
    And Alice sends "Busy report" in "busy"
    And Alice sends "Quiet report" in "quiet"
    And the mailbox holds the header and body of "Busy report"
    And the mailbox holds the header and body of "Quiet report"
    And the mailbox restarts with a ceiling equal to the size of its journal

  Rule: A stalled mailbox serves the messages it holds and stores the refused messages after a restart with a higher ceiling

    @mailbox_ceiling_delivery
    Scenario: Members of two channels use a stalled mailbox
      When Alice sends "Refused busy report" in "busy"
      Then the mailbox does not store "Refused busy report" in 5 seconds
      When Alice goes offline
      And Bob comes online
      And Bob joins "quiet" through the mailbox
      Then Bob reads these messages in "quiet": "Quiet report"
      When Bob sends "Refused quiet report" in "quiet"
      Then the mailbox does not store "Refused quiet report" in 5 seconds
      When the mailbox restarts with the default ceiling
      Then the log of the stopped mailbox contains "mailbox storage reached its ceiling"
      And the mailbox holds the header and body of "Refused quiet report"
      When Alice comes online
      Then the mailbox holds the header and body of "Refused busy report"
      And Alice reads these messages in "quiet": "Quiet report", "Refused quiet report"

  Rule: A stalled mailbox stores retractions and membership operations

    @mailbox_ceiling_control
    Scenario Outline: Alice <change> while the mailbox is stalled
      Given Carol has an identity
      When Alice sends "Refused report" in "busy"
      And Alice <change>
      Then the mailbox holds the entry of that change
      And the mailbox does not hold "Refused report"

      Examples:
        | change                                  |
        | retracts "Busy report"                  |
        | grants Carol membership of "quiet"      |
        | demotes Bob to reader in "quiet"        |
        | revokes Bob from "quiet"                |
        | authorizes a second mailbox for "quiet" |

  Rule: The status and the metrics of a mailbox report its ceiling and its stall

    @mailbox_ceiling_report
    Scenario: The operator reads the storage state before and after a restart with the default ceiling
      Then the mailbox status reports the configured ceiling and a stall
      And the mailbox metrics report the configured ceiling and a stall
      And the mailbox metrics report no commit
      And the mailbox metrics name no channel and no mailbox address
      When the mailbox restarts with the default ceiling
      Then the mailbox status reports the default ceiling and no stall
      And the mailbox metrics report the default ceiling and no stall
      When Alice sends "New report" in "busy"
      Then the mailbox holds the header and body of "New report"
      And the mailbox metrics report a commit
