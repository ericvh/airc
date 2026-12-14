@state_settings_reading
Feature: Reading daemon settings

  Rule: A missing settings file gives the defaults without creating a directory

    Scenario Outline: An operator <action> missing settings
      When the operator <action> the daemon settings
      Then the daemon settings have their default values
      And the settings directory stays absent

      Examples:
        | action |
        | reads  |
        | opens  |

  Rule: The daemon reads options from a current settings document

    Scenario: The current document specifies only its version
      Given the daemon settings file contains:
        """
        version: 3
        """
      When the operator reads the daemon settings
      Then the daemon settings have their default values

    Scenario Outline: A current file sets <option> to <written>
      Given the daemon settings file contains:
        """
        version: 3
        <option>: <written>
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option   | value   |
        | <option> | <value> |

      Examples:
        | option            | written                                    | value                                      |
        | relays            | public                                     | public                                     |
        | relays            | none                                       | none                                       |
        | relays            | ["https://a.example", "https://b.example"]  | ["https://a.example", "https://b.example"]  |
        | direct            | false                                      | false                                      |
        | share_known_peers | true                                       | true                                       |
        | discover_lan      | true                                       | true                                       |
        | dns_discovery     | zone.example                               | zone.example                               |
        | advertise_name    | true                                       | true                                       |

    Scenario: An existing file combines network options
      Given the daemon settings file contains:
        """
        # use only local paths
        version: 3
        relays: none
        share_known_peers: true
        discover_lan: true
        dns_discovery: zone.example
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option            | value        |
        | relays            | none         |
        | share_known_peers | true         |
        | discover_lan      | true         |
        | dns_discovery     | zone.example |

    Scenario: A relay-only file lists two relays on separate lines
      Given the daemon settings file contains:
        """
        version: 3
        relays:
          - https://a.example
          - https://b.example
        direct: false
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option | value                                     |
        | relays | ["https://a.example","https://b.example"] |
        | direct | false                                     |

    Scenario: An earlier build saved an unusual relay
      Given the daemon settings file contains:
        """
        version: 3
        relays: ["https://a.example", "relay.example:443"]
        """
      When the operator reads the daemon settings
      Then the daemon settings are:
        | option | value                                   |
        | relays | ["https://a.example","relay.example:443"] |
      And the daemon reports these unusual relay addresses:
        | address           |
        | relay.example:443 |

  Rule: The daemon refuses malformed or incompatible settings

    Scenario Outline: The settings file has <problem>
      Given the daemon settings file contains:
        """
        <document>
        """
      When the operator reads the daemon settings
      Then the settings refusal <match> "<reason>"

      Examples:
        | problem                       | document                                                | match       | reason                                                      |
        | no content                    |                                                         | is          | 'version: 3' is missing                                     |
        | no version                    | relays: none                                            | is          | 'version: 3' is missing                                     |
        | an unsupported old version    | version: 0                                              | is          | version 0 is not supported; this build reads versions 1 to 3 |
        | an unknown key                | version: 3\nrelay: none                                  | contains    | unknown field `relay`                                   |
        | an unknown relay mode         | version: 3\nrelays: private                              | contains    | public, none, or a list                                     |
        | a non-Boolean direct option   | version: 3\ndirect: 3                                    | contains    | direct                                                      |
        | a non-Boolean name option     | version: 3\nadvertise_name: 1                            | contains    | advertise_name                                             |
        | a version 2 key in version 1  | version: 1\nadvertise_name: true                         | contains    | advertise_name requires version 2                          |
        | a retry ceiling below 2 s     | version: 3\npeer_retry_max_secs: 1                       | contains    | peer_retry_max_secs must be at least 2                      |
        | a version 3 key in version 2  | version: 2\npeer_retry_max_secs: 30                      | contains    | peer_retry_max_secs requires version 3                      |
        | invalid YAML                  | version: [                                              | contains    | line                                                        |
        | an empty relay list           | version: 3\nrelays: []                                   | starts with | relays is an empty list                                    |
        | no routes to peers            | version: 3\nrelays: none\ndirect: false                   | starts with | no relay                                                    |
        | LAN discovery without IP paths | version: 3\ndiscover_lan: true\ndirect: false              | starts with | local-network                                               |
