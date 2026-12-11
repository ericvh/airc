Feature: Stateless rules of sub-channel operations
  A sub-channel operation is a control entry of a group channel.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A sub-channel operation is in a group channel

    Scenario Outline: The protocol accepts <operation> in a group channel
      Given <operation> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation              |
        | a sub-channel creation |
        | a sub-channel edit     |
        | a forge change         |
        | a guide publication    |

    Scenario Outline: The protocol refuses <operation> in a direct channel
      Given <operation> in a direct channel
      When the author writes the body
      Then the protocol refuses the body: "sub-channel in a direct channel"

      Examples:
        | operation              |
        | a sub-channel creation |
        | a sub-channel edit     |
        | a forge change         |
        | a guide publication    |

  Rule: A sub-channel operation names entries of the suite of the channel

    Scenario Outline: The protocol refuses <operation> whose <field> is a message of another suite
      Given <operation> in a group channel
      And its <field> is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "sub-channel reference uses another suite"

      Examples:
        | operation              | field       |
        | a sub-channel creation | parent      |
        | a sub-channel edit     | sub-channel |
        | a sub-channel edit     | previous    |
        | a forge change         | previous    |

  Rule: A sub-channel name has one character or more, and each is a lower-case ASCII letter, a digit, "-", or "_"

    Scenario Outline: The protocol accepts <operation> with a name of each kind of character
      Given <operation> in a group channel
      And its name is "a-b_2"
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation              |
        | a sub-channel creation |
        | a sub-channel edit     |

    Scenario Outline: The protocol refuses <operation> with the name <name>
      Given <operation> in a group channel
      And its name is <name>
      When the author writes the body
      Then the protocol refuses the body: "invalid sub-channel name"

      Examples:
        | operation              | name     |
        | a sub-channel creation | ""       |
        | a sub-channel creation | "Design" |
        | a sub-channel creation | "a.b"    |
        | a sub-channel creation | "a/b"    |
        | a sub-channel creation | "a b"    |
        | a sub-channel creation | "é"      |
        | a sub-channel edit     | ""       |
        | a sub-channel edit     | "Design" |
        | a sub-channel edit     | "a.b"    |
        | a sub-channel edit     | "a/b"    |
        | a sub-channel edit     | "a b"    |
        | a sub-channel edit     | "é"      |

  Rule: A sub-channel name is not larger than the largest name size, and a description is not larger than the largest description size

    Scenario Outline: The protocol accepts <operation> whose <field> has the most bytes
      Given <operation> in a group channel
      And its <field> has the most bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | operation              | field       |
        | a sub-channel creation | name        |
        | a sub-channel creation | description |
        | a sub-channel edit     | name        |
        | a sub-channel edit     | description |

    Scenario Outline: The protocol refuses <operation> whose <field> has 1 more than the most bytes
      Given <operation> in a group channel
      And its <field> has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the <what> is too large

      Examples:
        | operation              | field       | what                    |
        | a sub-channel creation | name        | sub-channel name        |
        | a sub-channel creation | description | sub-channel description |
        | a sub-channel edit     | name        | sub-channel name        |
        | a sub-channel edit     | description | sub-channel description |

  Rule: The guide has a byte limit

    @channel_guide
    Scenario: The protocol accepts the largest guide
      Given a guide publication in a group channel
      And its guide has the most bytes
      When the author writes the body
      Then the protocol accepts the body

    @channel_guide
    Scenario: The protocol refuses a guide above the limit
      Given a guide publication in a group channel
      And its guide has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the channel guide is too large

  Rule: A forge repository has two components on GitHub and two or more on GitLab, and no component is empty, ".", or ".."

    Scenario Outline: The protocol accepts a forge change for the <provider> repository <repository>
      Given a forge change in a group channel
      And its forge provider is <provider>
      And its forge repository is <repository>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | provider | repository               |
        | GitHub   | "owner/repository"       |
        | GitLab   | "group/owner/repository" |

    Scenario Outline: The protocol refuses a forge change for the <provider> repository <repository>
      Given a forge change in a group channel
      And its forge provider is <provider>
      And its forge repository is <repository>
      When the author writes the body
      Then the protocol refuses the body: "invalid forge repository"

      Examples:
        | provider | repository               |
        | GitHub   | "repository"             |
        | GitHub   | "group/owner/repository" |
        | GitHub   | "./repository"           |
        | GitHub   | "../repository"          |
        | GitHub   | "owner/"                 |
        | GitLab   | "owner//repository"      |
        | GitLab   | "repository"             |
