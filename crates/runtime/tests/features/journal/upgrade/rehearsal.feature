@rehearsal
Feature: Rehearse a journal upgrade

  Rule: Rehearsal predicts the backup without changing the original

    Scenario Outline: The journal is <source>
      Given the journal is <source>
      When I rehearse the journal upgrade
      Then rehearsal finds <version>
      And rehearsal predicts <copy>
      And the journal is unchanged with no upgrade copy or scratch directory

      Examples:
        | source     | version             | copy           |
        | missing    | no journal          | no backup      |
        | current    | the current version | no backup      |
        | version 18 | version 18          | journal.db.v18 |
        | version 34 | version 34          | journal.db.v34 |
        | version 35 | version 35          | journal.db.v35 |
        | version 36 | version 36          | journal.db.v36 |
        | version 37 | version 37          | journal.db.v37 |

    Scenario: Opening after rehearsal creates the predicted backup
      Given the journal is version 18
      When I rehearse the journal upgrade
      Then rehearsal predicts journal.db.v18
      When I open the journal
      Then the journal opens at the current version
      And the backup keeps journal version 18

  Rule: Cleanup preserves a lock held by a running rehearsal

    Scenario Outline: Check <lock> during <action>
      Given a rehearsal directory with <lock>
      When I <action>
      Then the rehearsal directory is <result>

      Examples:
        | lock             | action                    | result  |
        | a held lock      | clean up stale rehearsals | kept    |
        | an unlocked file | clean up stale rehearsals | removed |
        | no lock file     | clean up stale rehearsals | removed |
        | a held lock      | open the journal          | kept    |
        | an unlocked file | open the journal          | removed |
        | no lock file     | open the journal          | removed |
