Feature: Count
  The runner executes outlines, rules, and tags through each entry point.

  @addition
  Scenario Outline: Adding to the count
    Given the count is <start>
    When <amount> is added
    Then the count is <total>

    Examples:
      | start | amount | total |
      | 1     | 2      | 3     |
      | -4    | 4      | 0     |

  @subtraction
  Rule: A rule's tag selects its scenarios

    Scenario: Taking from the count
      Given the count is 5
      When -2 is added
      Then the count is 3
