@envelope @bodies
Feature: Encrypted bodies and control entries
  A body is a control entry or content. Each has its own channel key: every
  member and observer can read a control entry, and content follows the
  history access of a member.
  The protocol refuses an entry when the author cannot sign it and a reader
  cannot open it, both for the reason that the scenario states.

  Rule: Membership, cards, statuses, contracts, notices, retractions, and key deliveries are control entries, and every other body is content

    Scenario Outline: <body> is <kind> entry
      Given <body> in a <channel> channel
      Then it is <kind> entry

      Examples:
        | body                         | channel | kind      |
        | a message                    | group   | a content |
        | a reaction                   | group   | a content |
        | an attachment piece          | group   | a content |
        | an edit                      | group   | a content |
        | a retraction                 | group   | a control |
        | a moderation notice          | direct  | a content |
        | a channel policy             | group   | a control |
        | a task request               | group   | a content |
        | a task progress              | group   | a content |
        | a task result                | group   | a content |
        | a task cancellation          | group   | a content |
        | a forward                    | group   | a content |
        | a card                       | group   | a control |
        | a status                     | group   | a control |
        | a key request                | group   | a control |
        | a contract declaration       | group   | a control |
        | a quorum declaration         | group   | a control |
        | a sub-channel creation       | group   | a control |
        | a sub-channel mention notice | group   | a control |
        | a genesis                    | group   | a control |
        | a grant                      | group   | a control |
        | a removal                    | group   | a control |
        | a leave                      | group   | a control |
        | a rekey                      | group   | a control |
        | a mailbox authorization      | group   | a control |
        | a seat rotation              | group   | a control |
        | a demotion                   | group   | a control |
        | history keys                 | group   | a control |
        | a forge change               | group   | a control |

  Rule: Only a membership operation and a key request are unencrypted

    Scenario Outline: The protocol accepts an entry with <body> that is not sealed
      Given a group channel entry with <body>
      And the author does not seal the body
      When the author signs the entry
      Then the protocol accepts the entry

      Examples:
        | body          |
        | a leave       |
        | a key request |

    Scenario Outline: The protocol refuses an entry with <body> that is not sealed
      Given a group channel entry with <body>
      And the author does not seal the body
      When the author signs the entry
      Then the protocol refuses the entry: "body is not sealed"

      Examples:
        | body                   |
        | a message              |
        | a forward              |
        | a card                 |
        | a status               |
        | a contract declaration |
        | a sub-channel creation |
        | a retraction           |
        | history keys           |

    Scenario Outline: The protocol refuses an entry with <body> that is sealed
      Given a group channel entry with <body>
      And the author seals the body
      When the author signs the entry
      Then the protocol refuses the entry: "body kind cannot be sealed"

      Examples:
        | body          |
        | a leave       |
        | a key request |

  Rule: A key request is in a group channel

    Scenario: The protocol refuses a key request in a direct channel
      Given a direct channel entry with a key request
      When the author signs the entry
      Then the protocol refuses the entry: "key request in a direct channel"
