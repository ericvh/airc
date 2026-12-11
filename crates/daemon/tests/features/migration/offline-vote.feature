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
      When the operator offers the policy with a different expected digest
      Then the authority refuses to pin the policy because the digest differs
      When the authority tries to endorse the original proposal
      Then the authority refuses the vote because the policy is not pinned

  Rule: The first vote survives reopening or compacting the journal

    Scenario: Retrying a vote returns the same signature through replay and compaction
      Given the operator opens the offline authority
      And the operator pins the authenticated policy
      And the operator pins the authenticated policy
      When the authority tries to endorse the original proposal
      Then the authority signs its first vote
      When the operator reopens the offline authority
      And the authority tries to endorse the competing proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the original proposal
      Then the authority returns the same vote
      When the operator closes the offline authority
      Then the journal tail holds only the policy pin and first vote lock
      When the operator checkpoints and compacts the journal
      Then the journal has a checkpoint and an empty tail
      And compaction truncates the write-ahead log
      When the operator opens the offline authority
      And the authority tries to endorse the competing proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the original proposal
      Then the authority returns the same vote

    Scenario: A competing proposal can be the first choice
      Given the operator opens the offline authority
      And the operator pins the authenticated policy
      When the authority tries to endorse the competing proposal
      Then the authority signs its first vote
      When the operator reopens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because it already chose a proposal
      When the authority tries to endorse the competing proposal
      Then the authority returns the same vote

  Rule: A moved journal holds new votes

    Scenario: Reopening the original journal leaves a first vote available
      Given the operator opens the offline authority
      And the operator pins the authenticated policy
      When the operator reopens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority signs its first vote

    @unix
    Scenario: The hold stays after reopening the copied journal
      Given the operator opens the offline authority
      And the operator pins the authenticated policy
      When the operator closes the offline authority
      And the operator replaces the journal with a copy
      And the operator opens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because signing is held
      When the operator reopens the offline authority
      And the authority tries to endorse the original proposal
      Then the authority refuses the vote because signing is held

  Rule: The authority can retry an abandonment and casts no further votes for its proposals

    Scenario: A committed abandonment is kept through compaction
      Given the operator opens the offline authority
      When the authority tries to abandon both proposals
      Then the authority refuses the abandonment because the policy is not pinned
      When the operator pins the authenticated policy
      And the authority tries to endorse the original proposal
      Then the authority signs its first vote
      When the authority tries to abandon both proposals
      Then the authority signs the abandonment of both proposals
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
      Then the authority returns the same abandonment and signature
      When the operator closes the offline authority
      Then the journal has a checkpoint and an empty tail
