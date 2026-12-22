Feature: Upgrade of supported versions

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  The version is the version of the database layout and of the records in it. The current version is 41; the oldest version that an upgrade accepts is 17.
  The store refuses to open a database of an older version until the caller upgrades it.
  The upgrade does one step for each version. Each step is one transaction.
  The caller's upgrade rewrites what the caller stored, given the version that the step starts from.
  The store calls it only in the step from version 17, where the layout changes.
  When a scenario does not state what the caller's upgrade does, it returns the contents that it gets.
  A reader reads the version of a database, and from version 21 its checkpoint state and records.

  Rule: A database of version 17 opens only through an upgrade

    Background:
      Given a database of version 17 with the checkpoint "entries and state" and the records "one", "two"

    Scenario: The store refuses to open a database of version 17
      When the caller opens the log
      Then the store refuses version 17 and gives the current version 41

    Scenario: The upgrade from version 17 gives the stored contents to the caller's upgrade and keeps what it returns
      Given the caller's upgrade returns the checkpoint "state", the row "a" with the value "entry", and the records "two", "three"
      When the caller upgrades the log
      Then the caller's upgrade ran for version 17 only
      And the caller's upgrade got the checkpoint "entries and state" and the records "one", "two"
      And the log gives the checkpoint "state"
      And the log gives these rows:
        | Key | Value |
        | a   | entry |
      And the log gives the records "two", "three" in order
      And the database has version 41

  Rule: The upgrade of a database of version 41 does not run the caller's upgrade and keeps the contents

    Scenario: The caller upgrades a log a second time
      Given a database of version 17 with the checkpoint "entries and state" and the records "one", "two"
      And the caller upgrades the log
      When the caller upgrades the log
      Then the caller's upgrade did not run
      And the log gives the checkpoint "entries and state"
      And the log gives the records "one", "two" in order
      And the database has version 41

  Rule: A step that fails leaves the database at the version it had

    Scenario: The caller's upgrade fails in the step from version 17
      Given a database of version 17 with the checkpoint "entries and state" and the records "one", "two"
      And the caller's upgrade fails with "not understood"
      When the caller upgrades the log
      Then the store refuses the upgrade from version 17 with "not understood"
      And the database is unchanged

  Rule: A reader reads the checkpoint state and records of a database from version 21 on

    The reader does not change the database, also when the store refuses the version.

    Scenario: The store refuses to read the checkpoint state and records of a database of version 17
      Given a database of version 17 with the checkpoint "entries and state" and the records "one", "two"
      When a reader reads the checkpoint state and records
      Then the store refuses version 17 and gives the current version 41
      And the database is unchanged

    Scenario Outline: A reader reads a database of version <version>
      Given a database of version <version> with the checkpoint "state", the row "a" with the value "entry", and the records "one", "two"
      When a reader reads the checkpoint state and records
      Then <reading>
      And the database is unchanged

      Examples:
        | version | reading                                                                      |
        | 18      | the store refuses version 18 and gives the current version 41                |
        | 19      | the store refuses version 19 and gives the current version 41                |
        | 20      | the store refuses version 20 and gives the current version 41                |
        | 21      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 22      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 23      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 24      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 25      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 26      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 27      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 28      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 29      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 30      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 31      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 32      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 33      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 34      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 35      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 36      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 37      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 38      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 39      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 40      | the reader gets the checkpoint "state" and the records "one", "two" in order |
        | 41      | the reader gets the checkpoint "state" and the records "one", "two" in order |

  Rule: A database of a version from 18 to 40 keeps its contents through the upgrade

    Scenario Outline: The upgrade of a database of version <version> keeps its contents
      Given a database of version <version> with the checkpoint "state", the row "a" with the value "entry", and the records "one", "two"
      When the caller upgrades the log
      Then the caller's upgrade did not run
      And the log gives the checkpoint "state"
      And the log gives these rows:
        | Key | Value |
        | a   | entry |
      And the log gives the records "one", "two" in order
      And the database has version 41

      Examples:
        | version |
        | 18      |
        | 19      |
        | 20      |
        | 21      |
        | 22      |
        | 23      |
        | 24      |
        | 25      |
        | 26      |
        | 27      |
        | 28      |
        | 29      |
        | 30      |
        | 31      |
        | 32      |
        | 33      |
        | 34      |
        | 35      |
        | 36      |
        | 37      |
        | 38      |
        | 39      |
        | 40      |
