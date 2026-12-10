Feature: Undefined step
  Scenario: A step without a binding
    Given the count is 1
    When the count is doubled
    Then the count is 2
