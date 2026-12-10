Feature: Platform tags
  A scenario tagged with a platform runs only on a host of that platform.

  @unix
  Scenario: Adding on a Unix host
    Given the count is 1
    When 1 is added
    Then the count is 2

  @windows
  Scenario: Adding on a Windows host
    Given the count is 2
    When 2 is added
    Then the count is 4

  Scenario Outline: Adding on the platform of the examples
    Given the count is <start>
    When 1 is added
    Then the count is <total>

    @linux
    Examples:
      | start | total |
      | 10    | 11    |

    @macos
    Examples:
      | start | total |
      | 20    | 21    |
