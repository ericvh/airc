@move
Feature: Moving private keys to credential storage

  Rule: The credential must be durable before the key file changes

    Scenario Outline: Retry a refused write for <source>
      Given <source>
      And the credential store refuses writes
      When I move the keys to the credential store
      Then the failure is credential store
      And the original key file is unchanged
      And there is no upgrade backup
      And the store has 0 entries
      When the credential store accepts writes
      And I move the keys to the credential store
      Then storage is credentials
      And there is no upgrade backup
      When I move the keys to the credential store
      Then storage is credentials
      And the store has 1 entries
      When I open the keys
      Then the opened keys match the original identity
      When I delete the referenced credential
      And I open the keys
      Then the failure is credential store

      Examples:
        | source                           |
        | a classic identity in clear       |
        | a post-quantum identity in clear  |
        | a hybrid identity in clear        |
        | a legacy identity                 |

    Scenario: A conflicting backup rolls back a new credential
      Given a legacy identity
      And a different backup exists
      When I move the keys to the credential store
      Then the failure is backup conflict
      And the store has 0 entries
      And the original key file is unchanged
      And the other backup is unchanged
      When I remove the conflicting backup
      And I move the keys to the credential store
      Then only the clear backup was reported removed
      And there is no upgrade backup
      And storage is credentials
      When I open the keys
      Then the opened keys match the original identity
