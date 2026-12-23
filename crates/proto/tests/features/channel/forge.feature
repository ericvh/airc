@channel @forge
Feature: Forge settings of a channel and a sub-channel
  A forge setting names the service, its web address, and optionally the
  default repository. The setting of a channel and that of a sub-channel
  follow the same rules.
  A scenario names a limit and does not state its value.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A forge address is a plain HTTP or HTTPS address

    Scenario Outline: The protocol accepts <setting> with the address <address>
      Given <setting> in a group channel
      And its forge address is <address>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | setting                  | address                 |
        | a forge change           | "https://github.com"    |
        | a forge change           | "http://forge.lan/git/" |
        | a sub-channel forge edit | "https://github.com"    |

    Scenario Outline: The protocol refuses <setting> with the address <address>
      Given <setting> in a group channel
      And its forge address is <address>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | setting                  | address                   | reason                                    |
        | a forge change           | "ftp://github.com"        | forge address is not HTTP or HTTPS        |
        | a forge change           | "github.com"              | forge address is not HTTP or HTTPS        |
        | a forge change           | "https://"                | forge address is not a plain base address |
        | a forge change           | "https:///git"            | forge address is not a plain base address |
        | a forge change           | "https://user@github.com" | forge address is not a plain base address |
        | a forge change           | "https://github.com/?q"   | forge address is not a plain base address |
        | a forge change           | "https://github.com/#q"   | forge address is not a plain base address |
        | a forge change           | "https://github.com\\git"  | forge address is not a plain base address |
        | a forge change           | "https://git hub.com"     | forge address is not a plain base address |
        | a forge change           | "https://gïthub.com"      | forge address is not a plain base address |
        | a sub-channel forge edit | "ftp://github.com"        | forge address is not HTTP or HTTPS        |

  Rule: A forge address and a forge repository are not larger than the largest forge address size

    Scenario Outline: The protocol accepts <setting> whose <field> has the most bytes
      Given <setting> in a group channel
      And its <field> has the most bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | setting                  | field            |
        | a forge change           | forge address    |
        | a forge change           | forge repository |
        | a sub-channel forge edit | forge address    |

    Scenario Outline: The protocol refuses <setting> whose <field> has 1 more than the most bytes
      Given <setting> in a group channel
      And its <field> has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the <field> is too large

      Examples:
        | setting                  | field            |
        | a forge change           | forge address    |
        | a forge change           | forge repository |
        | a sub-channel forge edit | forge address    |

  Rule: The repository of a sub-channel setting follows the rule of its service

    Scenario: The protocol refuses a GitLab repository with a component ".."
      Given a sub-channel forge edit in a group channel
      And its forge provider is GitLab
      And its forge repository is "a/../b"
      When the author writes the body
      Then the protocol refuses the body: "invalid forge repository"
