@program_replacement
Feature: Checking a replacement daemon executable

  The daemon follows its executable path. A replacement becomes eligible
  for validation after two successive checks find the same file. The
  version and journal checks decide whether the replacement is usable.

  Rule: Validation waits for a stable replacement

    Scenario: The running executable needs no validation
      Given the daemon starts with its executable present
      When the daemon checks these files in order
        | file    | bytes | validation |
        | running | 100   |            |
        | running | 100   |            |
        | running | 100   |            |
      Then the program checks report these outcomes in order
        | outcome   |
        | unchanged |
        | unchanged |
        | unchanged |

    Scenario: A replacement is left alone while its size keeps changing
      Given the daemon starts with its executable present
      When the daemon checks these files in order
        | file   | bytes | validation |
        | update | 10    |            |
        | update | 50    |            |
        | update | 90    |            |
        | update | 90    | accepts    |
        | update | 90    |            |
      Then the program checks report these outcomes in order
        | outcome   |
        | candidate |
        | candidate |
        | candidate |
        | validate  |
        | unchanged |

    Scenario: An unchanged rejected file is skipped until another replacement appears
      Given the daemon starts with its executable present
      When the daemon checks these files in order
        | file     | bytes | validation |
        | rejected | 100   |            |
        | rejected | 100   | refuses    |
        | rejected | 100   |            |
        | rejected | 100   |            |
        | rejected | 100   |            |
        | fixed    | 100   |            |
        | fixed    | 100   | accepts    |
      Then the program checks report these outcomes in order
        | outcome   |
        | candidate |
        | validate  |
        | unchanged |
        | unchanged |
        | unchanged |
        | candidate |
        | validate  |

  Rule: A missing executable interrupts candidate validation

    Scenario: The first missing-file check reports the gap and clears the candidate
      Given the daemon starts with its executable present
      When the daemon checks these files in order
        | file    | bytes | validation |
        | update  | 100   |            |
        | missing |       |            |
        | missing |       |            |
        | missing |       |            |
        | missing |       |            |
        | update  | 100   |            |
        | missing |       |            |
        | running | 100   |            |
      Then the program checks report these outcomes in order
        | outcome   |
        | candidate |
        | missing   |
        | unchanged |
        | unchanged |
        | unchanged |
        | candidate |
        | missing   |
        | unchanged |

    Scenario: An executable appears after a start with no file
      Given the daemon starts with its executable missing
      When the daemon checks these files in order
        | file    | bytes | validation |
        | missing |       |            |
        | update  | 100   |            |
        | update  | 100   | accepts    |
      Then the program checks report these outcomes in order
        | outcome   |
        | missing   |
        | candidate |
        | validate  |

  Rule: Restoring the running executable clears a restart notice

    Scenario: A previously accepted replacement must qualify again after a revert
      Given the daemon starts with its executable present
      When the daemon checks these files in order
        | file    | bytes | validation |
        | update  | 100   |            |
        | update  | 100   | accepts    |
        | running | 100   |            |
        | running | 100   |            |
        | update  | 100   |            |
      Then the program checks report these outcomes in order
        | outcome   |
        | candidate |
        | validate  |
        | reverted  |
        | unchanged |
        | candidate |

  Rule: The check follows links and compares the target's modification time

    @unix
    Scenario: A modification time change at the link target starts a candidate
      Given the executable path is a symbolic link to the running file
      When only the executable target's modification time changes
      Then the program checks report these outcomes in order
        | outcome   |
        | unchanged |
        | candidate |

  Rule: The replacement must report an AiRC version at least as recent as the running version

    Scenario Outline: <case>
      Given the running version is "<running>"
      When the replacement prints this output for --version
        """
        <stdout>
        """
      Then the check <outcome>

      Examples:
        | case                                | running                   | stdout                   | outcome                       |
        | A later version includes its build  | 0.1.0+gfedcba987654.dirty | airc 0.2.0+g0123456789ab | accepts "0.2.0+g0123456789ab" |
        | A rebuild of the same release       | 0.1.0+gfedcba987654       | airc 0.1.0               | accepts "0.1.0"               |
        | An earlier release                  | 0.2.0                     | airc 0.1.0               | refuses "is earlier"          |
        | A prerelease of the running release | 1.0.0                     | airc 1.0.0-rc.1          | refuses "is earlier"          |
        | The version is missing              | 0.1.0                     | airc                     | refuses "not a version"       |
        | Another program reports a version   | 0.1.0                     | other 0.3.0              | refuses "not a version"       |
        | AiRC prints an invalid version      | 0.1.0                     | airc next                | refuses "not a version"       |

  Rule: The replacement must report that it can read the journal

    Scenario Outline: <case>
      When the replacement prints this output for daemon check
        """
        <stdout>
        """
      Then the check <outcome>

      Examples:
        | case                   | stdout                                                                                                  | outcome                               |
        | Current journal        | {"ok":true,"result":{"journal_version":3,"reads_version":3,"upgrade":false,"backup":null}}              | accepts the journal                   |
        | Upgradable journal     | {"ok":true,"result":{"journal_version":2,"reads_version":3,"upgrade":true,"backup":"journal.db.v2"}}    | accepts the journal                   |
        | Fresh state directory  | {"ok":true,"result":{"journal_version":null,"reads_version":3,"upgrade":false,"backup":null}}           | accepts the journal                   |
        | Check fails            | {"ok":false,"error":{"code":"state_directory","message":"journal.db: newer version","retryable":false}} | refuses "state_directory"             |
        | Newer journal          | {"ok":true,"result":{"journal_version":4,"reads_version":3}}                                            | refuses "version 3 cannot read"       |
        | Reader version missing | {"ok":true,"result":{}}                                                                                 | refuses "no journal version it reads" |
        | Plain text output      | Local file formats checked                                                                              | refuses "printed no JSON result"      |
        | Empty output           |                                                                                                         | refuses "printed no JSON result"      |

    @unix
    Scenario: Successful output cannot override a failed compatibility process
      Given a replacement whose compatibility check prints success and exits with status 5
      When the daemon validates the replacement
      Then validation reports that the compatibility check exited with status 5

  Rule: A check that times out is refused and its journal rehearsal is removed

    @unix
    Scenario: The compatibility check creates a rehearsal and exceeds its limit
      Given a replacement that waits during its compatibility check after opening a journal rehearsal
      When the daemon validates the replacement with a short compatibility limit
      Then validation reports that the compatibility check timed out
      And the compatibility process has exited
      And the rehearsal copy has been removed

    @unix
    Scenario: The version check times out before the compatibility check can run
      Given a replacement that waits during its version check
      When the daemon validates the replacement with a short version limit
      Then validation reports that the version check timed out
      And the compatibility check never started

  Rule: A replacement must still be at the executable path when validation ends

    @unix
    Scenario Outline: A second executable replaces the first during its <check>
      Given the daemon follows its original executable
      When a replacement puts another executable in its place during its <check>
      Then no restart notice has been published
      When the new executable completes its version check
      Then the daemon reports a restart for version "98.0.0"
      When the operator restores the original executable
      Then the restart notice clears

      Examples:
        | check               |
        | version check       |
        | compatibility check |
