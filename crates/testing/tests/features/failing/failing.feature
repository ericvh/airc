Feature: Failing step
  Scenario: A wrong expected count
    Given the count is 1
    When 1 is added
    Then the count is 3
