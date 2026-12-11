@state_relay_flags
Feature: Relay options for daemon settings

  The state settings layer folds the supplied relay options into settings.
  The command line validates its own flag combinations before applying them.

  Rule: Explicit relay flags override the settings for their options

    Scenario Outline: The caller applies <flags>
      Given the operator sets these daemon settings:
        | option | value          |
        | relays | <saved relays> |
        | direct | <saved direct> |
      When the operator applies these relay flags:
        | flag       | value        |
        | relay      | <relay>      |
        | no_relay   | <no relay>   |
        | relay_only | <relay only> |
      Then the daemon settings are:
        | option | value    |
        | relays | <relays> |
        | direct | <direct> |

      Examples:
        | flags                          | saved relays              | saved direct | relay                 | no relay | relay only | relays                    | direct |
        | no flags                       | ["https://saved.example"] | false        | []                    | false    | false      | ["https://saved.example"] | false  |
        | no relay                       | ["https://saved.example"] | false        | []                    | true     | false      | none                      | true   |
        | relay plus relay only          | ["https://saved.example"] | true         | ["https://a.example"] | false    | true       | ["https://a.example"]     | false  |
        | relay only                     | public                    | true         | []                    | false    | true       | public                    | false  |
        | a relay alone                  | ["https://saved.example"] | true         | ["https://a.example"] | false    | false      | ["https://a.example"]     | true   |
        | a relay alone on relay-only settings | ["https://saved.example"] | false        | ["https://a.example"] | false    | false      | ["https://a.example"]     | false  |
        | no relay plus relay only       | ["https://saved.example"] | true         | []                    | true     | true       | none                      | false  |

  Rule: Relay URLs use HTTP or HTTPS and include a host

    Scenario Outline: A relay URL has <form>
      Then <address> is <validity> as a relay URL

      Examples:
        | form                   | address                       | validity |
        | an HTTPS domain        | "https://relay.example"       | valid    |
        | an HTTP IPv4 host      | "http://127.0.0.1:3340/"       | valid    |
        | an uppercase scheme    | "HTTPS://relay.example"       | valid    |
        | an IPv6 host           | "http://[::1]:3340/"           | valid    |
        | user information       | "https://user@relay.example"  | valid    |
        | surrounding whitespace | " https://relay.example "     | valid    |
        | no scheme              | "relay.example"               | invalid  |
        | a different scheme     | "ftp://relay.example"         | invalid  |
        | no host                | "https://"                    | invalid  |
