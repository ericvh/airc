@route_hints
Feature: Route hints of introduced contacts in the daemon
  A daemon decides which route hints a consenting participant shares, when
  an introducer may allow them, and when it dials an introduced contact
  through the hints it carried (ADR 0094). A relay list is "the public
  relays", "no relays", or "the relays" with a quoted list. Route hints are
  "none" or a quoted list.

  Rule: A consenting participant shares the relays its daemon is configured with

    Scenario Outline: A daemon on <relays> shares <hints>
      Given the daemon uses <relays>
      Then a consenting participant shares <hints>

      Examples:
        | relays                                                                        | hints                                            |
        | the public relays                                                             | none                                             |
        | no relays                                                                     | none                                             |
        | the relays "https://relay.example.org"                                        | "https://relay.example.org"                      |
        | the relays "https://a.example.org", "https://a.example.org", "http://b.example" | "https://a.example.org", "http://b.example"      |
        | the relays "HTTPS://a.example.org", "https://b.example.org"                    | "https://b.example.org"                          |
        | the relays "https://user@a.example.org", "https://b.example.org/?q"            | none                                             |

    Scenario: A daemon shares no more relays than a contact can carry
      Given the daemon uses one relay more than a contact can carry
      Then a consenting participant shares the first relays, as many as a contact can carry

  Rule: An introducer allows route hints only when both recipients advertised support

    Scenario Outline: Charlie advertises <charlie> and Bob <bob>
      Given Charlie advertises <charlie>
      And Bob advertises <bob>
      Then Alice issues requests of version <version> to Charlie and Bob

      Examples:
        | charlie                | bob                    | version |
        | capabilities 2 then 1  | capabilities 2 then 1  | 2       |
        | capabilities 1 then 2  | capabilities 2 then 1  | 2       |
        | capability 1           | capabilities 2 then 1  | 1       |
        | capabilities 2 then 1  | capability 1           | 1       |
        | capability 1           | capability 1           | 1       |
        | nothing                | capabilities 2 then 1  | 1       |

    Scenario: Support ends with the capability that stated it
      Given Charlie advertises capabilities 2 then 1
      And Bob advertises capabilities 2 then 1
      When an earlier build at Charlie's endpoint renews his route with capability 1 until his capability 2 has ended
      Then Alice issues requests of version 1 to Charlie and Bob

    Scenario: Another endpoint does not inherit the support
      Given Charlie advertises capabilities 2 then 1
      And Bob advertises capabilities 2 then 1
      When Charlie advertises capability 1 from another endpoint
      Then Alice issues requests of version 1 to Charlie and Bob

  Rule: A daemon dials an introduced contact through its hints only without another route

    Scenario Outline: A contact with hints <hints> whose endpoint claim is <claim>, with <address>
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is <claim>
      And the daemon knows <address>
      Then the daemon dials the contact through <route>

      Examples:
        | hints                                               | claim   | address                    | route                                  |
        | "https://relay.example.org"                         | current | no address for its endpoint | the relays "https://relay.example.org" |
        | "https://relay.example.org/"                        | current | no address for its endpoint | the relays "https://relay.example.org/" |
        | "https://relay.example.org", "https://other.example" | current | no address for its endpoint | the relays "https://relay.example.org" |
        | "https://other.example"                             | current | no address for its endpoint | no route                               |
        | none                                                | current | no address for its endpoint | no route                               |
        | "https://relay.example.org"                         | expired | no address for its endpoint | no route                               |
        | "https://relay.example.org"                         | current | an address for its endpoint | no route                               |

    Scenario Outline: A daemon on <relays> does not dial through hints
      Given the daemon uses <relays>
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      Then the daemon dials the contact through no route

      Examples:
        | relays            |
        | the public relays |
        | no relays         |
