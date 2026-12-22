@route_hints
Feature: Route hints of introduced contacts in the daemon
  A daemon decides which route hints a consenting participant shares, when
  an introducer may allow them, and when it dials and syncs with an
  introduced contact through the hints it carried (ADR 0094). A relay list
  is "the public relays", "no relays", or "the relays" with a quoted list.
  Route hints are "none" or a quoted list.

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

  Rule: A daemon dials and syncs with an introduced contact through its hints only without another route

    The handoff installs the route, and so does the startup scan after a
    restart. An installed route makes the endpoint a sync target, as a
    saved peer is, until the endpoint claim ends.

    Scenario Outline: A contact with hints <hints> whose endpoint claim is <claim>, with <address>
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is <claim>
      And the daemon knows <address>
      When the daemon receives the contact
      Then the daemon dials the contact through <route>
      And the contact is <target>

      Examples:
        | hints                                               | claim   | address                    | route                                   | target            |
        | "https://relay.example.org"                         | current | no address for its endpoint | the relays "https://relay.example.org"  | a sync target     |
        | "https://relay.example.org/"                        | current | no address for its endpoint | the relays "https://relay.example.org/" | a sync target     |
        | "https://relay.example.org", "https://other.example" | current | no address for its endpoint | the relays "https://relay.example.org"  | a sync target     |
        | "https://other.example"                             | current | no address for its endpoint | no route                                | not a sync target |
        | none                                                | current | no address for its endpoint | no route                                | not a sync target |
        | "https://relay.example.org"                         | expired | no address for its endpoint | no route                                | not a sync target |
        | "https://relay.example.org"                         | current | an address for its endpoint | no route                                | not a sync target |

    Scenario Outline: A daemon on <relays> does not dial through hints
      Given the daemon uses <relays>
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      Then the daemon dials the contact through no route
      And the contact is not a sync target

      Examples:
        | relays            |
        | the public relays |
        | no relays         |

    Scenario: A repeated handoff keeps the contact a sync target
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon receives the contact again
      Then the daemon dials the contact through no route
      And the contact is a sync target

    Scenario: The contact stops being a sync target when its endpoint claim ends
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And its endpoint claim ends
      Then the contact is not a sync target

    Scenario: The startup scan makes the contact a sync target again
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon restarts
      Then the daemon dials the contact through the relays "https://relay.example.org"
      And the contact is a sync target

    Scenario: The startup scan skips a contact whose endpoint claim has ended
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon restarts after the endpoint claim ends
      Then the daemon dials the contact through no route
      And the contact is not a sync target
