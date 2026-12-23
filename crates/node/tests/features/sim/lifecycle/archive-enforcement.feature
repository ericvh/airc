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
    And Cara records received lifecycle evidence
    And the replicas synchronize
    And Cara records received lifecycle evidence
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
    Then Cara can use "Unseen" only as an archive dependency under the signed boundary
    And Cara reads these messages: "After revocation", "After readmission", "After readmission confirmed"
    When Cara restarts from the checkpoint
    Then Cara can use "Unseen" only as an archive dependency under the signed boundary

  Scenario: A signed structural position stays unreadable in either receipt order
    Given Alice creates a channel
    And Ben and Cara join as readers
    And Alice sends "Background notes"
    And Alice sends "Shared summary"
    And the replicas synchronize
    Then Ben reads these messages: "Background notes", "Shared summary"
    Given the lifecycle statement archives the group as held by Alice using heads only
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "heads only"
    Given the lifecycle statement archives the group as held by Alice keeping "Background notes" for ancestry only
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Ben prepares receipt of "heads only"
    And the prepared receipt is replayed after commit
    Then Ben reads these messages: "Background notes", "Shared summary"
    When Ben prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And Cara prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And Cara prepares receipt of "heads only"
    And the prepared receipt is replayed after commit
    Then Ben and Cara read these messages: "Shared summary"
    And Ben can use "Background notes" only as an archive dependency under the signed boundary
    And Cara can use "Background notes" only as an archive dependency under the signed boundary
    When Ben restarts from the checkpoint
    Then Ben reads these messages: "Shared summary"
    And Ben can use "Background notes" only as an archive dependency under the signed boundary

  Scenario: A structural role grant cannot authorize a shared body
    Given Alice creates a channel
    And Ben and Cara join as readers
    And the replicas synchronize
    And Alice admits Cara as a writer
    And the replicas synchronize
    When Cara sends "Writer notes"
    And Alice sends "Owner summary"
    And the replicas synchronize
    Then Ben reads these messages: "Writer notes", "Owner summary"
    Given the lifecycle statement archives the group as held by Alice keeping the writer grant to Cara for ancestry only
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Ben prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then Ben reads these messages: "Owner summary"
    And Ben can use "Writer notes" only as an archive dependency
    When Ben restarts from the checkpoint
    Then Ben reads these messages: "Owner summary"
    And Ben can use "Writer notes" only as an archive dependency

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

  @archive_pruned_body
  Scenario: A replica that pruned a body selects the archive and fetches the body on request
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    And Alice sends "Plan"
    And the replicas synchronize at 60 seconds after setup
    And Cara joins as a reader
    And the replicas synchronize
    And Ben sends "Review"
    And the replicas synchronize
    Given Ben keeps history from 60 seconds after setup
    Then the replica for Ben retains "Plan" without its body
    Given the lifecycle statement archives the group as held by Alice
    When Alice approves the lifecycle statement as the creating owner
    And the parties package the portable lifecycle proof as "archive"
    And Alice prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    And Ben prepares receipt of "archive"
    And the prepared receipt is replayed after commit
    Then the replica for Ben selects "archive"
    And Ben reads these messages: "Review"
    # Alice answers the first request with the lifecycle proof: a peer
    # offers the proof before archived backfill (ADR 0075). The second
    # request returns the body.
    When Ben requests "Plan" from Alice
    And the replicas synchronize
    And Ben requests "Plan" from Alice
    And the replicas synchronize
    Then Ben reads "Plan" from the history request
    When Ben restarts from the checkpoint
    Then the replica for Ben selects "archive"
    And Ben reads these messages: "Review"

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

  Rule: A holder counts an archive claim only for a selected archive with signed structural ranges

    Scenario: The same history gains signed ranges after both peers install a heads-only archive
      Given Alice creates a channel
      And Ben joins as a reader
      And Alice sends "Shared report"
      And the replicas synchronize
      And the lifecycle statement archives the group as held by Alice using heads only
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "heads only"
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "with ranges"

      When Alice prepares receipt of "heads only"
      And the prepared receipt is replayed after commit
      And Ben prepares receipt of "heads only"
      And the prepared receipt is replayed after commit
      Then the replica for Alice selects "heads only"
      And the replica for Ben selects "heads only"
      And Ben reads these messages: "Shared report"
      When Ben checks for an archive to report to Alice
      And the replicas synchronize
      Then Alice has no archive claim from Ben

      When Alice prepares receipt of "with ranges"
      And the prepared receipt is replayed after commit
      And Ben prepares receipt of "with ranges"
      And the prepared receipt is replayed after commit
      Then the replica for Alice selects "with ranges"
      And the replica for Ben selects "with ranges"
      And Ben reads these messages: "Shared report"
      When Ben checks for an archive to report to Alice
      And the replicas synchronize
      Then Alice has an archive claim from Ben

