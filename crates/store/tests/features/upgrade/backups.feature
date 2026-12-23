Feature: Copies before an upgrade

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  The version is the version of the database layout and of the records in it. The current version is 41; the oldest version that an upgrade accepts is 17.
  Before the first step, the upgrade copies the database beside itself, under its name and the suffix ".v" and the version, for example "journal.db.v17".
  The store never removes the copy.
  A matching copy is a regular file, readable by the user only, that is not the database itself and has its version, checkpoint, rows, records and private state.
  A conflicting copy is a file at the path of the copy that is not a matching copy.
  The user is the account that owns the file.
  The caller's upgrade rewrites what the caller stored, given the version that the step starts from.

  Rule: The upgrade copies the database before the first step

    Scenario: The copy holds the database of version 17 as it was before the upgrade
      Given a database of version 17 at "journal.db" with the checkpoint "entries and state" and the records "one", "two"
      When the caller upgrades the log at "journal.db"
      Then the database of version 17 at "journal.db.v17" has the checkpoint "entries and state" and the records "one", "two"

    Scenario: An upgrade that fails in the first step leaves the copy
      Given a database of version 17 at "journal.db" with the checkpoint "entries and state" and the records "one", "two"
      And the caller's upgrade fails with "not understood"
      When the caller upgrades the log at "journal.db"
      Then the database of version 17 at "journal.db.v17" has the checkpoint "entries and state" and the records "one", "two"

    Scenario Outline: The upgrade of a database of version <version> copies it under the suffix of that version
      Given a database of version <version> at "journal.db" with the checkpoint "state", the row "a" with the value "entry", and the records "one", "two"
      When the caller upgrades the log at "journal.db"
      Then the database at "journal.db.v<version>" has version <version>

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

    Scenario: The upgrade of a database of version 41 has no step and makes no copy
      Given the caller opens a new log
      When the caller upgrades the log
      Then the store makes no copy

    # "\xNN" in a path is the byte NN. The bytes EF BF BD are the UTF-8 form of the
    # replacement character, which a lossy conversion of the byte FF gives.
    @linux
    Scenario: The copy path keeps a directory name that is not UTF-8
      Given a directory at "state-\xff"
      And a directory at "state-\xef\xbf\xbd"
      And a database of version 17 at "state-\xff/journal.db" with the checkpoint "value" and the record "record"
      When the caller upgrades the log at "state-\xff/journal.db"
      Then the database at "state-\xff/journal.db.v17" has version 17
      And the directory at "state-\xef\xbf\xbd" is empty

  @unix
  Rule: The copy is readable by the user only

    Scenario: The copy of a database of version 17
      Given a database of version 17 at "journal.db" with the checkpoint "entries and state" and the records "one", "two"
      When the caller upgrades the log at "journal.db"
      Then the database at "journal.db.v17" is readable by the user only

    Scenario: The copy of a database that others can read
      Given a database of version 17 at "journal.db" with the checkpoint "entries and state" and the records "one", "two"
      And others can read the database at "journal.db"
      When the caller upgrades the log at "journal.db"
      Then the database at "journal.db.v17" is readable by the user only

  Rule: A matching copy must include the same private state

    Background:
      Given a database of version 34 at "journal.db" with the checkpoint "state", the row "a" with the value "entry", and the record "one"
      And the database at "journal.db" has private state "pending"
      And a matching copy of "journal.db" is at "journal.db.v34"

    Scenario: Reuse an interrupted backup and preserve its private state
      When the caller upgrades the log at "journal.db"
      Then the log gives the private state "pending"
      And the database at "journal.db.v34" is unchanged

    Scenario: Refuse a stale copy even when the checkpoint and tail still match
      Given the database at "journal.db" has private state "withdrawn"
      When the caller upgrades the log at "journal.db"
      Then the store refuses the upgrade from version 34 because "journal.db.v34" is a conflicting copy
      And the database at "journal.db" is unchanged
      And the database at "journal.db.v34" is unchanged

  Rule: A matching copy is reused and a conflicting copy stops the upgrade

    A conflicting copy leaves the database and the copy unchanged.

    Background:
      Given a database of version 17 at "journal.db" with the checkpoint "kept" and the record "one"

    Scenario: The upgrade reuses a matching copy
      Given a matching copy of "journal.db" is at "journal.db.v17"
      When the caller upgrades the log at "journal.db"
      Then the log gives the checkpoint "kept"
      And the log gives the record "one"
      And the database at "journal.db.v17" is unchanged

    Scenario: The upgrade reuses the copy that an interrupted upgrade left
      Given an interrupted upgrade of "journal.db" left its copy at "journal.db.v17"
      When the caller upgrades the log at "journal.db"
      Then the log gives the checkpoint "kept"
      And the log gives the record "one"
      And the database at "journal.db.v17" is unchanged

    Scenario: The upgrade stops when the copy belongs to another database
      Given a database of version 17 at "other.db" with the checkpoint "kept" and the record "other"
      And a matching copy of "other.db" is at "journal.db.v17"
      When the caller upgrades the log at "journal.db"
      Then the store refuses the upgrade from version 17 because "journal.db.v17" is a conflicting copy
      And the caller's upgrade did not run
      And the database at "journal.db" is unchanged
      And the database at "journal.db.v17" is unchanged

    Scenario Outline: The upgrade stops when <copy> is at the copy path
      Given <copy> is at "journal.db.v17"
      When the caller upgrades the log at "journal.db"
      Then the store refuses the upgrade from version 17 because "journal.db.v17" is a conflicting copy
      And the caller's upgrade did not run
      And the database at "journal.db" is unchanged
      And the database at "journal.db.v17" is unchanged

      Examples:
        | copy                                                   |
        | a hard link to "journal.db"                            |
        | a copy with another version of "journal.db"            |

      @unix
      Examples:
        | copy                                                   |
        | a publicly readable copy of "journal.db"               |
        | a symbolic link to a matching copy of "journal.db"     |
