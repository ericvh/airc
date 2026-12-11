@owner_contact_configuration
Feature: Reading owner contact configuration

  The daemon reads the operator's owner-contacts.yaml to find the owner
  routes and their endpoint pins. Reading the file leaves its bytes in place.

  Rule: Versions 1 and 2 read an address token without a peer authentication pin

    Scenario Outline: A version <version> file carries a bare <list> address
      Given a version <version> owner contact file
      And its <list> list contains a bare address
      When the daemon reads the owner contact file
      Then it reads 1 <list> route for the configured owner
      And the route supplies no peer authentication pin
      And the owner contact file stays byte for byte unchanged

      Examples:
        | version | list  |
        | 1       | watch |
        | 1       | share |
        | 2       | watch |
        | 2       | share |

  Rule: An address mapping requires version 2

    Scenario Outline: Version 1 refuses a <list> mapping <kind>
      Given a version 1 owner contact file
      And its <list> list contains a bare address
      And its <list> list contains an address mapping <kind>
      When the daemon reads the owner contact file
      Then it refuses the file because an address mapping requires version 2
      And the owner contact file stays byte for byte unchanged

      Examples:
        | list  | kind          |
        | watch | with a pin    |
        | watch | without a pin |
        | share | with a pin    |
        | share | without a pin |

    Scenario Outline: A version 2 <list> mapping pins the named endpoint
      Given a version 2 owner contact file
      And its <list> list contains a bare address
      And its <list> list contains an address mapping with a pin
      When the daemon reads the owner contact file
      Then it reads 2 <list> routes for the configured owner
      And the daemon reads exactly the mapped endpoint's peer authentication pin
      And the owner contact file stays byte for byte unchanged

      Examples:
        | list  |
        | watch |
        | share |

    Scenario: A version 2 mapping can omit its pin
      Given a version 2 owner contact file
      And its watch list contains an address mapping without a pin
      When the daemon reads the owner contact file
      Then it reads 1 watch route for the configured owner
      And the route supplies no peer authentication pin
      And the owner contact file stays byte for byte unchanged

  Rule: A file with an invalid version or route is refused

    Scenario Outline: The daemon refuses <problem>
      Given a version 2 owner contact file
      And its watch list contains this route
        """
        <route>
        """
      When the daemon checks the owner contact file
      Then it reports a settings error containing "<reason>"
      And the owner contact file stays byte for byte unchanged

      Examples:
        | problem                  | route                                       | reason                                    |
        | an invalid address token | "not a peer token"                          | owner entry 1: invalid peer address token |
        | an invalid peer key      | {"addr":"{{address}}","peer_auth":"0003:00"} | invalid peer authentication key           |
        | an unknown mapping field | {"addr":"{{address}}","other":1}            | RouteToken                                |

    Scenario Outline: The daemon refuses <problem>
      Given owner-contacts.yaml contains
        """
        <document>
        """
      When the daemon reads the owner contact file
      Then it reports a settings error containing "<reason>"
      And the owner contact file stays byte for byte unchanged

      Examples:
        | problem                | document                   | reason          |
        | version zero           | {version: 0, owners: []}   | version 0       |
        | a missing version      | {owners: []}               | is missing      |
        | a non-integer version  | {version: "1", owners: []} | is missing      |

    Scenario: A newer file is refused before interpreting its routes
      Given a version 3 owner contact file
      And its watch list contains this route
        """
        {"addr":"{{address}}","other":1}
        """
      When the daemon reads the owner contact file
      Then it reports version 3 as newer than this build
      And the owner contact file stays byte for byte unchanged
