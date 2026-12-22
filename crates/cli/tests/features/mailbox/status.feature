@mailbox_status
Feature: Status of a mailbox state directory

  An operator runs airc mailbox status on the state directory of a mailbox.
  Members pin the endpoint and the peer authentication key that the command reports.
  The directory has an endpoint key file, a peer authentication key file, and a status file.

  Rule: Status creates the keys that a directory lacks and reports the same keys after that

    Scenario: The operator reads the keys two times before the mailbox first runs
      Given an empty mailbox state directory
      When the operator runs mailbox status
      Then the status reports a peer authentication key of suite 0003
      And the endpoint key file has format version 1
      And the peer authentication key file has format version 1
      When the operator runs mailbox status again
      Then the status reports the same endpoint and peer authentication key

  Rule: Each output mode reports the keys, the process, and the storage

    Scenario: A mailbox that never ran has no ceiling and no stall
      Given an empty mailbox state directory
      When the operator runs mailbox status
      Then the status reports these values:
        | Field             | Value |
        | running           | false |
        | storage_bytes     | 0     |
        | max_storage_bytes | null  |
        | stalled_since_ms  | null  |
      And the text output of mailbox status is:
        """
        Endpoint {endpoint}
        Peer authentication key {key}
        Not running
        Storage 0 bytes
        """
      And the plain output of mailbox status has these fields:
        | Value      |
        | {endpoint} |
        | {key}      |
        | false      |
        | 0          |
        | -          |
        | -          |

  Rule: A mailbox refuses a key file of another format version or key length
    The refusal leaves the file as it was.

    Scenario Outline: The operator <command> with format version <version> in the <file>
      Given a mailbox state directory with its keys
      And the <file> has format version <version>
      When the operator <command>
      Then the mailbox command fails with "<message>"
      And the <file> is unchanged

      Examples:
        | file                         | version | command             | message                                 |
        | endpoint key file            | 0       | runs mailbox status | invalid mailbox endpoint key            |
        | endpoint key file            | 2       | runs mailbox status | invalid mailbox endpoint key            |
        | endpoint key file            | 2       | starts the mailbox  | invalid mailbox endpoint key            |
        | peer authentication key file | 0       | runs mailbox status | invalid mailbox peer authentication key |
        | peer authentication key file | 2       | runs mailbox status | invalid mailbox peer authentication key |
        | peer authentication key file | 2       | starts the mailbox  | invalid mailbox peer authentication key |

    Scenario Outline: The key in the <file> has <length> bytes
      Given a mailbox state directory with its keys
      And the key in the <file> has <length> bytes
      When the operator runs mailbox status
      Then the mailbox command fails with "<message>"
      And the <file> is unchanged

      Examples:
        | file                         | length | message                                 |
        | endpoint key file            | 0      | invalid mailbox endpoint key            |
        | endpoint key file            | 2      | invalid mailbox endpoint key            |
        | peer authentication key file | 0      | invalid mailbox peer authentication key |
        | peer authentication key file | 2      | invalid mailbox peer authentication key |

  Rule: A mailbox refuses a status file that is malformed or of another format version
    The refusal leaves the file as it was.

    Scenario Outline: The operator <command> with a status file that holds <contents>
      Given a mailbox state directory with its keys
      And the status file holds <contents>
      When the operator <command>
      Then the mailbox command fails with "invalid mailbox status file"
      And the status file is unchanged

      Examples:
        | command             | contents                                                    |
        | runs mailbox status | {"version":0,"max_storage_bytes":1,"stalled_since_ms":null} |
        | runs mailbox status | {"version":2,"max_storage_bytes":1,"stalled_since_ms":null} |
        | runs mailbox status | {"version":1                                                |
        | starts the mailbox  | {"version":0,"max_storage_bytes":1,"stalled_since_ms":null} |
        | starts the mailbox  | {"version":2,"max_storage_bytes":1,"stalled_since_ms":null} |
        | starts the mailbox  | {"version":1                                                |

    Scenario: Status reads a status file of format version 1
      Given a mailbox state directory with its keys
      And the status file holds {"version":1,"max_storage_bytes":1,"stalled_since_ms":null}
      When the operator runs mailbox status
      Then the status reports these values:
        | Field             | Value |
        | max_storage_bytes | 1     |
