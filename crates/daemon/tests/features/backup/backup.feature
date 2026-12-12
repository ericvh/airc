@daemon_backup
Feature: Backup of a daemon state directory

  A backup copies the daemon's current files and history archives to a
  private directory. A running daemon's journal can still have committed
  records in its write-ahead log when the backup starts.

  Rule: An absent or empty destination receives the state files and history archives

    Scenario Outline: The backup copies the expected files to <destination>
      Given the source has keys, saved state, settings, and history archives
      And the backup destination is <destination>
      When the operator backs up the state directory
      Then the backup lists these files in order and contains only these files with private Unix permissions
        | file               | contents         |
        | keys.json          | original bytes   |
        | state.json         | original bytes   |
        | daemon.yaml        | original bytes   |
        | history/ab.archive | original bytes   |
        | history/cd.part    | original bytes   |
      And the backup reports no journal version

      Examples:
        | destination        |
        | an absent path     |
        | an empty directory |

  Rule: An invalid source or destination leaves the destination intact

    Scenario Outline: The backup refuses <destination>
      Given the source has keys
      And the backup destination is <destination>
      When the operator backs up the state directory
      Then the backup is refused because the destination is invalid
      And the backup destination stays unchanged

      Examples:
        | destination            |
        | a file                |
        | a non-empty directory  |

    Scenario: A source without keys leaves an absent destination absent
      Given the source has no keys
      And the backup destination is an absent path
      When the operator backs up the state directory
      Then the backup is refused because the source is not initialized
      And the backup destination stays unchanged

  Rule: The backup includes the journal checkpoint and committed tail

    Scenario: A journal record in the write-ahead log is present in the backup
      Given the source has keys
      And the source journal holds a checkpoint and a committed message in its write-ahead log
      And the backup destination is an absent path
      When the operator backs up the state directory
      Then the backup lists these files in order and contains only these files with private Unix permissions
        | file       | contents         |
        | keys.json  | original bytes   |
        | journal.db | journal snapshot |
      And the backup reports the version of the copied journal
      When the source journal commits another message
      Then the backed-up journal holds the checkpoint and the first message
