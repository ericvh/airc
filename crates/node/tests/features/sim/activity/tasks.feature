Feature: Task updates in Activity

  Activity shows progress and the result for a task.
  Progress after completion does not appear in Activity.

  @task_activity
  Scenario: The requester sees valid updates through completion
    Given Alice creates a channel
    And Ben joins as a writer
    And the replicas synchronize
    When Alice assigns "@Ben, check the build" to Ben
    And the replicas synchronize
    And Ben updates "@Ben, check the build" with "Build check started" at 1 second after setup
    And Ben completes "@Ben, check the build" with "Build check passed" at 2 seconds after setup
    And Ben updates "@Ben, check the build" with "Late update" at 3 seconds after setup
    And the replicas synchronize
    Then Activity for Alice shows these updates for "@Ben, check the build":
      | Message             |
      | Build check started |
      | Build check passed  |
