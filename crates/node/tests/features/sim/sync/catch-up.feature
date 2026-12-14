Feature: Catch-up after a long absence

  When a replica lacks more entries than one sync response carries, the
  response sends the membership and key operations it lacks, then the newest
  missing entries, then the oldest. A short connection reaches the recent
  conversation, and each later response still advances older history.

  @catch_up_recent_first
  Scenario: One response brings a returning reader the latest and the oldest missed messages
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role   |
      | Ben         | reader |
      | Cara        | writer |
    And the replicas synchronize
    When Ben goes offline
    And Alice sends these messages:
      | Message       |
      | Oldest missed |
    And Alice sends more messages than one sync response carries
    And Alice revokes the access of Cara
    And Alice sends these messages:
      | Message |
      | Latest  |
    And Cara goes offline
    And Ben comes online
    And Ben receives one sync response from Alice
    Then the history Ben reads includes these messages:
      | Message       |
      | Oldest missed |
      | Latest        |

    When the replicas synchronize
    Then the replicas for Ben and Alice have the same valid entries
    And the replicas for Ben and Alice have the same tips
