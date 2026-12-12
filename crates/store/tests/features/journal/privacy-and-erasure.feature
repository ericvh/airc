Feature: Privacy and erasure of the database

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  SQLite writes changes to a write-ahead log beside the database.
  The user is the account that owns the database.
  A body is content that the caller stores in a record or in the value of a row.

  Rule: The store creates the database and its write-ahead log readable by the user only

    The rule applies to a database that the store creates. The store does not change the mode of a database that exists.

    @unix
    Scenario: A new log is readable by the user only
      When the caller opens a new log
      And the caller appends the record "record"
      Then the database is readable by the user only
      And the write-ahead log of the database is readable by the user only

    @unix
    Scenario: The store keeps the mode of a database that others can read
      Given the caller opens a new log
      And others can read the database
      When the caller opens the log
      Then others can read the database

  Rule: A body that a checkpoint discards, deletes, or replaces leaves the database and its write-ahead log at the next compaction

    A checkpoint discards all records. It deletes or replaces only the rows that it names.
    The value that replaces the value of a row holds no part of the body.
    The rule applies after the caller writes the checkpoint and then compacts the log.

    Background:
      Given the caller opens a new log

    Scenario: A checkpoint discards a record that holds a body
      Given a record of the log holds a body
      When the caller writes the checkpoint "state"
      And the caller tries to compact the log
      Then the compaction succeeds
      And no part of the body is in the database or in its write-ahead log

    Scenario Outline: A checkpoint <change> a row that holds a body
      Given a row of the log holds a body
      When the caller writes the checkpoint "state" with these row changes:
        | Change      | Key   | Value   |
        | <operation> | entry | <value> |
      And the caller tries to compact the log
      Then the compaction succeeds
      And no part of the body is in the database or in its write-ahead log

      Examples:
        | change                | operation | value   |
        | deletes               | delete    |         |
        | replaces the value of | put       | header: |
