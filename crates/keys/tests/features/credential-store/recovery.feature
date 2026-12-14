@recovery
Feature: Recovery after credential replacement
  I use key storage to open an identity with the credential in its key file.
  The identity includes the signing, KEM and endpoint keys. Version 2 has
  no peer authentication key. An upgrade adds one and rotation changes it.
  If the system cannot sync the key file directory, the operation can finish.
  If a sync attempt fails after replacement, the operation reports an error.
  In either case I can find either file on restart. I reopen each file
  without cached keys and restore only the file, leaving the store unchanged.

  Rule: Without confirmed directory sync, either file must open the same identity after upgrade

    Scenario Outline: Upgrade a version 2 <suite> identity when directory sync is <sync>
      Given a version 2 <suite> identity in credentials storage
      And directory sync is <sync>
      When I open the keys
      Then the operation <outcome>
      And the new file opens the same identity with a new peer authentication key
      When I restore the previous key file
      And I open the keys
      Then the opened keys match the original identity

      Examples:
        | suite        | sync          | outcome                   |
        | classic      | unavailable   | returns the same identity |
        | post-quantum | unavailable   | returns the same identity |
        | hybrid       | unavailable   | returns the same identity |
        | classic      | unsuccessful  | reports the I/O error     |
        | post-quantum | unsuccessful  | reports the I/O error     |
        | hybrid       | unsuccessful  | reports the I/O error     |

  Rule: Without confirmed directory sync, each file must open its own peer authentication key after rotation

    Scenario Outline: Rotate a <suite> identity when directory sync is <sync>
      Given a <suite> identity in credential storage
      And directory sync is <sync>
      When I rotate the peer authentication key
      Then the operation <outcome>
      And the new file opens the same identity with a new peer authentication key
      When I restore the previous key file
      And I open the keys
      Then the opened keys match the original identity and peer authentication key

      Examples:
        | suite        | sync          | outcome                   |
        | classic      | unavailable   | returns the same identity |
        | post-quantum | unavailable   | returns the same identity |
        | hybrid       | unavailable   | returns the same identity |
        | classic      | unsuccessful  | reports the I/O error     |
        | post-quantum | unsuccessful  | reports the I/O error     |
        | hybrid       | unsuccessful  | reports the I/O error     |
