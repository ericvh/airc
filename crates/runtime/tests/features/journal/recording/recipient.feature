@introduction @recipient
Feature: Deciding and recovering an introduction as a recipient
  The coordinator sees signed decisions. Contacts go only to the opposite
  participant after a fresh confirmation of both decisions.

  Background:
    Given Charlie saves a private request from Alice

  Scenario: Silence survives restart and sends nothing to Alice
    When Charlie silently dismisses the request
    Then reopening or accepting the request cannot change the closed response

  Scenario: A refusal cannot be retried as an acceptance
    When Charlie declines the saved request
    Then reopening or accepting the request cannot change the closed response

  Scenario: Neither a different introducer nor a shared private endpoint is sufficient
    Then Charlie cannot approve with a different trusted key
    And Charlie cannot offer a private identity on the primary endpoint

  Scenario: A block applies to future requests from this introducer only
    When Charlie blocks Alice and restarts
    Then a new request from Alice is blocked without recording it
    And a new request from Dana can still be considered

  Scenario: A concurrent block stops contact release
    Given Charlie approves using Cedar and Alice obtains both approvals
    When Charlie blocks Alice while the sealed contact is being saved
    Then the blocked recipient cannot release a contact after restart

  Scenario: A failed write must not disclose a signed acceptance
    When Charlie's journal refuses to save the approval
    Then Charlie still has a pending request after restart

  Scenario: An agent's owner authorises only the chosen contact and exact request
    Given Charlie is a delegated agent
    Then Charlie must have the owner's permission for this request and contact
    And the agent can retry the same decision after restart without a second permission

  Scenario: A local withdrawal prevents disclosure even if a binding arrives late
    Given Charlie approves using Cedar and Alice obtains both approvals
    When Charlie withdraws locally before receiving the binding
    Then the restarted recipient refuses the late binding and can retry the withdrawal

  Scenario: A signing hold cannot prevent local withdrawal
    Given Charlie approves using Cedar and Alice obtains both approvals
    When Charlie withdraws while signing is held
    Then the restarted recipient refuses the late binding and can retry the withdrawal

  Scenario: A saved acceptance cannot release against a replayed confirmation
    Given Charlie approves using Cedar and Alice obtains both approvals
    Then an earlier confirmation does not answer a fresh challenge after restart
    And the wrong binding cannot authorise a release

  Scenario: Expiry remains closed after clock reversal
    Given Charlie approves using Cedar and Alice obtains both approvals
    When Charlie observes the exclusive deadline
    Then a fresh confirmation cannot revive expired consent after restart

  Scenario: A lost receipt survives upgrade, failed writes and expiry
    When Charlie declines the saved request
    And Alice and Charlie upgrade their pending journals from version 35
    Then each failed journal write leaves the refusal safe to retry after restart

  Scenario: A closed version 35 exchange lacks proof of the second request
    Given Alice has sent Bob the second request and awaits his decision
    When Alice upgrades a version 35 journal closed by Charlie's withdrawal and restarts
    Then Alice can prove closure to Charlie but cannot confirm Bob's request

  Scenario: An early withdrawal closes both requests without disclosing either decision
    Given Alice has sent Bob the second request and awaits his decision
    When Charlie withdraws locally before receiving the binding
    Then a hold delays the receipt and each refusal needs its own proof

  Scenario: Bob's approval wins the race with Charlie's withdrawal
    Given Alice has sent Bob the second request and awaits his decision
    When Charlie withdraws locally before receiving the binding
    Then a stale withdrawal cannot claim to have closed a committed exchange

  Scenario: A late withdrawal ends delivery while signing is held
    Given Charlie approves using Cedar and Alice obtains both approvals
    When Charlie withdraws locally before receiving the binding
    Then Alice records expiry while held and cannot resume delivery after clock reversal

  Scenario: A restored coordinator loses Charlie's withdrawal
    Given Alice has sent Bob the second request and awaits his decision
    When Charlie withdraws locally before receiving the binding
    Then restoring Alice before the withdrawal cannot make Bob release his contact

  Scenario: Alice cannot reuse Charlie's answer for a later release
    Given Charlie approves using Cedar and Alice obtains both approvals
    Then Alice refuses Charlie's earlier answer to Bob's new challenge

  Scenario: A block takes effect before Charlie returns an answer
    Given Charlie approves using Cedar and Alice obtains both approvals
    Then a signing hold or a concurrent block stops Charlie answering Alice

  Scenario: Alice observes expiry during a signing hold
    Given Charlie approves using Cedar and Alice obtains both approvals
    Then Alice cannot confirm at the deadline or after restart with an earlier clock

  Scenario: Charlie loses a withdrawal that Alice recorded after commitment
    Given Charlie approves using Cedar and Alice obtains both approvals
    Then Alice refuses delivery after Charlie restores the earlier approval
