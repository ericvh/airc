Feature: Channel history after a restart

  A node can restore readable history from its journal.
  It can continue sending in the same channel.

  @journal_history
  Scenario: A writer keeps its history and can send after a restart
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Alice sends "Earlier report"
    And Ben sends "Reply"
    And the replicas synchronize
    Then Ben reads these messages:
      | Message        |
      | Earlier report |
      | Reply          |

    When Ben restarts from the journal
    Then Ben reads these messages:
      | Message        |
      | Earlier report |
      | Reply          |

    When Ben sends "Back online"
    And the replicas synchronize
    Then Alice reads these messages:
      | Message        |
      | Earlier report |
      | Reply          |
      | Back online    |
