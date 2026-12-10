Feature: Access to channel history

  A grant can give a member access to the full channel history or only to messages from the grant onward.
  A later grant of full history can give the member access to earlier messages.
  A helper can read messages from the time of admission.
  An operator cannot give its helper full history or the operator role.

  @history_access
  Scenario: Ben can read earlier messages after Alice grants full history
    Given Alice creates a channel
    And Alice sends "Earlier message"
    And Ben joins as a writer with access to new messages
    When Alice sends "New message"
    And the replicas synchronize
    Then Ben reads these messages: "New message"

    When Alice gives Ben access to the full history
    And the replicas synchronize
    Then Ben reads these messages:
      | Message         |
      | Earlier message |
      | New message     |

  @helper_history
  Scenario: A helper can read messages from the time of its admission
    Given Alice creates a channel
    And Ben joins as a writer
    And Alice sends "before"
    And the replicas synchronize
    And Ben adds Kit as a helper
    And the replicas synchronize
    Then the replicas for Alice and Ben show Kit as a helper of Ben
    When Kit sends "from the helper"
    And the replicas synchronize
    And Alice sends "after"
    And the replicas synchronize
    Then Alice reads these messages in order:
      | Message         |
      | before          |
      | from the helper |
      | after           |
    And Kit reads these messages in order:
      | Message         |
      | from the helper |
      | after           |

  @helper_grant
  Scenario: An operator cannot give its helper the operator role or full history
    Given Alice creates a channel
    And Ben joins as an operator
    And Alice sends "existing history"
    And the replicas synchronize
    And Ben adds Kit as a helper
    When Ben tries to give helper Kit the operator role
    Then the node rejects the grant because of the role and stores no entry
    When Ben tries to give helper Kit full history
    Then the node rejects the grant because of the role and stores no entry
    And Kit reads no messages

  @shared_node_history
  Scenario: Two identities on the same node can read different histories
    Given Alice creates a channel
    And Alice sends "Earlier message"
    And Alice adds Kit as a helper
    When Alice sends "New message"
    Then Alice reads these messages:
      | Message         |
      | Earlier message |
      | New message     |
    And Kit reads these messages: "New message"

  @history_across_epochs
  Scenario: A full history grant includes messages from earlier membership periods
    Given Alice creates a channel
    And Cara joins as a writer
    And the replicas synchronize
    And Alice sends "First report"
    When Alice revokes the access of Cara
    And the replicas synchronize
    And Alice sends "Second report"
    And the replicas synchronize
    Then Alice reads these messages: "First report", "Second report"

    When Ben joins as a reader
    And the replicas synchronize
    Then Ben reads these messages: "First report", "Second report"
