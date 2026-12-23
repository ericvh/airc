Feature: Stateless rules of membership operations
  The author signs a membership operation in an envelope. The protocol
  accepts the body when the author can sign the envelope and the signed
  envelope verifies. Identities 1 to 4 are in ascending order.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A grant names a subject and a KEM key of the suite of the channel

    Scenario: The protocol accepts a grant
      Given a grant in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a grant whose <field> is <value>
      Given a grant in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "grant subject uses another suite"

      Examples:
        | field   | value                       |
        | subject | identity 1 of another suite |
        | KEM key | a KEM key of another suite  |

  Rule: A removal and a demotion name a subject and dependents of the suite of the channel

    Scenario Outline: The protocol refuses <operation> whose <field> is identity 2 of another suite
      Given <operation> in a group channel
      And its <field> is identity 2 of another suite
      When the author writes the body
      Then the protocol refuses the body: "revoke or demote subject uses another suite"

      Examples:
        | operation  | field      |
        | a removal  | subject    |
        | a removal  | dependents |
        | a demotion | subject    |
        | a demotion | dependents |

  Rule: The dependents of a removal and of a demotion are in ascending order, each one time, without the subject

    Scenario Outline: The protocol accepts <operation> of identity 1 with the dependents identity 2, identity 3
      Given <operation> in a group channel
      And its subject is identity 1
      And its dependents are identity 2, identity 3
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation  |
        | a removal  |
        | a demotion |

    Scenario Outline: The protocol refuses <operation> of identity 1 with the dependents <dependents>
      Given <operation> in a group channel
      And its subject is identity 1
      And its dependents are <dependents>
      When the author writes the body
      Then the protocol refuses the body: "dependents are not strictly ascending and distinct from the subject"

      Examples:
        | operation  | dependents             |
        | a removal  | identity 3, identity 2 |
        | a removal  | identity 2, identity 2 |
        | a removal  | identity 1             |
        | a demotion | identity 3, identity 2 |
        | a demotion | identity 2, identity 2 |
        | a demotion | identity 1             |

  Rule: A demotion names an admission of the suite of the channel

    Scenario: The protocol refuses a demotion whose admission is a message of another suite
      Given a demotion in a group channel
      And its admission is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "message reference uses another suite"

  Rule: A demotion does not name its author and does not give the admin role

    Scenario Outline: The protocol accepts a demotion to the <role> role
      Given a demotion in a group channel
      And its role is <role>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | role   |
        | reader |
        | writer |

    Scenario Outline: The protocol refuses a demotion whose <field> is <value>
      Given a demotion in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid role demotion"

      Examples:
        | field   | value      |
        | subject | the author |
        | role    | admin      |

  Rule: A mailbox authorization names an endpoint, and an iroh endpoint has 32 bytes

    Scenario Outline: The protocol accepts a mailbox authorization for an <transport> endpoint of <size> bytes
      Given a mailbox authorization in a group channel
      And its transport is <transport>
      And its endpoint has <size> bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | transport | size |
        | iroh      | 32   |
        | in-memory | 1    |

    Scenario Outline: The protocol refuses a mailbox authorization for an <transport> endpoint of <size> bytes
      Given a mailbox authorization in a group channel
      And its transport is <transport>
      And its endpoint has <size> bytes
      When the author writes the body
      Then the protocol refuses the body: "invalid mailbox endpoint"

      Examples:
        | transport | size |
        | iroh      | 0    |
        | iroh      | 31   |
        | iroh      | 33   |
        | in-memory | 0    |

  Rule: A rekey in a direct channel is wrapped to exactly the two members

    Scenario: The protocol accepts a rekey for the author and the other member
      Given a rekey in a direct channel
      And its recipients are the author, identity 1
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a rekey for <recipients>
      Given a rekey in a direct channel
      And its recipients are <recipients>
      When the author writes the body
      Then the protocol refuses the body: "direct channel epoch must be wrapped to its two members"

      Examples:
        | recipients                         |
        | the author                         |
        | identity 1                         |
        | identity 1, identity 2             |
        | the author, identity 1, identity 2 |

  Rule: A seat rotation holds the consent of the successor to replace the author in this channel

    Scenario: The protocol accepts a seat rotation with a consent for the author and the channel
      Given a seat rotation in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses a seat rotation whose <field> is <value>
      Given a seat rotation in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid identity rotation delivery"

      Examples:
        | field                   | value                 |
        | consent channel         | another group channel |
        | consent former identity | identity 1            |

  Rule: A seat rotation gives keys to the successor and not to the author, and gives earlier keys to the successor only

    Scenario Outline: The protocol accepts a seat rotation that gives <keys> keys to <recipients>
      Given a seat rotation in a group channel
      And its keys are <keys>
      And its recipients are <recipients>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | keys    | recipients                |
        | earlier | the successor             |
        | new     | the successor             |
        | new     | the successor, identity 1 |

    Scenario Outline: The protocol refuses a seat rotation that gives <keys> keys to <recipients>
      Given a seat rotation in a group channel
      And its keys are <keys>
      And its recipients are <recipients>
      When the author writes the body
      Then the protocol refuses the body: "invalid identity rotation delivery"

      Examples:
        | keys    | recipients                |
        | new     | the successor, the author |
        | new     | identity 1                |
        | earlier | identity 1                |
        | earlier | the successor, identity 1 |

  Rule: A removal and a demotion name no more dependents than the largest number of sub-identities

    Scenario Outline: The protocol accepts <operation> with the most dependents
      Given <operation> in a group channel
      And it has the most dependents
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation  |
        | a removal  |
        | a demotion |

    Scenario Outline: The protocol refuses <operation> with 1 more than the most dependents
      Given <operation> in a group channel
      And it has 1 more than the most dependents
      When the author writes the body
      Then the protocol refuses the body: the dependents are too large

      Examples:
        | operation  |
        | a removal  |
        | a demotion |

  Rule: A key update names each recipient one time, no more recipients than the largest number, and one recipient or more when it starts an epoch

    Scenario Outline: The protocol accepts a rekey that gives <keys> keys to <recipients>
      Given a rekey in a group channel
      And its keys are <keys>
      And its recipients are <recipients>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | keys    | recipients             |
        | new     | identity 1, identity 2 |
        | earlier | identity 1             |
        | earlier | none                   |

    Scenario: The protocol accepts a rekey with the most recipients
      Given a rekey in a group channel
      And it has the most recipients
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a rekey with 1 more than the most recipients
      Given a rekey in a group channel
      And it has 1 more than the most recipients
      When the author writes the body
      Then the protocol refuses the body: the wraps are too large

    Scenario Outline: The protocol refuses a rekey that gives <keys> keys to <recipients>
      Given a rekey in a group channel
      And its keys are <keys>
      And its recipients are <recipients>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | keys | recipients             | reason                           |
        | new  | identity 1, identity 1 | wraps are not strictly ascending |
        | new  | none                   | fresh epoch without recipients   |

  Rule: A rekey in a direct channel starts an epoch

    Scenario: The protocol refuses a rekey in a direct channel that gives earlier keys to the two members
      Given a rekey in a direct channel
      And its keys are earlier
      And its recipients are the author, identity 1
      When the author writes the body
      Then the protocol refuses the body: "direct channel epoch must be wrapped to its two members"

  Rule: The successor signs the consent of a seat rotation

    Scenario: The protocol refuses a seat rotation whose consent the author signed
      Given a seat rotation in a group channel
      And its consent signer is the author
      When the author writes the body
      Then the protocol refuses the body: "invalid signature"

  Rule: The consent of a seat rotation names a group channel, a former identity, a successor that is another identity, and a KEM key, all of the suite of the channel

    Scenario Outline: The protocol refuses a seat rotation whose <field> is <value>
      Given a seat rotation in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "invalid identity rotation"

      Examples:
        | field                   | value                          |
        | consent channel         | a direct channel               |
        | consent former identity | the successor                  |
        | consent former identity | identity 1 of another suite    |
        | successor               | the successor of another suite |
        | successor KEM key       | a KEM key of another suite     |

  Rule: The delegation chain of a successor has no more links than a delegation chain may have

    Scenario: The protocol accepts a seat rotation with the most links
      Given a seat rotation in a group channel
      And it has the most links
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a seat rotation with 1 more than the most links
      Given a seat rotation in a group channel
      And it has 1 more than the most links
      When the author writes the body
      Then the protocol refuses the body: "invalid identity rotation"

  Rule: A removal starts an epoch

    Scenario: The protocol refuses a removal that gives earlier keys
      Given a removal in a group channel
      And its keys are earlier
      When the author writes the body
      Then the protocol refuses the body: "revoke must create an epoch"

  Rule: A rekey is the only membership operation in a direct channel

    Scenario Outline: The protocol refuses <operation> in a direct channel
      Given <operation> in a direct channel
      When the author writes the body
      Then the protocol refuses the body: "ACL operation in a direct channel"

      Examples:
        | operation               |
        | a grant                 |
        | a removal               |
        | a demotion              |
        | a leave                 |
        | a mailbox authorization |
        | a seat rotation         |
        | a channel policy        |
