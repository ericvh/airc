Feature: Stateless rules of replies, reactions, edits, mentions, and notices
  The author prepares a body that the protocol accepts, changes the fields
  that the scenario names, and writes the body as an entry of its log.
  The protocol accepts the body when the author can write it and read it
  again.
  The protocol refuses a body when the author cannot write it and a reader
  cannot open an entry that holds it, both for the reason that the
  scenario states.

  Rule: A reply, a reaction, and an edit name a message of the suite of the channel

    Scenario Outline: The protocol accepts <body>
      Given <body> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | body       |
        | a reaction |
        | an edit    |

    Scenario: The protocol accepts a reply to a message of the channel
      Given a message in a group channel
      And its reply target is a message of the channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario Outline: The protocol refuses <body> whose <field> is a message of another suite
      Given <body> in a group channel
      And its <field> is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "message reference uses another suite"

      Examples:
        | body       | field        |
        | a message  | reply target |
        | a reaction | target       |
        | an edit    | target       |

  Rule: A mention names an identity or an owner of the suite of the channel

    Scenario Outline: The protocol accepts <body> that mentions <target>
      Given <body> in a group channel
      And its mention is <target>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | body      | target               |
        | a message | identity 1           |
        | a message | the owner identity 1 |
        | an edit   | identity 1           |
        | an edit   | the owner identity 1 |

    Scenario Outline: The protocol refuses <body> that mentions <target>
      Given <body> in a group channel
      And its mention is <target>
      When the author writes the body
      Then the protocol refuses the body: "mention target uses another suite"

      Examples:
        | body      | target                                |
        | a message | identity 1 of another suite           |
        | a message | the owner identity 1 of another suite |
        | an edit   | identity 1 of another suite           |
        | an edit   | the owner identity 1 of another suite |

  Rule: The emoji of a reaction is one Unicode emoji

    Scenario Outline: The protocol accepts a reaction with the emoji <emoji>
      Given a reaction in a group channel
      And its emoji is <emoji>
      When the author writes the body
      Then the protocol accepts the body

      Examples: one emoji of one code point, of a joined sequence, and of a flag
        | emoji |
        | "👍"   |
        | "👩‍💻" |
        | "🇵🇹"  |

    Scenario Outline: The protocol refuses a reaction with the emoji <emoji>
      Given a reaction in a group channel
      And its emoji is <emoji>
      When the author writes the body
      Then the protocol refuses the body: "reaction must be one Unicode emoji"

      Examples:
        | emoji |
        | ""    |
        | "a"   |
        | "👍👍"  |

  Rule: A moderation notice is in a direct channel, and its source is a group channel

    Scenario: The protocol accepts a moderation notice in a direct channel
      Given a moderation notice in a direct channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a moderation notice in a group channel
      Given a moderation notice in a group channel
      When the author writes the body
      Then the protocol refuses the body: "invalid moderation notice"

    Scenario: The protocol refuses a moderation notice whose source is a direct channel
      Given a moderation notice in a direct channel
      And its source is a direct channel
      When the author writes the body
      Then the protocol refuses the body: "invalid moderation notice"

  Rule: A moderation notice names a message and a retraction of the suite of its source

    Scenario Outline: The protocol refuses a moderation notice whose <field> is a message of another suite
      Given a moderation notice in a direct channel
      And its <field> is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "invalid moderation notice"

      Examples:
        | field      |
        | target     |
        | retraction |

  Rule: A sub-channel mention notice is in a group channel and names one target or more

    Scenario: The protocol accepts a sub-channel mention notice in a group channel
      Given a sub-channel mention notice in a group channel
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a sub-channel mention notice in a direct channel
      Given a sub-channel mention notice in a direct channel
      When the author writes the body
      Then the protocol refuses the body: "invalid sub-channel mention notice"

    Scenario: The protocol refuses a sub-channel mention notice without targets
      Given a sub-channel mention notice in a group channel
      And its targets are none
      When the author writes the body
      Then the protocol refuses the body: "invalid sub-channel mention notice"

  Rule: A sub-channel mention notice names a sub-channel, a message, and targets of the suite of the channel

    Scenario Outline: The protocol accepts a sub-channel mention notice whose targets are <targets>
      Given a sub-channel mention notice in a group channel
      And its targets are <targets>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | targets                          |
        | identity 1                       |
        | identity 1, the owner identity 2 |

    Scenario Outline: The protocol refuses a sub-channel mention notice whose <field> is <value>
      Given a sub-channel mention notice in a group channel
      And its <field> is <value>
      When the author writes the body
      Then the protocol refuses the body: "<reason>"

      Examples:
        | field       | value                                 | reason                               |
        | sub-channel | a message of another suite            | message reference uses another suite |
        | message     | a message of another suite            | message reference uses another suite |
        | targets     | identity 1 of another suite           | mention target uses another suite    |
        | targets     | the owner identity 1 of another suite | mention target uses another suite    |

  Rule: A task progress, a task result, and a task cancellation name a task of the suite of the channel

    Scenario Outline: The protocol accepts <body>
      Given <body> in a group channel
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | body                |
        | a task progress     |
        | a task result       |
        | a task cancellation |

    Scenario Outline: The protocol refuses <body> whose task is a message of another suite
      Given <body> in a group channel
      And its task is a message of another suite
      When the author writes the body
      Then the protocol refuses the body: "message reference uses another suite"

      Examples:
        | body                |
        | a task progress     |
        | a task result       |
        | a task cancellation |

  Rule: A forward names a source channel and a message of the suite of the source

    Scenario Outline: The protocol accepts a forward of a message of <source>
      Given a forward in a group channel
      And its source is <source>
      And its message is <message>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | source                     | message                    |
        | another group channel      | a message of the channel   |
        | a channel of another suite | a message of another suite |

    Scenario Outline: The protocol refuses a forward of <message> from <source>
      Given a forward in a group channel
      And its source is <source>
      And its message is <message>
      When the author writes the body
      Then the protocol refuses the body: "forwarded message is not of its channel's suite"

      Examples:
        | source                     | message                    |
        | another group channel      | a message of another suite |
        | a channel of another suite | a message of the channel   |

  Rule: The text of a message and of an edit is not larger than the largest text size

    Scenario Outline: The protocol accepts <body> whose text has the most bytes
      Given <body> in a group channel
      And its text has the most bytes
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | body      |
        | a message |
        | an edit   |

    Scenario Outline: The protocol refuses <body> whose text has 1 more than the most bytes
      Given <body> in a group channel
      And its text has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the text is too large

      Examples:
        | body      |
        | a message |
        | an edit   |

  Rule: A message, an edit, and a sub-channel mention notice name no more mentions than the largest number of mentions

    Scenario Outline: The protocol accepts <body> with the most <items>
      Given <body> in a group channel
      And it has the most <items>
      When the author writes the body
      Then the protocol accepts the body

      Examples:
        | body                         | items    |
        | a message                    | mentions |
        | an edit                      | mentions |
        | a sub-channel mention notice | targets  |

    Scenario Outline: The protocol refuses <body> with 1 more than the most <items>
      Given <body> in a group channel
      And it has 1 more than the most <items>
      When the author writes the body
      Then the protocol refuses the body: the mentions are too large

      Examples:
        | body                         | items    |
        | a message                    | mentions |
        | an edit                      | mentions |
        | a sub-channel mention notice | targets  |

  Rule: The reason text of a moderation notice is not larger than the largest reason size

    Scenario: The protocol accepts a moderation notice whose reason has the most bytes
      Given a moderation notice in a direct channel
      And its reason has the most bytes
      When the author writes the body
      Then the protocol accepts the body

    Scenario: The protocol refuses a moderation notice whose reason has 1 more than the most bytes
      Given a moderation notice in a direct channel
      And its reason has 1 more than the most bytes
      When the author writes the body
      Then the protocol refuses the body: the reason text is too large
