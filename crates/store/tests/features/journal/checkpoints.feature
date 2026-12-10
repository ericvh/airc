Feature: Checkpoints

  The store keeps a log in one SQLite database. The caller is the program that uses the store.
  The log gives its checkpoint, rows, and records when the caller opens it.
  A checkpoint is one value and a set of rows. Each row has a key and a value. A value can be empty.
  The tail is the records that the caller appended after the latest checkpoint.

  Background:
    Given the caller opens a new log

  Rule: A checkpoint replaces the value of the earlier checkpoint and discards the tail

    Scenario: A checkpoint discards the records before it and keeps the records after it
      Given the caller appends the record "old"
      When the caller writes a checkpoint
      And the caller appends the record "new"
      And the caller opens the log again
      Then the log gives the record "new"

    Scenario: The log gives the value of the latest checkpoint
      Given the caller writes the checkpoint "first"
      When the caller writes the checkpoint "second"
      And the caller opens the log again
      Then the log gives the checkpoint "second"

  Rule: A checkpoint applies its row changes in order and keeps the rows that it does not name

    A put stores the value under the key and replaces an earlier value. A deletion removes the row with the key.
    The deletion of a key without a row changes nothing.

    Scenario: A checkpoint changes only the rows that it names
      Given the caller writes a checkpoint with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
        | put    | b   | two   |
        | put    | c   | three |
      When the caller writes a checkpoint with these row changes:
        | Change | Key    | Value |
        | put    | b      | TWO   |
        | delete | c      |       |
        | delete | absent |       |
        | put    | d      |       |
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value |
        | a   | one   |
        | b   | TWO   |
        | d   |       |

    Scenario: The last change to a key in one checkpoint decides the row
      When the caller writes a checkpoint with these row changes:
        | Change | Key | Value  |
        | put    | a   | first  |
        | put    | a   | second |
        | put    | b   | one    |
        | delete | b   |        |
        | delete | c   |        |
        | put    | c   | new    |
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value  |
        | a   | second |
        | c   | new    |

    Scenario: A checkpoint without row changes keeps the rows
      Given the caller writes a checkpoint with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      When the caller writes a checkpoint
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value |
        | a   | one   |

  Rule: The log gives the rows in the byte order of their keys

    The key "ab" comes before the key "b", although it is longer.

    Scenario: The caller puts rows in an order that is not the key order
      When the caller writes a checkpoint with these row changes:
        | Change | Key | Value |
        | put    | b   | two   |
        | put    | a   | one   |
        | put    | c   | three |
        | put    | ab  | four  |
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value |
        | a   | one   |
        | ab  | four  |
        | b   | two   |
        | c   | three |

  Rule: The log gives back each byte of the checkpoint value

    Scenario Outline: The log gives back <value> exactly
      When the caller writes <value>
      And the caller opens the log again
      Then the log gives the checkpoint value that the caller wrote

      Examples:
        | value                                                 |
        | an empty checkpoint value                             |
        | a checkpoint value of one byte                        |
        | a checkpoint value that does not compress             |
        | a long checkpoint value that repeats a short sequence |

  Rule: The store keeps the checkpoint value compressed

    Scenario: The store keeps a long repetitive checkpoint value in fewer bytes
      When the caller writes a long checkpoint value that repeats a short sequence
      Then the database stores the checkpoint value in fewer bytes than the value

  Rule: The store refuses to open a log whose checkpoint value does not decompress

    Scenario: The store reports a log with such a checkpoint value as damaged
      Given the stored checkpoint value of the log does not decompress
      When the caller opens the log again
      Then the store refuses to open the log because it is damaged
