Feature: Refused versions

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  The version is the version of the database layout and of the records in it. The current version is 31; the oldest version that an upgrade accepts is 17.
  The caller opens only a database of version 31. The upgrade accepts only a version from 17 to 31.
  A reader reads the version of a database of a version from 17 to 31.
  Each refusal of a version gives the version that the store found and the current version.

  Rule: The store refuses a version outside the range of the operation and a file that is not a database

    The versions 16 and 32 are next to the range from 17 to 31. The version 30 is next to the current version.
    The version decides the refusal. The layout of the database does not.
    The store does not change a file that it refuses, and an upgrade that it refuses makes no copy.

    Scenario Outline: The store <result>: <operation>, <file>
      Given <file>
      When <operation>
      Then the store <result>
      And the file is unchanged
      And the store makes no copy

      Examples:
        | file                                                   | operation                    | result                                              |
        | a database of version 32 without tables                | a reader reads the version   | refuses version 32 and gives the current version 31 |
        | a database of version 32 without tables                | the caller opens the log     | refuses version 32 and gives the current version 31 |
        | a database of version 32 without tables                | the caller upgrades the log  | refuses version 32 and gives the current version 31 |
        | a database of version 16 with the layout of version 17 | a reader reads the version   | refuses version 16 and gives the current version 31 |
        | a database of version 16 with the layout of version 17 | the caller upgrades the log  | refuses version 16 and gives the current version 31 |
        | a database of version 32 with the layout of version 17 | a reader reads the version   | refuses version 32 and gives the current version 31 |
        | a database of version 32 with the layout of version 17 | the caller upgrades the log  | refuses version 32 and gives the current version 31 |
        | a database of version 32 with the layout of version 31 | the caller opens the log     | refuses version 32 and gives the current version 31 |
        | a database of version 30 with the layout of version 31 | the caller opens the log     | refuses version 30 and gives the current version 31 |
        | a database of version 32 with the layout of version 31 | a reader reads the checkpoint state and records | refuses version 32 and gives the current version 31 |
        | a file that is not a database                          | a reader reads the version   | refuses the file because it is not a database       |
        | a file that is not a database                          | the caller opens the log     | refuses the file because it is not a database       |
        | a file that is not a database                          | the caller upgrades the log  | refuses the file because it is not a database       |

  Rule: A path without a file, or with an empty file, has no version

    Scenario Outline: A reader finds no version for <file>
      Given <file>
      When a reader reads the version
      Then the store finds no version
      And <result>

      Examples:
        | file                  | result                   |
        | a path without a file | the store makes no file  |
        | an empty file         | the file is unchanged    |
