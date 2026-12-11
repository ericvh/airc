@state_relocation
Feature: Relocating the default state directory

  Rule: An identity moves to a vacant location with its state files

    Scenario Outline: The new location is <condition>
      Given the earlier state directory holds an identity
      And the new location is <condition>
      When the operator relocates the state directory
      Then the new location holds the identity and its saved state
      And the earlier directory is gone
      When the operator relocates the state directory
      Then the new location holds the identity and its saved state
      And the earlier directory is gone

      Examples:
        | condition |
        | absent    |
        | empty     |

  Rule: Relocation preserves any directory that needs no move

    Scenario: Another identity already uses the new location
      Given the earlier state directory holds an identity
      And the new location holds a different identity
      When the operator relocates the state directory
      Then both locations keep their own identities and saved state

    Scenario: An unrelated file occupies the new location
      Given the earlier state directory holds an identity
      And the new location contains an unrelated file
      When the operator relocates the state directory
      Then the relocation succeeds
      And the earlier location stays unchanged
      And the new location keeps the unrelated file

    Scenario Outline: The earlier location is <condition>
      Given the earlier location is <condition>
      When the operator relocates the state directory
      Then the relocation succeeds
      And the earlier location stays unchanged
      And the new location stays absent

      Examples:
        | condition |
        | absent    |
        | empty     |

    Scenario: The state directory is already at the requested location
      Given the earlier state directory holds an identity
      When the operator uses that directory as the new location
      Then the relocation succeeds
      And the earlier location stays unchanged

  Rule: Relocation leaves a running daemon at its current location

    Scenario: The daemon must stop before its directory can move
      Given the earlier state directory holds an identity
      And a daemon serves the earlier state directory
      When the operator relocates the state directory
      Then relocation is refused while the daemon is running
      And the earlier location stays unchanged
      And the new location stays absent
      When the daemon stops
      And the operator relocates the state directory
      Then the new location holds the identity and its saved state
      And the earlier directory is gone
