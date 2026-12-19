@signing_marker
Feature: Checking the signing marker when opening a daemon journal

  The signing marker records the daemon's own positions and, on Unix,
  the journal's file identity. The daemon compares both at startup.
  The offline migration authority compares file identity and keeps
  the recorded positions for the next daemon startup.

  Rule: A first startup creates a marker without holding signing

    Scenario: An unchanged journal remains writable after restart
      Given the journal holds position 2 in the first channel
      When the daemon checks the journal
      Then signing has no hold
      And the signing marker records position 2 for the first channel
      When the daemon checks the journal again
      Then signing has no hold
      And the check adds no hold record to the journal
      When the daemon sends a message in the first channel
      Then the message advances the journal to position 3 in the first channel

  Rule: The daemon holds signing on a rollback and both checks hold signing for a different file

    Scenario Outline: The <reader> opens <journal>
      Given the journal holds position 2 in the first channel
      And the operator saves a copy of the journal
      And the daemon sends a message in the first channel
      And the daemon records its current signing marker
      And the journal on disk is <journal>
      When the <reader> checks the journal
      Then signing has <hold>
      And the check adds <records> hold record to the journal
      And the signing marker records position 3 for the first channel

      Examples: An existing journal file
        | reader                      | journal                            | hold                        | records |
        | daemon                      | the saved journal in the same file | a hold for an older journal | a       |
        | offline migration authority | the saved journal in the same file | no hold                     | no      |
        | offline migration authority | the unchanged journal              | no hold                     | no      |

      @unix
      Examples: A change to the journal's file identity
        | reader                      | journal                              | hold                    | records |
        | daemon                      | a new copy of the marked journal     | a hold for a moved file | a       |
        | offline migration authority | a new copy of the marked journal     | a hold for a moved file | a       |
        | daemon                      | a new copy of the saved journal      | a hold for a moved file | a       |
        | offline migration authority | a new copy of the saved journal      | a hold for a moved file | a       |
        | daemon                      | the marked inode on a changed device | no hold                 | no      |
        | offline migration authority | the marked inode on a changed device | no hold                 | no      |

  Rule: A journaled hold survives reopening the same file

    @unix
    Scenario: Reopening a relocated journal retains the original hold without recording a second one
      Given the journal holds position 2 in the first channel
      And the daemon records its current signing marker
      And the journal on disk is a new copy of the marked journal
      When the offline migration authority checks the journal
      Then signing has a hold for a moved file
      And the check adds a hold record to the journal
      And the marker identifies the current journal file
      When the daemon checks the journal again
      Then signing has a hold for a moved file
      And the check adds no hold record to the journal
      And the signing marker records position 2 for the first channel
      When the daemon sends a message in the first channel
      Then the message is refused because signing is held

  Rule: Releasing a hold lowers the marked positions for the affected channel

    Scenario: Releasing one channel leaves the other channel held
      Given the journal holds position 2 in the first channel
      And the journal holds position 0 in the second channel
      And the operator saves a copy of the journal
      And the daemon sends a message in the first channel
      And the daemon sends a message in the second channel
      And the daemon records its current signing marker
      And the journal on disk is the saved journal in the same file
      When the daemon checks the journal
      Then signing has a hold for an older journal
      And the signing hold records position 3 for the first channel
      And the check adds a hold record to the journal
      When the daemon sends a message in the first channel
      Then the message is refused because signing is held
      When the owner releases signing for the first channel
      Then the signing marker records position 2 for the first channel
      And the signing marker records position 1 for the second channel
      And signing has a hold for an older journal
      When the daemon sends a message in the first channel
      Then the message advances the journal to position 3 in the first channel
      When the daemon sends a message in the second channel
      Then the message is refused because signing is held

    Scenario: Releasing the whole hold prevents it from being placed again on restart
      Given the journal holds position 2 in the first channel
      And the operator saves a copy of the journal
      And the daemon sends a message in the first channel
      And the daemon records its current signing marker
      And the journal on disk is the saved journal in the same file
      When the daemon checks the journal
      Then signing has a hold for an older journal
      When the owner releases signing for the whole journal
      Then signing has no hold
      And the signing marker records position 2 for the first channel
      When the daemon checks the journal again
      Then signing has no hold
      And the check adds no hold record to the journal

  Rule: Recording positions keeps current channels in the marker

    Scenario: The marker follows a successful write and drops an untracked channel
      Given the journal holds position 1 in the first channel
      And the daemon records its current signing marker
      And the daemon records positions for its tracked channels
      When the daemon sends a message in the first channel
      Then the message advances the journal to position 2 in the first channel
      When the daemon records positions for its tracked channels
      Then the signing marker records position 2 for the first channel
      When the daemon records positions for no tracked channels
      Then the signing marker records no positions

  Rule: Startup refuses a marker written by a newer build

    Scenario: A newer signing marker is left unchanged
      Given the journal holds position 0 in the first channel
      And the signing marker was written by a newer build
      When the daemon checks the journal
      Then the daemon reports the newer file version and the highest supported version
      And the original file stays byte for byte unchanged

  Rule: Startup refuses a marker of version 0

    Scenario: A version 0 signing marker is refused
      Given the journal holds position 0 in the first channel
      And the signing marker has version 0
      When the daemon checks the journal
      Then the daemon reports the signing marker as malformed
      And the original file stays byte for byte unchanged
