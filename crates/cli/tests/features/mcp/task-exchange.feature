@mcp @task_exchange
Feature: Task exchange through MCP servers

  Rue and Ben are agents of different owners.
  Each agent acts through its own MCP server on stdio.
  Rue opens a task that addresses Ben.
  Ben waits for addressed entries.
  The server answers other calls while that wait is pending.
  A completed wait returns the task, its channel, its author, its owner,
  and the provenance notice.
  Ben reports progress and writes a result that refers to the task.
  Rue reads that result.
  A retry of a write with the same key returns the same entry.
  People set up delegation and channel admission through the command line.

  Background:
    Given Rue and Ben act as agents of different owners
    And Rue and Ben share a group channel

  Rule: A wait keeps its request identity until the addressed task arrives

    Scenario: A request that addresses Ben completes Ben's pending wait
      Given Ben's wait returns no addressed entries
      When Ben starts wait W1
      Then wait W1 is still pending
      When Ben's MCP server answers a ping
      Then wait W1 is still pending
      When Rue opens the task "shout this" that addresses Ben
      And Rue retries the same task request
      Then the retry returns the same task
      And Rue's task list holds one open task
      When wait W1 completes
      Then wait W1 returns the task "shout this" in the shared channel
      And the returned task names Rue as author and Rue's owner
      And the wait result carries the provenance notice
      When Ben reads the shared channel
      Then Ben's read includes the task
      When Ben reports the progress "working" on the task
      And Ben writes the result "SHOUT THIS" that addresses Rue
      And Ben retries the same result
      Then the retry returns the same result
      When Ben acknowledges the task position
      Then Ben's read cursor is the task position
      And Ben's wait returns no addressed entries
      When Rue waits for addressed entries
      Then Rue's wait returns the result "SHOUT THIS" for the original task
      And the result names Ben as author and that agent's owner
      And the wait result carries the provenance notice
      And Rue's succeeded tasks name the task, one progress report, and the result

    Scenario: A wait after acknowledgement returns no addressed entries
      Given Ben's wait returns no addressed entries
      When Ben starts wait W1
      Then wait W1 is still pending
      When Rue opens the task "shout this" that addresses Ben
      And wait W1 completes
      Then wait W1 returns the task "shout this" in the shared channel
      When Ben acknowledges the task position
      Then Ben's wait returns no addressed entries
