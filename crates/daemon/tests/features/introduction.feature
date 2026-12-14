@introduction
Feature: An independent private identity for an introduction
  Charlie controls the choice locally. Bob receives the selected contact only.

  Background:
    Given Alice has asked Charlie about an introduction to Bob

  Scenario: Preparation grants neither consent nor access to the primary profile
    When Charlie prepares the private identity Cedar
    Then Cedar has independent protected keys and a blank profile
    And the request still needs Charlie's explicit trust
    And reopening after restart selects only Cedar

  Scenario: No daemon can start on the pending identity during preparation
    When Charlie prepares the private identity Cedar
    Then Cedar's daemon lock is held until the private choice is dropped

  Scenario Outline: Pending reservations cannot be used after unrelated activity
    When Charlie prepares the private identity Cedar
    And Cedar's pending directory acquires <change>
    Then Charlie cannot reopen Cedar for approval

    Examples:
      | change                    |
      | a held journal            |
      | the primary profile       |
      | a copied delegation       |
      | an existing contact list  |

  Scenario: Missing private state cannot silently change the identity
    When Charlie prepares the private identity Cedar
    And Cedar's directory becomes unavailable
    Then reloading the request creates no replacement identity

  @unix
  Scenario: A root too long for the daemon socket cannot reserve an identity
    When Charlie tries to prepare Cedar under a root too long for a Unix socket
    Then the private identity root stays empty

  Scenario: A blocked request cannot create an identity
    When Charlie blocks the introducer before preparing a private identity
    Then the private identity root stays empty

  Scenario: A handoff cannot overwrite a journal that appeared during delivery
    When Charlie prepares the private identity Cedar
    And both participants trust Alice for this request and exchange their chosen contacts
    Then installing the contact leaves the unrelated journal untouched

  Scenario: No journal was installed before expiry
    When Charlie prepares the private identity Cedar
    And both participants trust Alice for this request and exchange their chosen contacts
    Then expiry prevents the first installation even after clock reversal

  Scenario: The chosen contacts can start their own direct channel
    When Charlie prepares the private identity Cedar
    And both participants trust Alice for this request and exchange their chosen contacts
    And Charlie restarts without the request selector and recovers the private handoff
    And Cedar starts and stops before anyone retrieves the peer contact
    Then Bob and Cedar exchange direct messages over loopback and recover them after restart
    And neither Alice nor Charlie has the new direct channel
