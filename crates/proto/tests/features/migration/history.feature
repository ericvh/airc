@migration @migration_history
Feature: Migration history

  History evidence names a source channel and the last included entry of each
  author log, the head. The heads are in author order. The commitment is the
  hash of the evidence file, and the migration proposal carries it.

  Rule: The same heads give the same evidence

    Background:
      Given a group history has the heads of Alice and Bob

    Scenario: The order in which a caller lists the heads has no effect
      When a caller lists the heads in reverse order
      Then the two histories are equal

    Scenario: The commitment covers the canonical file
      Then the history file is version 1, the source and the heads in author order
      And the commitment is the classic hash of the file under "airc/channel-migration-history/v1"

    Scenario Outline: The commitment changes with <change>
      When a caller makes the history with <change>
      Then the two commitments are different

      Examples:
        | change                            |
        | Alice's head at the next position |
        | another source                    |

  Rule: The version 1 file does not change

    Scenario: Read a file from an independent encoder
      When a replica reads the version 1 history fixture
      Then the history has one head at position 130
      And the source digest is 32 bytes of 0x11 and the head digest is 32 bytes of 0x22
      And encoding the history gives the bytes of the fixture
      And the commitment bytes are cddf65a8a110e1d9978ac718bb5d48802a260d6c1d7b51ff66ed52d3884972c7

  Rule: The evidence has one head for each author

    Background:
      Given a group history has the heads of Alice and Bob

    Scenario: A caller cannot list an author two times
      When a caller lists the head of Alice two times
      Then the migration check refuses: "duplicate or unsorted migration history authors"

    Scenario Outline: A replica refuses a file with <change>
      When a replica reads the history with <change>
      Then the migration check refuses: "<reason>"

      Examples:
        | change                     | reason                                          |
        | its heads in reverse order | duplicate or unsorted migration history authors |
        | an overlong head count     | non-canonical encoding                          |

  Rule: The kind of channel limits the number of heads

    Scenario: A direct history can have no heads
      When a caller makes a direct history with no heads
      Then the migration check succeeds
      And a replica reads the same history from its file

    Scenario: A group history has the genesis at least
      When a caller makes a group history with no heads
      Then the migration check refuses: "group migration history has no heads"

    Scenario Outline: A <kind> file that claims too many heads
      When a replica reads a <kind> history that claims 1 more head than the most
      Then the migration check refuses: the <limit> are too large

      Examples:
        | kind   | limit                          |
        | group  | migration history heads        |
        | direct | direct migration history heads |
