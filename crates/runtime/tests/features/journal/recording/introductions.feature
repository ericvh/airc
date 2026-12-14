@introduction
Feature: Durable coordination of a private introduction
  Alice signs bindings only for explicitly trusted decisions on both requests.

  Background:
    Given Alice starts an introduction for Charlie then Bob expiring at 100 ms

  Scenario: Retry both decisions after restarts without changing either request
    When Alice checkpoints, compacts and restarts at 10 ms
    Then only Charlie has a pending request
    When Charlie accepts at 20 ms
    And Alice checkpoints, compacts and restarts at 30 ms
    And Charlie accepts at 40 ms
    Then only Bob has a pending request
    When Bob accepts at 50 ms
    Then both recipients verify the committed bindings
    And the journal and WAL contain neither recipient key nor the first request nonce
    When Alice checkpoints, compacts and restarts at 60 ms
    And Bob accepts at 70 ms
    Then both recipients verify the committed bindings
    And the journal and WAL contain neither recipient key nor the first request nonce

  Scenario: A decline by Charlie ends the exchange before Bob receives a request
    When Charlie declines at 5 ms
    And Alice checkpoints, compacts and restarts at 10 ms
    And Charlie accepts at 20 ms
    Then the exchange remains declined

  Scenario Outline: A late acceptance cannot reopen an exchange closed by <event>
    Given Charlie accepts at 5 ms
    When <event>
    Then the exchange remains <status>
    When Alice checkpoints, compacts and restarts at 25 ms
    And Bob accepts at 30 ms
    Then the exchange remains <status>

    Examples:
      | event                     | status    |
      | Bob declines at 10 ms     | declined  |
      | Charlie declines at 10 ms | withdrawn |
      | Bob accepts at 100 ms     | expired   |

  Scenario: Missing first trust leaves the first request pending
    When Charlie accepts without trust at 10 ms
    Then the coordinator requires explicit trust
    When Alice checkpoints, compacts and restarts at 20 ms
    Then only Charlie has a pending request

  Scenario: Missing second trust produces no bindings
    Given Charlie accepts at 5 ms
    When Bob accepts without trust at 10 ms
    Then the coordinator requires explicit trust
    When Alice checkpoints, compacts and restarts at 20 ms
    Then only Bob has a pending request

  Scenario: A failed commit leaves the second request available for retry
    Given Charlie accepts at 5 ms
    And the journal refuses the next introduction update
    When Bob accepts at 10 ms
    Then the failed write yields no bindings
    When Alice checkpoints, compacts and restarts at 20 ms
    Then only Bob has a pending request
    When Bob accepts at 30 ms
    Then both recipients verify the committed bindings

  Scenario: Retrying the original start requires no new write
    When Alice repeats the start with the original inputs at 5 ms
    Then only Charlie has a pending request

  Scenario: A hold prevents commitment and still allows withdrawal
    Given Charlie accepts at 5 ms
    When the journal places Alice on a signing hold
    And Bob accepts at 7 ms
    Then the hold prevents issuing bindings
    When Charlie declines at 8 ms
    Then the exchange remains withdrawn

  Scenario: The original exchange key is specific to both participants and the deadline
    Then a changed recipient or deadline cannot reuse the exchange key
    And another exchange cannot resume a copied row

  Scenario: A concurrent decision cannot undo a withdrawal
    Given Charlie accepts at 10 ms
    When Charlie's withdrawal wins while Bob's approval is being saved
    Then the exchange remains withdrawn
    When Alice checkpoints, compacts and restarts at 40 ms
    Then the exchange remains withdrawn

  Scenario: Expiry preserves committed status without reissuing the bindings after clock reversal
    Given Charlie accepts at 10 ms
    When Bob accepts at 20 ms
    Then both recipients verify the committed bindings
    When Alice resumes the introduction at 100 ms
    Then the exchange remains committed with delivery closed
    When Alice checkpoints, compacts and restarts at 50 ms
    Then the exchange remains committed with delivery closed

  Scenario: A restart loses both local handles in a shared journal
    Given the same journal holds Charlie's request behind a page of unrelated rows
    When both participants lose their handles and reopen the journal
    Then Charlie can find only the request and Alice only the exchange
    And neither saved handle can recreate a missing row

  Scenario: A signing hold cannot hide expiry across a clock reversal
    Given Charlie accepts at 10 ms
    When Bob accepts at 20 ms
    Then both recipients verify the committed bindings
    When the journal places Alice on a signing hold
    And Alice resumes the introduction at 99 ms
    Then the hold prevents issuing bindings
    When Alice resumes the introduction at 100 ms
    Then the exchange remains committed with delivery closed
    When Alice releases the signing hold
    And Alice checkpoints, compacts and restarts at 50 ms
    Then the exchange remains committed with delivery closed

  Scenario Outline: A signing hold cannot postpone expiry of the second request
    Given Charlie accepts at 5 ms
    When the journal places Alice on a signing hold
    And <retry> at 100 ms
    Then the exchange remains expired
    When Alice checkpoints, compacts and restarts at 50 ms
    Then the exchange remains expired

    Examples:
      | retry                                            |
      | Bob accepts                                      |
      | Alice repeats the start with the original inputs |
      | Alice resumes the introduction                   |

  Scenario: A repeated approval at the deadline closes delivery during a hold
    Given Charlie accepts at 5 ms
    And Bob accepts at 6 ms
    When the journal places Alice on a signing hold
    And Bob accepts at 100 ms
    Then the exchange remains committed with delivery closed
    When Alice checkpoints, compacts and restarts at 50 ms
    Then the exchange remains committed with delivery closed

  Scenario Outline: Either recipient can stop further delivery without asking for a receipt
    Given Charlie accepts at 5 ms
    And Bob accepts at 6 ms
    When <recipient> declines at 7 ms
    Then the exchange remains committed with delivery closed
    When Alice checkpoints, compacts and restarts at 8 ms
    And Bob accepts at 9 ms
    Then the exchange remains committed with delivery closed

    Examples:
      | recipient |
      | Charlie   |
      | Bob       |
