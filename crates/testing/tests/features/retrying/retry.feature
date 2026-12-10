Feature: A failed scenario stays failed

  @retry
  Scenario: A retry would pass after the first failure
    Given the count is 1
    Then the step fails on its first attempt
