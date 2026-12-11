@archive_enforcement
Feature: Keep shared history inside the selected archive

  Scenario: An excluded message stays available to its author for recovery
    Given Alice creates a channel
    And Ben joins as a writer
    And Cara joins as a reader
    And the replicas synchronize
    When Cara loses contact with the other replicas
    And Alice sends "Shared report"
    And the replicas synchronize
    Then Cara reads no messages
    Given the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Ben sends "Offline report" with the file "notes" that contains "Local notes"
    And Alice changes the text of "Shared report" to "Later edit"
    Then the node accepts the edit
    When the replicas synchronize
    Then Alice reads "Later edit" in "Shared report"
    And Alice reads "Offline report" in "Offline report"
    When Alice prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And Ben prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then Alice and Ben read these messages: "Shared report"
    And Alice cannot look up or transfer the archived group's entry "Offline report"
    And Ben cannot look up or transfer the archived group's entry "Offline report"
    And Alice cannot recover the excluded entry "Offline report"
    And Ben can recover the excluded entry "Offline report" with file contents "Local notes"
    When the network reconnects
    And the replicas synchronize
    Then Cara reads these messages: "Shared report"
    When Ben restarts from the checkpoint
    Then Ben reads these messages: "Shared report"
    And Ben can recover the excluded entry "Offline report" with file contents "Local notes"

  Scenario: Applying a later cutover keeps an earlier archive boundary in force
    Given Alice creates a channel
    And Alice sends "Within both boundaries"
    And the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Alice sends "Inside the cutover only"
    And Alice sets the cutover boundary
    And Alice prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And Alice receives the certified cutover
    Then the certified cutover is applied on Alice's replica
    And Alice reads these messages: "Within both boundaries"
    And Alice cannot look up or transfer the archived group's entry "Inside the cutover only"
    When Alice restarts from the checkpoint
    Then Alice reads these messages: "Within both boundaries"
    And Alice cannot look up or transfer the archived group's entry "Inside the cutover only"

  Scenario: A known revocation keeps a structural dependency's body out of the archive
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
    Given Alice admits Ben as a writer
    And the replicas synchronize
    When Ben sends "After readmission"
    And the replicas synchronize
    And Alice sends "After readmission confirmed"
    And Cara receives only "After readmission confirmed" from Alice
    Given the lifecycle statement archives the group as held by Cara
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Cara prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then Cara can use "Unseen" only as an archive dependency
    And Cara reads these messages: "After revocation", "After readmission", "After readmission confirmed"
    When Cara restarts from the checkpoint
    Then Cara can use "Unseen" only as an archive dependency

  Scenario: A certified cutover can be narrower than the archive
    Given Alice creates a channel
    And Alice sends "Within both boundaries"
    When Alice sets the cutover boundary
    And Alice sends "Inside the archive only"
    Given the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Alice prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then Alice reads these messages: "Within both boundaries", "Inside the archive only"
    When Alice receives the certified cutover
    Then the certified cutover is applied on Alice's replica
    And the replica for Alice selects "archive"
    And Alice reads these messages: "Within both boundaries"
    And Alice cannot look up or transfer the archived group's entry "Inside the archive only"
    When Alice restarts from the checkpoint
    Then Alice reads these messages: "Within both boundaries"
    And Alice cannot look up or transfer the archived group's entry "Inside the archive only"

  Scenario: A fork cannot substitute an entry at an approved archive position
    Given Alice creates a channel
    And Ben joins as a reader
    And Alice sends "Before the fork"
    And Alice sends "Selected branch"
    And the replicas synchronize
    And the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Ben prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then Ben reads these messages: "Before the fork", "Selected branch"
    When Ben receives a different signed entry at the position of "Selected branch" from Alice
    Then Ben can use "Selected branch" only as an archive dependency
    And Ben reads these messages: "Before the fork"
