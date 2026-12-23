@migration @migration_archives
Feature: History archives

  An exporter gives a recipient the epoch keys of a source group and signed
  entries of that group. The epoch keys are sealed to the KEM key of the
  recipient. A single archive holds the keys and the entries in one file. A
  large archive is a manifest and ordered parts. The manifest holds the keys
  and commits to each part, and the parts hold the entries.

  Rule: An archive gives the epoch keys to its recipient only

    Background:
      Given an exporter seals an epoch key and 1 entry of a classic group to a post-quantum recipient

    Scenario: The recipient reads the archive
      When a replica reads the archive file
      Then the file has archive version 1
      And the archive names the group and the recipient
      And the archive holds the exported entries
      And the recipient opens the exported epoch key

    Scenario: The epoch key is secret
      Then another KEM key does not open the epoch key
      And the archive file does not contain the epoch key

  Rule: An archive holds signed entries of its source

    Background:
      Given an exporter seals an epoch key and 1 entry of a classic group to a post-quantum recipient

    Scenario: The exporter cannot add an entry of another group
      When the exporter seals an archive with an entry of another group
      Then the migration check refuses: "history archive envelope belongs to another channel"

    Scenario: A replica refuses an entry with a changed signature
      When a replica reads the archive with a changed entry signature
      Then the migration check refuses: "invalid signature"

  Rule: The epoch keys fit the source and are in epoch order

    Scenario Outline: An archive with <keys>
      Given an exporter seals an epoch key and 1 entry of a classic group to a post-quantum recipient
      When the exporter seals an archive with <keys>
      Then the migration check refuses: "<reason>"

      Examples:
        | keys                     | reason                                            |
        | the same epoch two times | history archive epochs are not strictly ascending |
        | a key of 3 bytes         | history archive key does not fit the source suite |

  Rule: An archive has a limited size

    Scenario: A replica refuses a file above the limit
      When a replica reads a history archive of 1 more than the most bytes
      Then the migration check refuses: the history archive is too large

  Rule: A manifest commits to its parts

    Background:
      Given an exporter splits 6 entries of a classic group into parts
      And the exporter seals an epoch key and a cutover in the manifest of the parts

    Scenario: The recipient reads the manifest and its parts
      When a replica reads the manifest file
      Then the file has archive version 2
      And the manifest names the cutover and the total size of the parts
      And the recipient opens the exported epoch key
      And the manifest accepts each part at its index
      And the parts hold the exported entries in order

    Scenario Outline: A manifest accepts only its own parts
      When a replica checks <part>
      Then <result>

      Examples:
        | part                                                 | result                                                                          |
        | the first part against a manifest of the first part  | the migration check succeeds                                                    |
        | the second part against a manifest of the first part | the migration check refuses: "history archive part is outside its manifest"     |
        | a first part with other entries                      | the migration check refuses: "history archive part does not match its manifest" |

    Scenario: A manifest needs a part
      When the exporter seals a manifest with no parts
      Then the migration check refuses: "a history archive manifest needs a part"

    Scenario Outline: A replica does not read <file>
      When a replica reads <file>
      Then the migration check refuses: "<reason>"

      Examples:
        | file                             | reason                                       |
        | the manifest as a single archive | unsupported history archive version          |
        | a single archive as a manifest   | unsupported history archive manifest version |
