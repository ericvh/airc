@migration @migration_certificates
Feature: Migration certificates

  The owners of a source channel vote to replace it with a successor
  channel. The migration policy lists the voters and sets the threshold. A
  replica pins the policy ID before the vote. The proposal names the source,
  its ACL frontier, its history, the successor and the successor roster. A
  certificate carries the proposal and the votes for it. Dana has a
  post-quantum voting key. The other voters have classic voting keys.

  Rule: Votes that meet the threshold certify the cutover

    Background:
      Given a pinned group policy needs 3 votes from Alice, Bob, Charlie and Dana

    Scenario: Different voters certify the same cutover
      When Dana, Charlie and Bob certify the proposal
      Then the replica accepts the certificate with the ID of the proposal
      When Alice, Bob and Dana certify the proposal
      Then the replica accepts the certificate with the ID of the proposal
      And the two certificates are different

    Scenario: One double voter cannot certify two cutovers
      When Alice, Bob and Charlie certify the proposal
      Then the replica accepts the certificate with the ID of the proposal
      When Alice and Dana certify a proposal for a different history
      Then the migration check refuses: "missing channel migration quorum"

    Scenario: A certificate counts each voter one time
      When Alice, Alice and Dana certify the proposal
      Then the migration check refuses: "duplicate or unsorted migration votes"

  Rule: A direct cutover needs the votes of both contacts

    Background:
      Given a pinned direct policy needs 2 votes from Alice and Bob

    Scenario: Both contacts certify the cutover
      When Alice and Bob certify the proposal
      Then the replica accepts the certificate with the ID of the proposal

    Scenario: One contact cannot certify the cutover
      When Alice certifies the proposal
      Then the migration check refuses: "missing channel migration quorum"

  Rule: A vote is for one proposal

    Scenario Outline: Votes do not certify a proposal with a different <part>
      Given a pinned group policy needs 3 votes from Alice, Bob, Charlie and Dana
      When a replica verifies votes of Alice, Bob and Dana for a proposal with a different <part>
      Then the migration check refuses: "invalid signature"
      And the changed proposal has a different ID

      Examples:
        | part         |
        | ACL frontier |
        | history      |
        | successor    |
        | roster       |

  Rule: The pinned policy authorizes a cutover

    Background:
      Given a pinned group policy needs 3 votes from Alice, Bob, Charlie and Dana

    Scenario Outline: A replica refuses <evidence>
      Given Alice, Bob, Charlie and Dana certify the proposal
      When a replica verifies the certificate with <evidence>
      Then the migration check refuses: "<reason>"

      Examples:
        | evidence                         | reason                             |
        | a different pinned policy ID     | untrusted channel migration policy |
        | a policy that has a different ID | channel migration policy mismatch  |

    Scenario: A voter does not vote under a policy that is not pinned
      When Alice votes for a proposal under a policy that is not pinned
      Then the migration check refuses: "untrusted channel migration policy"

  Rule: A replica can verify a cutover to a suite that it does not have

    Background:
      Given a pinned group policy needs 3 votes from Alice, Bob, Charlie and Eve
      And the proposal names a previous cutover with a post-quantum ID

    Scenario: A replica with only the classic suite verifies the certificate
      Given Alice, Bob and Charlie certify the proposal
      When a replica with only the classic suite verifies the certificate
      Then the replica accepts the certificate with the ID of the proposal

    Scenario: A voter needs the suite of the successor
      When Alice votes with only the classic suite
      Then the migration check refuses: "unknown suite 0x0002"

  Rule: A certificate has a limited size and one order of votes

    Background:
      Given a pinned group policy needs 3 votes from Alice, Bob, Charlie and Dana

    Scenario Outline: A replica does not <operation> a certificate above the size limit
      When a replica tries to <operation> a certificate above the size limit
      Then the migration check refuses: the migration certificate is too large

      Examples:
        | operation |
        | assemble  |
        | read      |
        | verify    |

    Scenario: A repeated vote does not go into a certificate file
      When a replica tries to encode a certificate that repeats a vote
      Then the migration check refuses: "duplicate or unsorted migration votes"
