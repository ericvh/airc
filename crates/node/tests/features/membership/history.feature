Feature: Access to channel history

  A grant can give a member access to the full channel history or only to messages from the grant onward.
  A later grant of full history can give the member access to earlier messages.
  A helper can read messages from the time of admission.
  An operator cannot give its helper full history or the operator role.

  # Review whether the example should name the withheld messages and keep entry counts in Rust.
  @history_access @manual_review
  Scenario: A member with access to new messages gains earlier history after a new grant
    Given Alice creates a channel
    And Alice sends "one"
    And Alice sends "two"
    And Ben joins as a writer with access to new messages
    And Cara joins as a writer
    When Alice sends "three"
    And the replicas synchronize
    Then Cara reads these messages in order:
      | Message |
      | one     |
      | two     |
      | three   |
    And Ben reads these messages in order: "three"
    And the replica for Ben has 2 fewer entries than the replica for Cara
    And the replicas for Ben and Alice have the same members
    When Ben sends "four"
    And the replicas synchronize
    Then Cara reads these messages in order:
      | Message |
      | one     |
      | two     |
      | three   |
      | four    |
    When Alice gives Ben the writer role with access to the full history
    And the replicas synchronize
    Then Ben reads these messages:
      | Message |
      | one     |
      | two     |
      | three   |
      | four    |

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
