@negation
Feature: Negation
  A feature's tag selects its scenarios.

  Scenario: Adding a negative amount
    Given the count is 2
    When -5 is added
    Then the count is -3
