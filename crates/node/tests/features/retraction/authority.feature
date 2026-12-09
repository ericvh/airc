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
      Then the node gives these results for retraction requests:
        | Participant | Message       | Request | Result     |
        | Opal        | Writer report | retract | Moderation |
        | Opal        | Admin report  | retract | Rejected   |

      When the replicas synchronize
      Then the message bodies have these states:
        | Replica | Message       | Body    |
        | Alice   | Writer report | Absent  |
        | Dana    | Writer report | Absent  |
        | Alice   | Admin report  | Present |

    @disable
    Scenario: Disabling operator retraction keeps the earlier moderation in effect
      Given Ben gives Kit authority to act as an agent
      And the replicas synchronize
      And these participants send messages:
        | Participant | Message       |
        | Kit         | Agent report  |
        | Ben         | Writer report |
      And the replicas synchronize
      When Alice enables operator retraction
      And Opal asks the node to retract "Agent report"
      Then the node reports moderation

      When Alice disables operator retraction
      And Opal asks the node to retract "Writer report"
      Then the node rejects the retraction request

      When the replicas synchronize
      Then the message bodies have these states:
        | Replica | Message       | Body    |
        | Dana    | Agent report  | Absent  |
        | Dana    | Writer report | Present |

      When Ben asks the node to retract "Writer report"
      Then the node reports a self retraction
      When the replicas synchronize
      Then the replica for Dana has no message body for "Writer report"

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
      Then the node gives these results for retraction requests:
        | Participant | Message       | Request | Result          |
        | Kit         | Writer report | retract | Rejected        |
        | Ben         | Agent report  | retract | Self retraction |

      When the replicas synchronize
      Then the message bodies have these states:
        | Replica | Message       | Body    |
        | Alice   | Writer report | Present |
        | Dana    | Writer report | Present |
        | Alice   | Agent report  | Absent  |
        | Dana    | Agent report  | Absent  |

    @seat_successor
    Scenario: Kim can retract a message that Lee sent before the seat transfer
      Given Lee sends "Handover"
      And the replicas synchronize
      And Lee transfers the seat to Kim
      When Kim asks the node to retract "Handover"
      Then the node reports a self retraction
      When the replicas synchronize
      Then the message bodies have these states:
        | Replica | Message  | Body   |
        | Alice   | Handover | Absent |
        | Dana    | Handover | Absent |

  Rule: Admin moderation protects messages from other admins

    @admin_moderation
    Scenario: Alice can hide Opal's message but cannot retract Dana's message
      Given these participants send messages:
        | Participant | Message         |
        | Opal        | Operator report |
        | Dana        | Admin report    |
      And the replicas synchronize
      Then the node gives these results for retraction requests:
        | Participant | Message         | Request | Result     |
        | Alice       | Admin report    | retract | Rejected   |
        | Alice       | Operator report | hide    | Moderation |

      When the replicas synchronize
      Then the message bodies have these states:
        | Replica | Message         | Body    |
        | Alice   | Operator report | Absent  |
        | Dana    | Operator report | Absent  |
        | Alice   | Admin report    | Present |
