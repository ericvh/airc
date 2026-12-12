@helper_key_removal
Feature: Removing stored helper keys

  The daemon drops a removed helper's keys from its live store. When the
  atomic file replacement fails, the store retries the pending removal
  once the file can be replaced.

  Rule: A failed replacement leaves a pending removal

    Scenario: Retrying a failed key removal preserves the other helper
      Given the key store holds the keys for Robin and Casey
      When a directory blocks replacement of the helper key file
      And the daemon removes Robin's keys
      Then the key store reports a file replacement failure
      And the live key store holds only the keys for Casey
      When the original helper key file is restored
      Then a reopened key store holds only the keys for Robin and Casey
      When the live key store retries its pending removals
      Then the key store reports success
      And a reopened key store holds only the keys for Casey
