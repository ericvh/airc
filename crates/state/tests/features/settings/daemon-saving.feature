@state_settings_saving
Feature: Saving daemon settings

  Rule: The daemon reads back the current settings it saved

    Scenario Outline: Saving a choice for <option>
      Given the operator sets these daemon settings:
        | option        | value        |
        | dns_discovery | zone.example |
        | <option>      | <value>      |
      When the operator saves the daemon settings
      And the operator reads the daemon settings
      Then the daemon settings are:
        | option        | value        |
        | dns_discovery | zone.example |
        | <option>      | <value>      |
      And the saved settings document contains:
        | option  | value |
        | version | 3     |

      Examples:
        | option            | value                 |
        | relays            | public                |
        | relays            | none                  |
        | relays            | ["https://a.example"] |
        | direct            | false                 |
        | discover_lan      | true                  |
        | share_known_peers | true                  |
        | peer_retry_max_secs | 15                    |

    Scenario: Custom relays are saved as a YAML list
      Given the operator sets these daemon settings:
        | option | value                 |
        | relays | ["https://a.example"] |
      When the operator saves the daemon settings
      Then the saved settings document starts with:
        """
        version: 3
        relays:
        - https://a.example
        """

  Rule: Changing the routing mode preserves the name advertisement setting

    Scenario: Direct-only settings keep name advertisement until explicitly disabled
      Given the daemon settings file contains:
        """
        version: 3
        advertise_name: true
        direct: false
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option         | value |
        | advertise_name | true  |
        | direct         | false |
      When the operator saves direct-only daemon settings
      Then the saved settings document contains:
        | option         | value |
        | relays         | none  |
        | advertise_name | true  |
        | direct         | true  |
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option         | value |
        | relays         | none  |
        | advertise_name | true  |
        | direct         | true  |
      When the operator sets these daemon settings:
        | option         | value |
        | advertise_name | false |
      When the operator saves the daemon settings
      And the operator reads the daemon settings
      Then the daemon settings are:
        | option | value |
        | relays | none  |

  Rule: Opening a current file preserves its exact bytes

    Scenario: A settings file has a comment and CRLF line endings
      Given the daemon settings file contains:
        """
        # keep this comment
        version: 3
        relays: none
        """
      And the settings file uses CRLF line endings
      When the operator opens the daemon settings
      Then the daemon settings are:
        | option | value |
        | relays | none  |
      And the original settings document is the only file in the directory
