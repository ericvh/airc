@power_loss
Feature: Deletion across power loss

  A deletion commits its receipt, marks reclamation pending, checkpoints
  the purge, reclaims pages and truncates the write-ahead log, then clears
  the marker. A reader holds the database file as it was before the
  deletion, so that the write-ahead log keeps every frame up to
  compaction. Each copy takes the database and the log as a power cut
  could leave them. SQLite ignores the frames after the last commit frame
  whose checksum matches, and a checkpoint copies frames into the
  database and syncs it before it truncates the log.

  Background:
    Given a journal holding a message in a group to delete and in an unrelated group
    When the owner deletes the group through the driver while a reader holds the database
    And the reader leaves and I finish compaction

  Rule: A copy holds the group open and accepts the proof, or holds its tombstone and refuses reads

    Scenario Outline: Reopen the database <database> with the log <log> cut at <cut>
      Given copies of the database <database> with the log <log> cut at <cut>
      When I reopen each copy
      Then every copy keeps the unrelated group
      And every copy that inspection reports deleted holds the tombstone
      And no copy with cleanup complete holds a 16-byte sequence of the deleted ciphertext
      And the group is open in <open> copies and deleted in <deleted> copies
      And cleanup is pending in <pending> deleted copies and complete in <complete>
      And every open copy reads the message and accepts the same proof again
      And every deleted copy refuses reads of the group and accepts the same proof again
      When I resume cleanup in each copy
      Then no copy holds a 16-byte sequence of the deleted ciphertext
      When I reopen each copy
      Then the group is open in no copies and deleted in all copies
      And cleanup is pending in no deleted copies and complete in all
      And every copy keeps the unrelated group

      Examples:
        | database          | log               | cut                                     | open | deleted | pending | complete |
        | before deletion   | before compaction | each frame boundary                     | some | some    | all     | no       |
        | before deletion   | before compaction | each point inside a frame               | some | some    | all     | no       |
        | before deletion   | before compaction | each frame zeroed with later frames kept | some | some    | all     | no       |
        | before deletion   | before compaction | each point inside the header            | all  | no      | no      | no       |
        | partly compacted  | before compaction | the end                                 | no   | all     | all     | no       |
        | after compaction  | before compaction | the end                                 | no   | all     | all     | no       |
        | after compaction  | after compaction  | each frame boundary                     | no   | all     | some    | some     |
        | after compaction  | after compaction  | each point inside a frame               | no   | all     | all     | no       |
        | after compaction  | after compaction  | each frame zeroed with later frames kept | no   | all     | all     | no       |
        | after compaction  | after compaction  | each point inside the header            | no   | all     | all     | no       |
