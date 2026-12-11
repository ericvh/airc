@profile_status_current
Feature: Deciding whether a status is current

  A status with neither text nor emoji clears the earlier status. A
  status with an expiry is current until the reader's clock reaches it.

  Rule: Status must be nonempty and its expiry must be in the future

    Scenario Outline: <case>
      Given a status with text "<text>", emoji "<emoji>", and expiry <expiry>
      When the reader checks it at Unix millisecond 10
      Then the status is <current>

      Examples:
        | case                        | text | emoji | expiry    | current     |
        | Text without an expiry      | Away |       | none      | current     |
        | A later expiry              | Away |       | 11        | current     |
        | The exact expiry boundary   | Away |       | 10        | not current |
        | A past expiry               | Away |       | 9         | not current |
        | A clear without an expiry   |      |       | none      | not current |
        | A status with only an emoji |      | 🏖️    | none      | current     |
