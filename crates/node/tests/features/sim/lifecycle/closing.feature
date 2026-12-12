@lifecycle_closing
Feature: Close a group when its lifecycle decision is durable

  Rule: Only a committed decision stops new channel writes

    Scenario: An archive closes writes after commit and across checkpoint replay
      Given Alice creates a channel
      When Alice sets the cutover boundary
      And Alice commits a vote lock for the drafted cutover
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Alice prepares receipt of "archive"
      Then the receipt check succeeds
      When Alice tries to send "Before commit"
      Then the node accepts the send
      When the prepared receipt is replayed after commit
      And Alice tries to send "After commit"
      Then the node refuses the send because the group is archived
      When Alice restarts from the checkpoint
      Then Alice cannot perform these channel operations because the group is archived:
        | Operation              |
        | Admit a new member     |
        | Request keys           |
        | Request admission      |
        | Register a mailbox     |
        | Propose a cutover      |
        | Reserve a cutover vote |
        | Sign a cutover vote    |
      And Alice's offline authority refuses a cutover vote since the group is archived

    Scenario: A deletion closes writes across checkpoint replay
      Given Alice creates a channel
      When Alice sets the cutover boundary
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And Alice tries to send "After commit"
      Then the node refuses the send because the group is deleted
      When Alice restarts from the checkpoint
      Then Alice cannot perform these channel operations because the group is deleted:
        | Operation              |
        | Admit a new member     |
        | Request keys           |
        | Request admission      |
        | Register a mailbox     |
        | Propose a cutover      |
        | Reserve a cutover vote |
        | Sign a cutover vote    |

    Scenario: A pending archive leaves writes open until its history arrives
      Given Alice creates a channel
      And Ben joins as a writer
      And the replicas synchronize
      When Ben loses contact with the other replicas
      And Alice sends "Last shared message"
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Ben prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      Then the replica for Ben awaits history for "archive"
      When Ben tries to send "Written while awaiting history"
      Then the node accepts the send
      And Ben reads these messages: "Written while awaiting history"
      When the network reconnects
      And the replicas synchronize
      And Ben prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      And Ben tries to send "After the archive was selected"
      Then the node refuses the send because the group is archived

  Rule: An archive can accept a certified cutover and a deletion preserves an applied cutover

    Scenario: An archive accepts a cutover whose source history is held
      Given Alice creates a channel
      And Alice sends "Last shared message"
      When Alice sets the cutover boundary
      Given the lifecycle statement archives the group as held by Alice
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "archive"
      And Alice prepares receipt of "archive"
      And the prepared receipt is replayed after commit
      And Alice receives the certified cutover with a mismatched history boundary
      Then the certified cutover is refused for mismatched history on Alice's replica
      When Alice receives the certified cutover
      Then the certified cutover is applied on Alice's replica
      And the replica for Alice selects "archive"

    Scenario: A deletion refuses a cutover that has yet to apply
      Given Alice creates a channel
      When Alice sets the cutover boundary
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And Alice receives the certified cutover
      Then the certified cutover is unavailable on Alice's replica

    Scenario: An applied cutover still permits successor activation after deletion
      Given Alice creates a channel
      When Alice sets the cutover boundary
      When Alice receives the certified cutover
      Then the certified cutover is applied on Alice's replica
      Given the lifecycle statement deletes the group
      When Alice approves the lifecycle statement as the creating owner
      And the parties package the portable lifecycle proof as "deletion"
      And Alice prepares receipt of "deletion"
      And the prepared receipt is replayed after commit
      And Alice restarts from the checkpoint
      Then the certified cutover is retained on Alice's replica
      When Alice starts the successor channel
      And Alice sends "Continue here" in channel "successor"
      Then Alice reads these messages in channel "successor": "Continue here"
      And Alice cannot perform these channel operations because the group is deleted:
        | Operation                |
        | Deliver source history   |
      When Alice receives the certified cutover
      Then the certified cutover is applied on Alice's replica
      And the replica for Alice selects "deletion"
