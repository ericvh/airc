@portable_lifecycle_proof
Feature: Portable group lifecycle proof

  A recipient with only the expected group ID and an encoded proof
  verifies the decision from the public genesis and signed evidence.
  The exchange requires no channel keys or key wraps.

  Rule: The portable archive commits to which positions retain only structure

    Scenario: A proof carries the signed structural ranges
      Given a portable archive with structural ranges statement names a hybrid group
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then the portable proof verifies
      When a recipient verifies the proof with stripped structural ranges
      Then portable proof verification refuses: "archive boundary does not match the statement"

  Rule: The creating owner's authority is rooted in the genesis

    Scenario Outline: The owner can archive a group created on its behalf
      Given a portable archive statement names a delegated group
      And the <signer> endorses the proof as creating owner
      When a recipient verifies the proof
      Then <result>

      Examples:
        | signer  | result                                                                                   |
        | owner   | the portable proof verifies                                                              |
        | creator | portable proof verification refuses: "lifecycle approval does not match its authority path" |

    Scenario: Delegations without a shared validity window cannot establish ownership
      Given a portable archive statement names a inconsistently delegated group
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then portable proof verification refuses: "delegation links have no shared validity window"

    Scenario: A creator must use the group's cipher suite
      Given a portable deletion statement names a cross-suite group
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then portable proof verification refuses: "creator and observers must use the channel suite and be distinct"

    Scenario Outline: The owner history must contain the group genesis key
      Given a portable archive statement names a self-owned group
      And the proof carries owner history <route> the genesis key
      And the replacement endorses the proof as creating owner under owner history
      When a recipient verifies the proof
      Then <result>

      Examples:
        | route      | result                                                                                |
        | from       | the portable proof verifies                                                           |
        | through    | the portable proof verifies                                                           |
        | apart from | portable proof verification refuses: "lifecycle owner history omits the genesis owner" |

  Rule: The proof includes the required approvals and the evidence they sign under

    Scenario Outline: An observer successor can approve deletion
      Given a portable deletion statement names a <kind> group
      And the proof carries observer seat consent to successor
      And the successor endorses the proof as observer under a seat transfer
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then the portable proof verifies

      Examples:
        | kind       |
        | self-owned |
        | hybrid     |

    Scenario: An observer approval follows successive transfers
      Given a portable deletion statement names a self-owned group
      And the proof carries observer seat consent to successor
      And the proof carries observer seat consent to replacement from successor
      And the replacement endorses the proof as observer under a seat transfer
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then the portable proof verifies

    Scenario: A group's owner cannot omit a second observer's approval
      Given a portable deletion statement names a self-owned group with two observers
      And the owner endorses the proof as creating owner
      And the observer endorses the proof as observer
      When a recipient verifies the proof
      Then portable proof verification refuses: "lifecycle proof needs every required approval"

    Scenario: A proven owner successor can approve deletion with the observer
      Given a portable deletion statement names a self-owned group
      And the proof carries owner history through the genesis key
      And the replacement endorses the proof as creating owner under owner history
      And the observer endorses the proof as observer
      When a recipient verifies the proof
      Then the portable proof verifies

    Scenario: A valid signature for another group does not approve deletion
      Given a portable deletion statement names a self-owned group
      And the owner endorses the proof as creating owner
      And the observer endorses the proof as observer for another group
      When a recipient verifies the proof
      Then portable proof verification refuses: "lifecycle approval signs a different statement"

    Scenario: Conflicting transfers cannot establish a successor to an observer
      Given a portable deletion statement names a self-owned group
      And the proof carries observer seat consent to successor
      And the proof carries observer seat consent to replacement
      And the replacement endorses the proof as observer under a seat transfer
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof
      Then portable proof verification refuses: "lifecycle seat transfers conflict or are out of order"

    Scenario Outline: Permanent seats cannot share a successor key
      Given a portable deletion statement names a self-owned group
      And the proof carries observer seat consent to successor
      And the proof carries owner seat consent to <replacement>
      And the successor endorses the proof as observer under a seat transfer
      And the <replacement> endorses the proof as creating owner under a seat transfer
      When a recipient verifies the proof
      Then portable proof verification refuses: "lifecycle seat transfers do not form fresh paths"

      Examples:
        | replacement |
        | observer    |
        | successor   |

  Rule: The proof is bounded and bound to the group and transition

    Scenario Outline: The proof binds its public evidence
      Given a portable archive statement names a self-owned group
      And the owner endorses the proof as creating owner
      When a recipient verifies the proof with <evidence>
      Then portable proof verification refuses: "<reason>"

      Examples:
        | evidence               | reason                                        |
        | a substituted genesis  | lifecycle genesis does not match the group    |
        | a substituted boundary | archive boundary does not match the statement |

    Scenario Outline: A recipient verifies a canonical proof for its expected group
      Given a portable deletion statement names a self-owned group
      And the owner endorses the proof as creating owner
      And the observer endorses the proof as observer
      When a recipient reads <input>
      Then portable proof verification refuses: "<reason>"

      Examples:
        | input                         | reason                              |
        | a proof for another group     | lifecycle proof names another group |
        | a proof in a future version   | unsupported channel lifecycle proof version |
        | a proof with trailing bytes   | non-canonical encoding              |
        | a proof larger than the limit | channel lifecycle proof             |
        | a proof with reversed approvals | non-canonical encoding               |
        | a proof claiming too many approvals | lifecycle approvals              |
