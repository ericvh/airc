@delegation_adoption
Feature: Adopting an agent delegation

  The agent checks delegation signers against its verified owner histories
  before changing the delegation it holds. It can adopt a delegation
  through the running daemon or while the daemon is stopped.

  Rule: A refused live adoption preserves the active delegation

    Scenario: The agent retains its active owner after a retired owner tries to replace it
      Given a former owner, an active owner, and an agent with separate identities
      And the former owner issues a delegation to the agent
      And the active owner issues a delegation to the agent
      And the agent knows the former owner's recovery from its configuration
      And the agent starts
      When the agent asks to adopt the active owner's delegation over the local socket
      Then the agent serves the active owner's delegation
      When the agent asks to adopt the former owner's delegation over the local socket
      Then adoption is refused because the signer is retired
      And the agent's active delegation file and contact stay unchanged
      When the agent stops
      And the agent starts
      Then the agent's active delegation file and contact stay unchanged
      When the agent stops

  Rule: A stopped agent checks owner evidence before adopting a delegation

    Scenario Outline: The agent refuses a retired signer using <evidence>
      Given a former owner, an active owner, and an agent with separate identities
      And the former owner issues a delegation to the agent
      And the agent knows the former owner's recovery from <evidence>
      When the agent asks to adopt the former owner's delegation while stopped
      Then adoption is refused because the signer is retired
      And the agent leaves no delegation file
      And the agent's journal data stays unchanged

      Examples:
        | evidence           |
        | its configuration  |
        | its journal tail   |
        | its checkpoint     |

  Rule: A retired signer cannot issue a new delegation using its current owner evidence

    Scenario: The former owner uses the recovery recorded in its own state
      Given a former owner, an active owner, and an agent with separate identities
      And the former owner issues a delegation to the agent
      And the former owner records the signed recovery in its configuration
      When the former owner tries to issue a new delegation to the agent
      Then issuance is refused because the signer is retired
