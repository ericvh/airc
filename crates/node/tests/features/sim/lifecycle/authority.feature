@lifecycle_authority
Feature: Authority to close a group channel

  The node compares the statement's approvals with the known group
  genesis, trusted owner history, and accepted seat rotations.

  Rule: The creating owner's root acts for the group

    Scenario Outline: Creating a group as a delegate does not confer lifecycle authority
      Given Alice's agent Aide creates a channel
      And Ben joins as an admin
      And the lifecycle statement deletes the group
      When <signer> approves the lifecycle statement as the creating owner
      And Aide checks the lifecycle approvals
      Then the lifecycle authority check <result>

      Examples:
        | signer | result                |
        | Alice  | accepts the approvals |
        | Aide   | refuses the signer    |
        | Ben    | refuses the signer    |

    Scenario: A helper of the creating owner cannot approve for it
      Given Alice creates a channel
      And Alice adds Hal as a helper
      And the lifecycle statement deletes the group
      When Hal approves the lifecycle statement as the creating owner
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the signer

    Scenario: The creator can reuse a deleted group's name
      Given Alice creates a channel
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      Then the replica for Alice selects "deletion"
      When Alice creates a private channel "moderated"
      And Alice checks the lifecycle approvals for the group named "moderated"
      Then the lifecycle authority check refuses a different statement
      When Alice checks the portable lifecycle proof "deletion" for the group named "moderated"
      Then the receipt check refuses another group
      And the replica for Alice selects "deletion"

    Scenario Outline: A certified transfer moves a self-owned creator's authority
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And Alice transfers the seat to Ben
      And Alice and Ben endorse matching lifecycle evidence for Alice's seat
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When <signer> approves the lifecycle statement as the creating owner under the seat transfer to Ben
      And Ben checks the lifecycle approvals
      Then the lifecycle authority check <result>
      When Alice checks the lifecycle approvals
      Then the lifecycle authority check <result>

      Examples:
        | signer | result                |
        | Alice  | refuses the signer    |
        | Ben    | accepts the approvals |

  Rule: Deletion requires the permanent observers' approval

    Scenario: The creating owner archives a group without an observer approval
      Given Alice creates a channel with Helen as a permanent observer
      And the lifecycle statement archives the group at genesis
      When Alice approves the lifecycle statement as the creating owner
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

    Scenario: The creating owner cannot delete the group alone
      Given Alice creates a channel with Helen as a permanent observer
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check requires every approval

    Scenario: The original observer approves deletion
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals
      When Helen checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

    Scenario Outline: Each original observer seat contributes one approval
      Given Alice creates a channel with Helen and Joan as permanent observers
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And <observer> approves the lifecycle statement as observer <observer>
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check <result>

      Examples:
        | observer | result                                  |
        | Joan     | accepts the approvals                   |
        | Helen    | refuses an unrequired observer approval |

    Scenario: An ordinary reader cannot endorse for an original observer seat
      Given Alice creates a channel with Helen as a permanent observer
      And Ben joins as a reader
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Ben approves the lifecycle statement as observer Ben
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses an unrequired observer approval

    Scenario: Detached evidence waits for the replica to accept the observer rotation
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check needs the accepted rotation

      When the replicas synchronize
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

    Scenario: An accepted observer rotation needs detached evidence
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Helen approves the lifecycle statement as observer Helen
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check requires the detached transfer

    Scenario: An observer successor can approve through two accepted rotations
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And Inez transfers the seat to Jo
      And the replicas synchronize
      And Inez and Jo endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Jo approves the lifecycle statement as observer Helen under the seat transfer to Jo
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals
      When Jo checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

    Scenario: An ordinary rotation cannot reroute a prior permanent seat
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Helen and Inez endorse matching lifecycle evidence for Helen's seat
      And Alice admits Helen as a writer
      And the replicas synchronize
      And Helen transfers the seat to Jo
      And the replicas synchronize
      Then the replica for Alice shows Inez as a permanent reader
      And the replica for Alice shows Helen as removed
      And the replica for Alice shows Jo as a member

      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

      When Alice restarts from the journal
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check accepts the approvals

    Scenario: A successor to an ordinary membership cannot endorse for a permanent seat
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Alice admits Helen as a writer
      And the replicas synchronize
      And Helen transfers the seat to Jo
      And the replicas synchronize
      Then the replica for Alice shows Inez as a permanent reader
      And the replica for Alice shows Helen as removed
      And the replica for Alice shows Jo as a member

      Given Helen and Jo endorse matching lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Jo approves the lifecycle statement as observer Helen under the seat transfer to Jo
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the rotation

    Scenario Outline: Conflicting transfer evidence disputes the seat in either order
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Helen and <first> endorse <first evidence> lifecycle evidence for Helen's seat
      And Helen and <second> endorse <second evidence> lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the signer

      Examples:
        | first | first evidence | second | second evidence |
        | Inez  | matching       | Jo     | conflicting     |
        | Jo    | conflicting    | Inez   | matching        |

    Scenario: Evidence for an unrelated rotation cannot authorize the successor
      Given Alice creates a channel with Helen as a permanent observer
      And the replicas synchronize
      And Helen transfers the seat to Inez
      And the replicas synchronize
      And Helen and Inez endorse conflicting lifecycle evidence for Helen's seat
      And the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And Inez approves the lifecycle statement as observer Helen under the seat transfer to Inez
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the rotation

  Rule: The known owner history must authorize the current signature

    Scenario Outline: Rotation and recovery supersede the previous creating owner key
      Given Alice's agent Aide creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And the replica learns that <authority> <change> owner signing authority to Bea
      And the lifecycle statement deletes the group
      When <signer> approves the lifecycle statement as the creating owner under <head>
      And Aide checks the lifecycle approvals
      Then the lifecycle authority check <result>

      Examples:
        | authority | change    | signer | head                     | result                |
        | Alice     | rotated   | Alice  | the owner enrollment     | refuses the signer    |
        | Alice     | rotated   | Bea    | the latest owner history | accepts the approvals |
        | Alice     | rotated   | Bea    | the owner enrollment     | refuses the signer    |
        | Olive     | recovered | Alice  | the owner enrollment     | refuses the signer    |
        | Olive     | recovered | Bea    | the latest owner history | accepts the approvals |

    Scenario Outline: Recovery disputes an accepted transfer to a different creating-owner key
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And Alice transfers the seat to Ben
      And Alice and Ben endorse matching lifecycle evidence for Alice's seat
      And the replica learns that Olive recovered owner signing authority to Bea
      And the lifecycle statement deletes the group
      When <signer> approves the lifecycle statement as the creating owner under <head>
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check refuses the signer

      Examples:
        | signer | head                     |
        | Ben    | the seat transfer to Ben  |
        | Bea    | the latest owner history  |

    Scenario Outline: The active owner can sign when its trusted path includes the creator seat
      Given Alice creates a channel
      And the replica pins Alice's owner enrollment with Olive as recovery signer
      And Alice transfers the seat to Bea
      And the replica learns that Olive recovered owner signing authority to Bea
      And the replica learns that Bea rotated owner signing authority to Cora
      And the lifecycle statement deletes the group
      When <signer> approves the lifecycle statement as the creating owner under the latest owner history
      And Alice checks the lifecycle approvals
      Then the lifecycle authority check <result>

      Examples:
        | signer | result                |
        | Bea    | refuses the signer    |
        | Cora   | accepts the approvals |
