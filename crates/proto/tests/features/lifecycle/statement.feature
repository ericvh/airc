@channel_lifecycle
Feature: Detached channel lifecycle statements

  A channel lifecycle statement identifies a group and the transition the
  authorities can approve. An archive statement also identifies the signed
  history boundary. A replica checks signatures and statement identity
  before checking authority against the group's verified state.

  Rule: An endorsement applies only to the statement it signs

    Scenario Outline: The approval identifies the exact group, transition and boundary
      Given the creating owner prepares <action> statement
      And the creating owner endorses the statement
      When a replica checks the endorsement against <candidate>
      Then the lifecycle check <outcome>

      Examples:
        | action      | candidate                          | outcome                        |
        | an archive  | the original statement             | succeeds                       |
        | a deletion  | the original statement             | succeeds                       |
        | an archive  | deletion of the same group         | rejects a different statement  |
        | a deletion  | deletion of another group          | rejects a different statement  |
        | an archive  | an archive at a different boundary | rejects a different statement  |

    Scenario: An approval signature covers its authority head
      Given the creating owner prepares a deletion statement
      And the creating owner endorses the statement
      When a replica checks the endorsement with a changed authority head
      Then the lifecycle check rejects the signature

    Scenario Outline: The protocol only attaches observer endorsements to deletion statements
      Given the creating owner prepares <action> statement
      When an observer endorses the statement
      Then the lifecycle check <outcome>

      Examples:
        | action     | outcome              |
        | a deletion | succeeds             |
        | an archive | rejects the observer |

    Scenario: An unrelated key cannot endorse for the original observer
      Given the creating owner prepares a deletion statement
      When a replica checks an observer approval signed by a different key
      Then the lifecycle check rejects the observer signer

    Scenario Outline: An archive requires evidence of its signed boundary
      Given the creating owner prepares an archive statement
      When a replica checks evidence of <boundary> archive boundary
      Then the lifecycle check <outcome>

      Examples:
        | boundary    | outcome                      |
        | the signed  | succeeds                     |
        | a different | rejects a different boundary |

  Rule: Direct channels have no lifecycle statement

    Scenario Outline: A direct-channel participant has no unilateral lifecycle power
      When a participant prepares <action> statement for a direct channel
      Then the lifecycle check rejects the direct channel

      Examples:
        | action     |
        | an archive |
        | a deletion |

  Rule: A detached statement has one bounded representation for its version

    Scenario Outline: A replica decodes a versioned lifecycle statement
      Given the creating owner prepares a deletion statement
      When a replica decodes <input>
      Then the lifecycle check <outcome>

      Examples:
        | input                              | outcome               |
        | the canonical statement            | succeeds              |
        | a statement with a newer version   | rejects the version   |
        | a statement with trailing bytes    | rejects the encoding  |
        | a statement above the size limit   | rejects the size      |
        | a statement for a direct channel   | rejects the direct channel |
