@archive_boundary
Feature: Preview an archive of held group history

  Rule: The statement commits to the exact previewed boundary

    Scenario: New messages leave an approved boundary unchanged
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      When Alice sends "Plan"
      And the replicas synchronize
      And Ben sends "Review"
      And the replicas synchronize
      And Alice previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry  |
        | Alice  | Plan   |
        | Ben    | Review |
      When the caller accepts the complete archive preview
      And Alice sends "New plan"
      And Alice previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry    |
        | Alice  | New plan |
        | Ben    | Review   |
      When Alice checks the archive statement against the latest boundary
      Then the archive check refuses a different commitment
      When Alice checks the archive statement against its original boundary
      Then the archive check accepts the exact boundary

    Scenario: A replica can verify a boundary after filling an author gap
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      When Ben loses contact with the other replicas
      And Ben sends "One"
      And Ben sends "Two"
      And Ben previews an archive of the group
      And the caller accepts the complete archive preview
      And Alice receives only "Two" from Ben
      And Alice checks the archive statement against its original boundary
      Then the archive check needs more history
      When Alice receives only "One" from Ben
      And Alice checks the archive statement against its original boundary
      Then the archive check accepts the exact boundary

    Scenario: An entry at the same position must have the approved ID
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      When Alice loses contact with the other replicas
      And Alice sends "Plan"
      And Alice previews an archive of the group
      And the caller accepts the complete archive preview
      And Ben receives a different signed entry at the position of "Plan" from Alice
      And Ben checks the archive statement against its original boundary
      Then the archive check refuses a different branch

    Scenario: A late fork narrows a fresh preview while the approved branch stays verifiable
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And Alice sends "Start"
      And Alice sends "Plan"
      And the replicas synchronize
      When Alice previews an archive of the group
      And the caller accepts the complete archive preview
      And Ben receives a different signed entry at the position of "Plan" from Alice
      And Ben previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry |
        | Alice  | Start |
      When Ben checks the archive statement against its original boundary
      Then the archive check accepts the exact boundary

  Rule: A preview closes all included history over its dependencies

    Scenario: A gap excludes a held suffix and its replies from other authors
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And Alice sends "Plan"
      And the replicas synchronize
      When Ben loses contact with the other replicas
      And Ben sends "One"
      And Ben sends "Two"
      And Ben sends "Three"
      And Alice receives only "Two" from Ben
      And Alice receives only "Three" from Ben
      And Alice sends "Reply" as a reply to "Three"
      And Alice previews an archive of the group
      Then the archive preview excludes 3 held entries and reports these ranges:
        | Kind     | Author | First | Last |
        | Gap      | Ben    | 0     | 0    |
        | Excluded | Ben    | 1     | 2    |
        | Excluded | Alice  | 3     | 3    |
      And the archive preview has these heads:
        | Author | Entry |
        | Alice  | Plan  |
      And the partial archive preview requires explicit acceptance
      When the caller accepts the partial archive preview
      And Alice checks the archive statement against its original boundary
      Then the archive check accepts the exact boundary
      When the network reconnects
      And the replicas synchronize
      And Alice previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry |
        | Alice  | Reply |
        | Ben    | Three |

    Scenario: The held log prefixes omit a causal parent
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And Alice sends "Plan"
      And Alice sends "Detail"
      And the replicas synchronize
      When Ben sends "Reply" as a reply to "Detail"
      And the replicas synchronize
      And an archive statement commits to these heads:
        | Author | Entry |
        | Alice  | Plan  |
        | Ben    | Reply |
      And Alice checks the archive statement against its original boundary
      Then the archive check refuses a cut with a dependency outside it

    Scenario: Retained structural records preserve the archive boundary
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And Alice sends "Plan"
      And the replicas synchronize at 60 seconds after setup
      And Cara joins as a reader
      And the replicas synchronize
      And Ben sends "Review"
      And the replicas synchronize
      When Alice previews an archive of the group
      And the caller accepts the complete archive preview
      Given Alice keeps history from 60 seconds after setup
      Then the replica for Alice retains "Plan" without its body
      When Alice previews an archive of the group
      Then the archive preview is complete
      When Alice checks the archive statement against the latest boundary
      Then the archive check accepts the exact boundary

    Scenario: A missing sub-channel announcement blocks its messages from the boundary
      Given Alice creates a channel
      And Ben and Cara join as writers
      And the replicas synchronize
      When Cara loses contact with the other replicas
      Given Alice creates the sub-channel "plans"
      And the replicas synchronize
      When Ben sends "Plan" in sub-channel "plans"
      And Cara replays only "Plan" from Ben without optional causal parents
      And Cara previews an archive of the group
      Then the archive preview excludes 1 held entry and reports these ranges:
        | Kind     | Author | First | Last |
        | Excluded | Ben    | 0     | 0    |
      And the archive preview reports the missing announcement "plans"
      And the partial archive preview requires explicit acceptance

    Scenario: A later entry identifies a missing encrypted control record
      Given Alice creates a channel
      And Ben joins as an admin
      And the replicas synchronize
      When Ben loses contact with the other replicas
      And Ben publishes the channel guide "Working rules"
      And Ben sends "Plan"
      And Alice receives only "Plan" from Ben without optional causal parents
      And Alice previews an archive of the group
      Then the archive preview excludes 1 held entry and reports these ranges:
        | Kind     | Author | First | Last |
        | Gap      | Ben    | 0     | 0    |
        | Excluded | Ben    | 1     | 1    |
      And the archive preview reports the missing guide "Working rules"

  Rule: The preview includes valid entries and the structural records they need

    Scenario: A voided tail is excluded unless a later valid entry needs its position
      Given Alice creates a channel
      And Ben and Cara join as writers
      And the replicas synchronize
      When Alice loses contact with the other replicas
      And Ben sends "Unseen"
      And the replicas synchronize
      Then the replica for Cara holds the header and body of "Unseen"
      When Alice revokes the access of Ben
      And Alice sends "After revocation"
      And the network reconnects
      And the replicas synchronize
      And Cara previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry            |
        | Alice  | After revocation |
      Given Alice admits Ben as a writer
      And the replicas synchronize
      When Ben sends "After readmission"
      And the replicas synchronize
      And Alice sends "After readmission confirmed"
      And Cara receives only "After readmission confirmed" from Alice
      And Cara previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry                       |
        | Alice  | After readmission confirmed |
        | Ben    | After readmission           |

    Scenario: A fresh preview stays within an applied cutover
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      And Alice sends "Plan"
      And the replicas synchronize
      And Ben sends "Before cutover"
      And the replicas synchronize
      When Alice sets the cutover boundary
      And Ben sends "After boundary"
      And the replicas synchronize
      And Alice previews an archive of the group
      And the caller accepts the complete archive preview
      And Alice applies the cutover on all replicas
      And Alice previews an archive of the group
      Then the archive preview is complete
      And the archive preview has these heads:
        | Author | Entry          |
        | Alice  | Plan           |
        | Ben    | Before cutover |
      When Alice checks the archive statement against its original boundary
      Then the archive check accepts the exact boundary

  Rule: Only a known group has an archive preview

    Scenario: A replica awaiting the group genesis cannot preview
      Given Alice creates a channel
      When Ben follows the channel without a grant
      And Ben previews an archive of the group
      Then archive preview needs the genesis

    Scenario: A replica cannot preview a direct channel archive
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      When Alice sends "Direct" directly to Ben
      And Alice previews an archive of the direct channel
      Then archive preview requires a group
