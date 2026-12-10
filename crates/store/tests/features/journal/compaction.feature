Feature: Compaction

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  SQLite writes changes to a write-ahead log beside the database.
  A live reader is a reader that holds a read transaction on the log.

  Background:
    Given the caller opens a new log

  Rule: Compaction fails at once while a live reader prevents the truncation of the write-ahead log

    The caller can compact the log later.

    Background:
      Given a reader is reading the log

    @compaction
    Scenario: Compaction fails while a reader is reading the log
      When the caller tries to compact the log
      Then the store refuses compaction because a live reader prevents the truncation of the write-ahead log

    Scenario: Compaction succeeds after the reader stops
      Given the caller tries to compact the log
      And the store refuses compaction because a live reader prevents the truncation of the write-ahead log
      When the reader stops reading the log
      And the caller tries to compact the log
      Then the compaction succeeds

  Rule: Compaction does not change the checkpoint, the rows, or the records

    The rule applies to a compaction that succeeds and to a compaction that fails.

    Background:
      Given the caller writes the checkpoint "state" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      And the caller appends the record "one"

    Scenario: A compaction that succeeds keeps the contents of the log
      When the caller tries to compact the log
      Then the compaction succeeds
      When the caller opens the log again
      Then the log gives the checkpoint "state"
      And the log gives these rows:
        | Key | Value |
        | a   | one   |
      And the log gives the record "one"

    Scenario: A compaction that fails keeps the contents of the log
      Given a reader is reading the log
      When the caller tries to compact the log
      Then the store refuses compaction because a live reader prevents the truncation of the write-ahead log
      When the caller opens the log again
      Then the log gives the checkpoint "state"
      And the log gives these rows:
        | Key | Value |
        | a   | one   |
      And the log gives the record "one"

  Rule: Compaction truncates the write-ahead log and gives back the unused pages of the database

    Scenario: Compaction empties the write-ahead log
      Given the caller appends a record
      When the caller compacts the log
      Then the write-ahead log of the database is empty

    Scenario: Compaction gives back the pages of a row that a checkpoint deletes
      Given a row of the log holds a value of several pages
      When the caller writes a checkpoint that deletes the row
      And the caller compacts the log
      Then the database is not larger than the compacted database was without the row
