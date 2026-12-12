@offline_migration_vote
Feature: Offline migration voting

  The operator opens the stopped daemon's state directory to endorse a
  proposal with a pinned voting key. The offline authority keeps its
  decision in the daemon's journal.

  Rule: Only one offline writer can use a daemon state directory

    Scenario: A second authority cannot open an occupied directory
      Given the operator opens the offline authority
      When another operator tries to open the same authority
      Then opening is refused because the state directory is in use

  Rule: An offline authority votes under an authenticated policy pin

    Scenario: An unchecked policy cannot authorize a vote
      Given the operator opens the offline authority
      When the operator tries to pin the original policy with a different expected digest
      Then the authority refuses the pin because the digest differs
      When the authority tries to endorse the original proposal
      Then the authority refuses the vote because the policy is not pinned

  Rule: The offline authority keeps the first authenticated policy for a source

    Scenario: A later authenticated policy cannot replace a pinned policy
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      When the operator tries to pin a different authenticated policy for the same source
      Then the authority refuses the pin because a different policy is pinned
      And the authority holds the original policy
      When the operator closes the offline authority
      And the operator opens the offline authority
      Then the authority holds the original policy
      When the authority tries to endorse the original proposal
      Then the authority returns its first signed vote

  Rule: A committed bootstrap approval lock survives replay and compaction

    The source replica and the offline authority use the same state directory.
    The source records its approval lock before any policy is pinned.

    Scenario: Only the approved policy can be pinned after compaction
      Given the source replica has committed a bootstrap approval lock for the original policy
      When the replica reopens its journal
      Then the replica refuses the replacement because it locks the original bootstrap policy
      And the original bootstrap policy can still be approved
      When the operator checkpoints and compacts the journal
      Then the journal has a checkpoint and an empty tail
      And compaction truncates the write-ahead log
      When the operator opens the offline authority
      And the operator tries to pin a different authenticated policy for the same source
      Then the authority refuses the pin because the policy conflicts with the bootstrap lock
      When the operator tries to pin the authenticated original policy
      Then the authority holds the original policy

  Rule: The first vote survives reopening or compacting the journal

    Scenario: Retrying a vote returns the same signature through replay and compaction
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      And the operator pins the authenticated original policy
      When the authority tries to endorse the original proposal
      Then the authority returns its first signed vote
      When the operator closes the offline authority
      And the operator opens the offline authority
      And the authority tries to endorse the competing proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the original proposal
      Then the authority returns the same signed vote
      When the operator closes the offline authority
      Then the journal tail contains exactly these records in order
        | record              |
        | original policy pin |
        | first vote lock     |
      When the operator checkpoints and compacts the journal
      Then the journal has a checkpoint and an empty tail
      And compaction truncates the write-ahead log
      When the operator opens the offline authority
      And the authority tries to endorse the competing proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the original proposal
      Then the authority returns the same signed vote

    Scenario: A competing proposal can be the first choice
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      When the authority tries to endorse the competing proposal
      Then the authority returns its first signed vote
      When the operator closes the offline authority
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the competing proposal
      Then the authority returns the same signed vote

  Rule: Replacing the journal with a copy holds new votes until the owner releases the hold

    Scenario: Reopening the original journal leaves a first vote available
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      When the operator closes the offline authority
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority returns its first signed vote

    @unix
    Scenario: The hold stays after reopening the copied journal
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      When the operator closes the offline authority
      And the operator replaces the journal with a copy at the same path
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because signing is held
      When the operator closes the offline authority
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because signing is held
      When the operator closes the offline authority
      And the owner releases the whole signing hold through the daemon
      Then the daemon reports that the whole hold ended
      When the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority returns its first signed vote

    Scenario: An authority that replays a signing hold can repeat its recorded vote
      Given the operator opens the offline authority
      And the operator pins the authenticated original policy
      And the operator pins an authenticated policy for a second source
      When the authority tries to endorse the original proposal
      Then the authority returns its first signed vote
      When the operator closes the offline authority
      And a signing hold is recorded in the journal
      And the operator opens the offline authority
      And the authority tries to endorse the second source's proposal
      Then the authority refuses the vote because signing is held
      When the authority tries to endorse the competing proposal
      Then the authority refuses the vote because it would replace a vote during a signing hold
      When the authority tries to endorse the original proposal
      Then the authority returns the same signed vote
      When the operator closes the offline authority
      Then the journal tail contains exactly these vote locks in order
        | record          |
        | first vote lock |

    @unix
    Scenario: A signing hold allows policy pinning and abandonment
      Given the operator opens the offline authority
      When the operator closes the offline authority
      And the operator replaces the journal with a copy at the same path
      And the operator opens the offline authority
      And the operator tries to pin the authenticated original policy
      Then the authority holds the original policy
      When the authority tries to endorse the original proposal
      Then the authority refuses the vote because signing is held
      When the authority tries to abandon both proposals
      Then the authority returns its first signed abandonment of both proposals
      When the operator closes the offline authority
      Then the journal tail holds the abandonment of both proposals
      When the operator opens the offline authority
      And the authority tries to abandon both proposals
      Then the authority returns the same signed abandonment of both proposals

  Rule: The offline authority refuses a retired voting key

    Scenario: A recovered owner retires its former voting key
      Given the voter's enrolled owner is in the authority's configuration
      And the operator opens the offline authority
      And the operator pins the authenticated original policy
      When the authority tries to endorse the original proposal
      Then the authority returns its first signed vote
      When the operator closes the offline authority
      And the operator records the owner's recovery in the configuration
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because the voting key is retired
      When the operator closes the offline authority
      And the operator removes the owner contact configuration
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because the voting key is retired

  Rule: The authority can retry an abandonment and casts no further votes for its proposals

    Scenario: A committed abandonment is kept through compaction
      Given the operator opens the offline authority
      When the authority tries to abandon both proposals
      Then the authority refuses the abandonment because the policy is not pinned
      When the operator tries to pin the authenticated original policy
      Then the authority holds the original policy
      When the authority tries to endorse the original proposal
      Then the authority returns its first signed vote
      When the authority tries to abandon both proposals
      Then the authority returns its first signed abandonment of both proposals
      When the authority tries to endorse the original proposal
      Then the authority refuses the vote because the proposal was abandoned
      When the authority tries to endorse the competing proposal
      Then the authority refuses the vote because the proposal was abandoned
      When the operator closes the offline authority
      Then the journal tail holds the abandonment of both proposals
      When the operator checkpoints and compacts the journal
      Then the journal has a checkpoint and an empty tail
      And compaction truncates the write-ahead log
      When the operator opens the offline authority
      And the authority tries to endorse the competing proposal
      Then the authority refuses the vote because the proposal was abandoned
      When the authority tries to abandon both proposals
      Then the authority returns the same signed abandonment of both proposals
      When the operator closes the offline authority
      Then the journal has a checkpoint and an empty tail
