Feature: Authority to retract a channel message

  When a replica applies a retraction, it removes the message body.
  An author, a delegation issuer, and a seat successor can make self retractions for eligible messages.
  Admins can moderate eligible messages. The channel policy controls operator moderation.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Ben         | writer   |
      | Opal        | operator |
      | Dana        | admin    |
      | Lee         | writer   |
    And the replicas synchronize

  Rule: Operator moderation requires permission from the channel policy

    @enable
    Scenario: Enabling operator retraction lets Opal retract a writer message
      Given these participants send messages:
        | Participant | Message       |
        | Ben         | Writer report |
        | Dana        | Admin report  |
      And the replicas synchronize
      When Opal asks the node to retract "Writer report"
      Then the node rejects the retraction request

      When Alice enables operator retraction
      And the replicas synchronize
      And these participants make retraction requests and get these results:
        | Participant | Message       | Request | Result     |
        | Opal        | Writer report | retract | Moderation |
        | Opal        | Admin report  | retract | Rejected   |
      And the replicas synchronize
      Then the replicas hold these parts of the messages:
        | Replica | Message       | Parts           |
        | Alice   | Writer report | Header only     |
        | Dana    | Writer report | Header only     |
        | Alice   | Admin report  | Header and body |

    @disable
    Scenario: Disabling operator retraction keeps the earlier moderation in effect
      Given Ben gives Kit authority to act as an agent
      And the replicas synchronize
      And these participants send messages:
        | Participant | Message       |
        | Kit         | Agent report  |
        | Ben         | Writer report |
      When Alice enables operator retraction
      And the replicas synchronize
      And Opal asks the node to retract "Agent report"
      Then the node reports moderation

      When Alice disables operator retraction
      And the replicas synchronize
      And Opal asks the node to retract "Writer report"
      Then the node rejects the retraction request
      And the replicas hold these parts of the messages:
        | Replica | Message       | Parts           |
        | Dana    | Agent report  | Header only     |
        | Dana    | Writer report | Header and body |

    @author_retraction
    Scenario: Ben can retract his own message after Alice disables operator moderation
      Given Ben sends "Writer report"
      When Alice enables operator retraction
      And Alice disables operator retraction
      And the replicas synchronize
      And Ben asks the node to retract "Writer report"
      Then the node reports a self retraction
      When the replicas synchronize
      Then the replica for Dana holds only the header of "Writer report"

  Rule: Delegation and seat transfer can give self retraction authority

    @delegation
    Scenario: Ben can retract a message from his agent
      Given Ben gives Kit authority to act as an agent
      And the replicas synchronize
      And these participants send messages:
        | Participant | Message       |
        | Kit         | Agent report  |
        | Ben         | Writer report |
      And the replicas synchronize
      When these participants make retraction requests and get these results:
        | Participant | Message       | Request | Result          |
        | Kit         | Writer report | retract | Rejected        |
        | Ben         | Agent report  | retract | Self retraction |
      And the replicas synchronize
      Then the replicas hold these parts of the messages:
        | Replica | Message       | Parts           |
        | Alice   | Writer report | Header and body |
        | Dana    | Writer report | Header and body |
        | Alice   | Agent report  | Header only     |
        | Dana    | Agent report  | Header only     |

    @seat_successor
    Scenario: Kim can retract a message that Lee sent before the seat transfer
      Given Lee sends "Handover"
      And Lee transfers the seat to Kim
      And the replicas synchronize
      When Kim asks the node to retract "Handover"
      Then the node reports a self retraction
      When the replicas synchronize
      Then the replicas hold these parts of the messages:
        | Replica | Message  | Parts           |
        | Alice   | Handover | Header only     |
        | Dana    | Handover | Header only     |

  Rule: Admin moderation protects messages from other admins

    @admin_moderation
    Scenario: Alice can hide Opal's message but cannot retract Dana's message
      Given these participants send messages:
        | Participant | Message         |
        | Opal        | Operator report |
        | Dana        | Admin report    |
      And the replicas synchronize
      When these participants make retraction requests and get these results:
        | Participant | Message         | Request | Result     |
        | Alice       | Admin report    | retract | Rejected   |
        | Alice       | Operator report | hide    | Moderation |
      And the replicas synchronize
      Then the replicas hold these parts of the messages:
        | Replica | Message         | Parts           |
        | Alice   | Operator report | Header only     |
        | Dana    | Operator report | Header only     |
        | Alice   | Admin report    | Header and body |
