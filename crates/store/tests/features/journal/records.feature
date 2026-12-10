Feature: Appended records

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  The records are the tail of the log: what the caller appended after the checkpoint.
  A record is a sequence of bytes that the store keeps as the caller gives it. A record can be empty.

  Rule: A new log has no checkpoint, no rows, and no records

    Scenario: The caller opens a new log
      When the caller opens a new log
      Then the log has no checkpoint, no rows, and no records

  Rule: The log gives the records in append order

    Background:
      Given the caller opens a new log

    Scenario: The log keeps the order of records from several appends and openings
      When the caller appends the records "one", "two"
      And the caller opens the log again
      And the caller appends the records "three", "one"
      And the caller opens the log again
      Then the log gives the records "one", "two", "three", "one" in order

  Rule: The log keeps each record as the caller gave it

    An empty record is a record. An append of no records stores nothing.

    Background:
      Given the caller opens a new log

    Scenario Outline: An append of <append> leaves <result> in the log
      When the caller appends <append>
      And the caller opens the log again
      Then the log gives <result>

      Examples:
        | append        | result        |
        | the record "" | the record "" |
        | no records    | no records    |

  Rule: An append stores all of its records, or none if the process stops during the append

    The process is the process of the caller.

    Scenario: The log has no record of an append that the process did not complete
      Given the caller opens a new log
      And the caller appends the record "kept"
      When the process stops before the end of an append that wrote the records "lost", "also lost"
      And the caller opens the log again
      Then the log gives the record "kept"
