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
      When the caller writes the checkpoint "state"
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
      Given the caller writes the checkpoint "" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
        | put    | b   | two   |
        | put    | c   | three |
      When the caller writes the checkpoint "" with these row changes:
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
      When the caller writes the checkpoint "" with these row changes:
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
      Given the caller writes the checkpoint "" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      When the caller writes the checkpoint "state"
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value |
        | a   | one   |

  Rule: The log gives the rows in the byte order of their keys

    The key "ab" comes before the key "b", although it is longer.

    Scenario: The caller puts rows in an order that is not the key order
      When the caller writes the checkpoint "" with these row changes:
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

    Scenario Outline: The log gives back the checkpoint <value> exactly
      When the caller writes the checkpoint <value>
      And the caller opens the log again
      Then the log gives the checkpoint value that the caller wrote

      Examples:
        | value                    |
        | ""                       |
        | "x"                      |
        | with incompressible data |
        | with repeating data      |

  Rule: The store compresses the checkpoint value only where that saves an eighth of it

    A value shorter than the compression threshold is stored as it is. A longer value is stored compressed when compression saves at least an eighth of it, and as it is otherwise.

    Scenario: The store keeps a long repetitive checkpoint value in fewer bytes
      When the caller writes the checkpoint with repeating data
      Then the database stores the checkpoint value in fewer bytes than the value

    Scenario Outline: The store keeps the checkpoint <value> as it is
      When the caller writes the checkpoint <value>
      Then the database stores the checkpoint value as it is

      Examples:
        | value                                                     |
        | "state"                                                   |
        | with incompressible data                                  |
        | with slightly repeating data                              |
        | with repeating data of the compression threshold - 1 bytes |

    Scenario: The store compresses a repetitive value as long as the compression threshold
      When the caller writes the checkpoint with repeating data of the compression threshold bytes
      Then the database stores the checkpoint value in fewer bytes than the value

  Rule: The store refuses to open a log whose compressed checkpoint value does not decompress

    Scenario: The store reports a log with such a checkpoint value as damaged
      Given the caller writes the checkpoint with repeating data
      And the stored checkpoint value of the log does not decompress
      When the caller opens the log again
      Then the store refuses to open the log because it is damaged

    Scenario: The store reports a log whose checkpoint value has an unknown encoding as damaged
      Given the caller writes the checkpoint "state"
      And the stored checkpoint value of the log has an encoding the store does not know
      When the caller opens the log again
      Then the store refuses to open the log because it is damaged

  Rule: An append can change rows with its records

    An append changes rows as a checkpoint does, in the same transaction as its records. A later checkpoint keeps the rows that it does not name.

    Scenario: A checkpoint keeps the rows of an earlier append that it does not name
      When the caller appends the record "names a" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      And the caller writes the checkpoint "state"
      And the caller opens the log again
      Then the log gives these rows:
        | Key | Value |
        | a   | one   |

    Scenario: The log gives the record and the row of one append
      When the caller appends the record "names a" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      And the caller opens the log again
      Then the log gives the record "names a"
      And the log gives these rows:
        | Key | Value |
        | a   | one   |

  Rule: A row reader reads the committed rows by key

    A row reader has a connection of its own: its reads wait neither for appends nor for compaction.

    Scenario: A row reader reads a row by its key
      Given the caller writes the checkpoint "" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      When the row reader reads the row "a"
      Then the row reader gives "one"

    Scenario: A row reader gives no row for a key that the checkpoint does not hold
      Given the caller writes the checkpoint "" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      When the row reader reads the row "b"
      Then the row reader gives no row

    Scenario: A row reader reads a row of a checkpoint written after the reader was made
      Given the caller has a row reader of the log
      When the caller writes the checkpoint "" with these row changes:
        | Change | Key | Value |
        | put    | a   | two   |
      And the row reader reads the row "a"
      Then the row reader gives "two"

    Scenario: A row reader reads a row that an append put
      Given the caller has a row reader of the log
      When the caller appends the record "names a" with these row changes:
        | Change | Key | Value |
        | put    | a   | one   |
      And the row reader reads the row "a"
      Then the row reader gives "one"
