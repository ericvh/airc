@state_settings_upgrade
Feature: Daemon settings versions

  Rule: Reading an older file leaves its bytes in place and opening it preserves a backup

    Scenario: Version 1 upgrades with name advertisement disabled
      Given the daemon settings file contains:
        """
        # written by an earlier build
        version: 1
        relays: none
        share_known_peers: true
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option            | value |
        | relays            | none  |
        | share_known_peers | true  |
        | advertise_name    | false |
      And the original settings document is the only file in the directory
      When the operator opens the daemon settings
      Then the daemon settings are:
        | option            | value |
        | relays            | none  |
        | share_known_peers | true  |
        | advertise_name    | false |
      And the saved settings document starts with:
        """
        version: 3
        """
      And the saved settings document contains:
        | option         | value |
        | advertise_name | false |
      And the backup for version 1 contains the original settings document
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option            | value |
        | relays            | none  |
        | share_known_peers | true  |
        | advertise_name    | false |

    Scenario: Version 2 retains name advertisement and gets the default retry ceiling
      Given the daemon settings file contains:
        """
        version: 2
        advertise_name: true
        """
      When the operator opens the daemon settings
      Then the daemon settings are:
        | option              | value |
        | advertise_name      | true  |
        | peer_retry_max_secs | 60    |
      And the saved settings document contains:
        | option              | value |
        | version             | 3     |
        | peer_retry_max_secs | 60    |
      And the backup for version 2 contains the original settings document

    Scenario: A version 1 file uses the name advertisement setting
      Given the daemon settings file contains:
        """
        version: 1
        advertise_name: true
        """
      When the operator opens the daemon settings
      Then the settings refusal contains "advertise_name requires version 2"
      And the settings document keeps its original bytes
      And there is no settings backup for version 1

  Rule: A newer file stays intact when the daemon cannot read its version

    Scenario Outline: An earlier build <action> a newer settings file
      Given the daemon settings file contains:
        """
        # a future daemon setting
        version: 4
        relay_codec: next
        """
      When the operator <action> the daemon settings
      Then the daemon refuses version 4 and reports that it supports version 3
      And the settings document keeps its original bytes

      Examples:
        | action |
        | reads  |
        | opens  |
        | saves  |
