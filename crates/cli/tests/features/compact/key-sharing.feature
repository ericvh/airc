@compact
Feature: Compact hybrid key sharing through the command line

  A compact invitation requests admission from an authenticated issuer.
  A compact contact resolves to a verified bundle of public keys.

  Background:
    Given Alice, Bob and Carol run hybrid daemons

  Rule: A compact invitation admits each recipient at most once and preserves its use count across restart.

    Scenario: A one-use invitation survives a restart after redemption
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      Then the compact invitation fits in 320 characters
      When Bob redeems the compact invitation
      Then Bob becomes a member
      When Alice restarts her hybrid daemon
      And Bob and Carol update Alice's direct route
      And Bob redeems the compact invitation again
      Then Bob remains a member
      When Carol presents the same compact invitation
      Then the issuer refuses compact redemption

    Scenario: A holder saves only the route used to authenticate admission
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And the compact invitation also names an unused local route
      And Bob redeems the compact invitation
      Then Bob becomes a member
      And Bob saves only Alice's authenticated route
      When Bob restarts his hybrid daemon
      Then Bob saves only Alice's authenticated route

    Scenario: A one-use invitation admits just one of two concurrent holders
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And Bob and Carol redeem the compact invitation concurrently
      Then exactly one holder becomes a member
      When both holders present the compact invitation again
      Then only the admitted holder can redeem it

    Scenario: Restoring a backup invalidates the saved compact invitation
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And Alice backs up the hybrid daemon
      And Bob redeems the compact invitation
      Then Bob becomes a member
      When Alice restores the backed-up hybrid daemon
      And Alice releases the signing hold
      And Bob and Carol update Alice's direct route
      And Carol presents the same compact invitation
      Then the issuer refuses compact redemption

    @compact-journal-rollback
    Scenario: A failed journal append leaves the invitation unspent
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And Alice's journal refuses the compact redemption update
      And Bob presents the same compact invitation
      Then Bob receives no successful redemption
      And the failed redemption leaves no grant record or use debit
      When Alice restarts after the failed append
      And Bob and Carol update Alice's direct route
      Then Bob becomes a member
      When Carol presents the same compact invitation
      Then the issuer refuses compact redemption

    @compact-issuer-expiry
    Scenario: The issuer enforces its original invitation expiry
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation lasting 2 seconds
      And Bob presents the compact invitation with a later advertised expiry
      Then the issuer refuses compact redemption
      When Alice issues a one-use compact invitation
      And Bob redeems the compact invitation
      Then Bob becomes a member

    Scenario: A conflicting explicit pin leaves the invitation available
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And Bob pins Carol's fingerprint for Alice's endpoint
      And Bob presents the same compact invitation
      Then Bob's daemon refuses the peer proof
      And Bob's channel list reports issuer_authentication_failed without the invitation
      When Carol redeems the compact invitation
      Then Carol becomes a member

    Scenario: A strict issuer requires the holder's peer pin
      Given Alice starts requiring peer authentication
      And Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And Bob presents the same compact invitation
      Then Bob's daemon refuses the peer proof
      When Alice pins Bob's fingerprint
      And Bob redeems the compact invitation
      Then Bob becomes a member

  Rule: A compact invitation grants only the history access its issuer chose.

    Scenario Outline: A new member reads its granted history
      Given Alice creates a hybrid group
      When Alice sends "Before admission" to the group
      And Alice issues a compact invitation with <history> history
      And Bob redeems the compact invitation
      Then Bob becomes a member
      And Alice's roster lists Bob with <history> history
      When Alice sends "After admission" to the group
      Then Bob reads <messages>

      Examples:
        | history | messages                             |
        | new     | only the message after admission     |
        | full    | both messages                        |

  Rule: A full invitation must agree with an existing fingerprint pin.

    Scenario: A full invitation conflicts with a pin until the holder changes it
      Given Alice creates a hybrid group
      When Alice issues a full invitation
      And Bob pins Carol's fingerprint for Alice's endpoint
      And Bob presents the full invitation
      Then Bob's daemon reports a peer pin conflict and leaves the channel untracked
      When Bob pins Alice's fingerprint
      And Bob redeems the full invitation
      Then Bob becomes a member

    Scenario: The replacement fingerprint wins if a restart interrupts cleanup
      Given Alice creates a hybrid group
      When Alice issues a full invitation
      And Bob pins Alice's full key
      And Bob pins Carol's fingerprint for Alice's endpoint
      And Bob restarts before the old full pin is removed
      And Bob presents the full invitation
      Then Bob's daemon reports a peer pin conflict and leaves the channel untracked
      When Bob pins Alice's full key
      And Bob restarts his hybrid daemon
      And Bob redeems the full invitation
      Then Bob becomes a member

  Rule: A join observation outlives a request and contains no invitation.

    Scenario: A queued full invitation shows expiry across a restart
      Given Alice creates a hybrid group
      When Alice issues a full invitation
      And Alice stops her hybrid daemon
      And the invitation expires in five seconds
      And Bob redeems the full invitation
      Then Bob's channel list reports contacting_issuer or issuer_unreachable without the invitation
      And Bob discards the expired full invitation
      And Bob's channel list reports expired without the invitation
      When Bob restarts his hybrid daemon
      Then Bob's channel list reports expired without the invitation

    Scenario: A compact invitation shows that its route needs approval
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And the invitation names an address outside Bob's transport policy
      And Bob presents the same compact invitation
      Then Bob's channel list reports route_approval_required without the invitation
      When Bob restarts his hybrid daemon
      Then Bob's channel list reports route_approval_required without the invitation

    Scenario: A compact invitation shows expiry across a restart
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And the invitation names an address outside Bob's transport policy
      And the invitation expires in five seconds
      And Bob presents the same compact invitation
      Then Bob's channel list reports route_approval_required without the invitation
      And Bob's channel list reports expired without the invitation
      And Bob's live compact state no longer holds the retry credential
      When Bob restarts his hybrid daemon
      Then Bob's channel list reports expired without the invitation

  Rule: Cancelling a compact join discards its local retry credential.
    A request already sent can still result in admission.

    Scenario: A cancelled invitation cannot be resumed after a restart
      Given Alice creates a hybrid group
      When Alice issues a one-use compact invitation
      And the invitation names an address outside Bob's transport policy
      And Bob presents the same compact invitation
      Then Bob can cancel the pending join
      When Bob backs up the hybrid daemon
      Then Bob's backup keeps the pending invitation in a private journal
      When Bob cancels the pending join
      Then Bob's live compact state no longer holds the retry credential
      And Bob's channel list reports invitation_required without the invitation
      When Bob restarts his hybrid daemon
      And Bob and Carol update Alice's direct route
      Then Bob cannot resume the cancelled invitation
      And cancelling the same join has no effect
      When Bob redeems the compact invitation again
      Then Bob becomes a member
      And cancelling the same join has no effect

  Rule: A contact lookup resolves the issuer's exact keys until withdrawn.
    The verified public keys can still be used after withdrawal.

    Scenario: A verified contact supports a grant after the token is withdrawn
      Given Alice creates a hybrid group
      When Bob issues a compact contact
      And Alice resolves the compact contact
      Then the resolved contact identifies Bob
      When Bob withdraws the compact contact
      Then Carol cannot resolve the compact contact
      When Bob stops his hybrid daemon
      And Alice grants Bob membership using the resolved contact
      Then Alice sees Bob as a member
      When Alice sends a direct message using the resolved contact
      Then Alice can read the direct message

    @compact-issuer-expiry
    Scenario: The issuer enforces its original contact expiry
      When Bob issues a compact contact lasting 2 seconds
      And Alice presents the compact contact with a later advertised expiry
      Then Alice's daemon refuses to resolve the contact
      When Bob issues a compact contact
      And Alice resolves the compact contact
      Then the resolved contact identifies Bob

    Scenario Outline: A contact fingerprint must match both public keys
      When Bob issues a compact contact
      And Alice presents the contact with a fingerprint for a different <key>
      Then Alice's daemon refuses to resolve the contact
      When Alice resolves the compact contact
      Then the resolved contact identifies Bob

      Examples:
        | key         |
        | signing key |
        | KEM key     |

    Scenario: Restoring a backup does not restore a withdrawn contact
      When Bob issues a compact contact
      And Alice resolves the compact contact
      Then the resolved contact identifies Bob
      When Bob backs up the hybrid daemon
      And Bob withdraws the compact contact
      Then Carol cannot resolve the compact contact
      When Bob restores the backed-up hybrid daemon
      And Alice and Carol update Bob's direct route
      Then Carol cannot resolve the compact contact
      When Bob issues a compact contact
      And Alice resolves the compact contact
      Then the resolved contact identifies Bob
