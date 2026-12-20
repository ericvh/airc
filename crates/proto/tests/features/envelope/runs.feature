@runs
Feature: Runs of entries signed once

  An author signs consecutive entries of its log in one channel once: a signature over the root of a Merkle tree of their IDs. Each entry carries that signature and the path from its ID to the root, so that it opens alone. An entry's ID covers its header, as it does for an entry signed alone.

  Rule: Each entry of a run opens alone

    Scenario Outline: Open each entry of a <suite> run of <count>
      Given a run of <count> chats signed with the <suite> suite
      Then each entry of the run opens alone with the ID its sealing gave

      Examples:
        | suite   | count |
        | classic | 1     |
        | classic | 5     |
        | classic | 64    |
        | hybrid  | 7     |

  Rule: A proof places its entry at one position of one run

    Scenario Outline: Refuse the third entry of a run with <change>
      Given a run of 5 chats signed with the classic suite
      When the recipient opens the third entry with <change>
      Then opening the run entry fails

      Examples:
        | change                                 |
        | the proof of the second entry          |
        | its run's first position moved by one  |
        | its run's count changed                |
        | a hash of its path changed             |
        | a changed run signature                |
        | the proof of another run of the author |

  Rule: Only consecutive entries of the run version are sealed as a run

    Scenario Outline: Refuse to seal <run> as a run
      Given the author prepares <run>
      When the author seals them as a run
      Then the protocol refuses the run: "<reason>"

      Examples:
        | run                                          | reason                                                          |
        | no entries                                   | an empty run                                                    |
        | two chats of version 21                      | a run entry is not of the run version                           |
        | chats at positions 0 and 2                   | a run is not consecutive entries of one author in one channel   |
        | more chats than a run holds                  | too many run entries                                            |
