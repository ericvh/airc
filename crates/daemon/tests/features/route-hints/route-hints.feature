@route_hints
Feature: Route hints of introduced contacts in the daemon
  A daemon decides which route hints a consenting participant shares, when
  an introducer may allow them, and when it dials an introduced contact
  through the hints it carried (ADR 0094). It syncs with every introduced
  contact while its endpoint claim is current. A relay list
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

  Rule: An introducer without a route to a recipient waits for its capabilities, up to a bound

    Alice fixes the request version when she stops waiting, and it stays
    fixed for the exchange. She waits up to ROUTE_HINT_WAIT_MS while a
    recipient is undecided: she holds no route to it, or she first observed
    its route without support less than ROUTE_HINT_WAIT_MS ago, since a
    supporting daemon's capability 2 can arrive after its capability 1. A
    route without support held that long decides version 1 at once.

    Scenario Outline: Alice starts when Charlie has advertised <charlie> and Bob <bob>
      Given Charlie advertises <charlie>
      And Bob advertises <bob>
      When Alice starts introducing Charlie and Bob
      Then Alice <outcome>

      Examples:
        | charlie               | bob                   | outcome                                         |
        | nothing               | nothing               | waits for route-hint support                    |
        | capabilities 2 then 1 | nothing               | waits for route-hint support                    |
        | nothing               | capabilities 2 then 1 | waits for route-hint support                    |
        | capability 1          | nothing               | waits for route-hint support                    |
        | nothing               | capability 1          | waits for route-hint support                    |
        | capability 1          | capabilities 2 then 1 | waits for route-hint support                    |

    Scenario: Capabilities that arrive before the wait ends allow version 2
      Given Charlie advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      And the wait for route-hint support has almost ended
      And Bob advertises capabilities 2 then 1
      Then Alice issues requests of version 2 to Charlie and Bob

    Scenario: Alice issues version 1 when the wait ends without a recipient's capabilities
      Given Charlie advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      And the wait for route-hint support ends
      Then Alice issues requests of version 1 to Charlie and Bob

    Scenario: Capability 2 that arrives after capability 1 allows version 2
      Given Bob advertises capabilities 2 then 1
      And Charlie advertises capability 1
      When Alice starts introducing Charlie and Bob
      And the wait for route-hint support has almost ended
      And Charlie advertises capability 2
      Then Alice issues requests of version 2 to Charlie and Bob

    Scenario: Alice issues version 1 when capability 2 does not follow capability 1
      Given Bob advertises capabilities 2 then 1
      And Charlie advertises capability 1
      When Alice starts introducing Charlie and Bob
      And the wait for route-hint support ends
      Then Alice issues requests of version 1 to Charlie and Bob

    Scenario Outline: Alice starts when a wait for route-hint support <held> since Charlie's capability 1
      Given Charlie advertises capability 1
      And a wait for route-hint support <held>
      And Bob advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      Then Alice <outcome>

      Examples:
        | held              | outcome                                         |
        | has passed        | issues requests of version 1 to Charlie and Bob |
        | has almost passed | waits for route-hint support for a millisecond  |

    Scenario: A renewed route without support does not restart the wait
      Given Charlie advertises capability 1
      And a wait for route-hint support has passed
      And Charlie advertises capability 1
      And Bob advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      Then Alice issues requests of version 1 to Charlie and Bob

    Scenario: A route without support from another endpoint restarts the wait
      Given Charlie advertises capability 1
      And a wait for route-hint support has passed
      And Charlie advertises capability 1 from another endpoint
      And Bob advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      Then Alice waits for route-hint support

    Scenario: Capabilities that arrive after the wait ends do not change the version
      Given Charlie advertises capabilities 2 then 1
      When Alice starts introducing Charlie and Bob
      And the wait for route-hint support ends
      And Bob advertises capabilities 2 then 1
      Then Alice issues requests of version 1 to Charlie and Bob

  Rule: A daemon dials an introduced contact through its hints only without another route

    The handoff installs the route, and so does the startup scan after a
    restart.

    Scenario Outline: A contact with hints <hints> whose endpoint claim is <claim>, with <address>
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is <claim>
      And the daemon knows <address>
      When the daemon receives the contact
      Then the daemon dials the contact through <route>

      Examples:
        | hints                                               | claim   | address                    | route                                   |
        | "https://relay.example.org"                         | current | no address for its endpoint | the relays "https://relay.example.org"  |
        | "https://relay.example.org/"                        | current | no address for its endpoint | the relays "https://relay.example.org/" |
        | "https://relay.example.org", "https://other.example" | current | no address for its endpoint | the relays "https://relay.example.org"  |
        | "https://other.example"                             | current | no address for its endpoint | no route                                |
        | none                                                | current | no address for its endpoint | no route                                |
        | "https://relay.example.org"                         | expired | no address for its endpoint | no route                                |
        | "https://relay.example.org"                         | current | an address for its endpoint | no route                                |

    Scenario Outline: A daemon on <relays> does not dial through hints
      Given the daemon uses <relays>
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      Then the daemon dials the contact through no route

      Examples:
        | relays            |
        | the public relays |
        | no relays         |

    Scenario: A repeated handoff installs no second route
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints "https://relay.example.org"
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon receives the contact again
      Then the daemon dials the contact through no route

  Rule: A daemon syncs with an introduced contact while its endpoint claim is current

    The handoff makes the endpoint a sync target, as a saved peer is, and so
    does the startup scan after a restart, with or without route hints.
    Without a hinted route the dial finds the address through discovery.

    Scenario Outline: A contact with hints <hints> on <relays> whose endpoint claim is <claim>, with <address>
      Given the daemon uses <relays>
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is <claim>
      And the daemon knows <address>
      When the daemon receives the contact
      Then the contact is <target>

      Examples:
        | relays                                 | hints                       | claim   | address                     | target            |
        | the public relays                      | none                        | current | no address for its endpoint | a sync target     |
        | no relays                              | none                        | current | no address for its endpoint | a sync target     |
        | the relays "https://relay.example.org" | none                        | current | no address for its endpoint | a sync target     |
        | the relays "https://relay.example.org" | "https://relay.example.org" | current | no address for its endpoint | a sync target     |
        | the relays "https://relay.example.org" | "https://other.example"     | current | no address for its endpoint | a sync target     |
        | the relays "https://relay.example.org" | "https://relay.example.org" | current | an address for its endpoint | a sync target     |
        | the public relays                      | "https://relay.example.org" | current | no address for its endpoint | a sync target     |
        | the public relays                      | none                        | expired | no address for its endpoint | not a sync target |
        | the relays "https://relay.example.org" | "https://relay.example.org" | expired | no address for its endpoint | not a sync target |

    Scenario Outline: A repeated handoff keeps a contact with hints <hints> a sync target
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon receives the contact again
      Then the contact is a sync target

      Examples:
        | hints                       |
        | "https://relay.example.org" |
        | none                        |

    Scenario Outline: A contact with hints <hints> stops being a sync target when its endpoint claim ends
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And its endpoint claim ends
      Then the contact is not a sync target

      Examples:
        | hints                       |
        | "https://relay.example.org" |
        | none                        |

    Scenario Outline: The startup scan makes a contact with hints <hints> a sync target again
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon restarts
      Then the daemon dials the contact through <route>
      And the contact is a sync target

      Examples:
        | hints                       | route                                  |
        | "https://relay.example.org" | the relays "https://relay.example.org" |
        | none                        | no route                               |

    Scenario Outline: The startup scan skips a contact with hints <hints> whose endpoint claim has ended
      Given the daemon uses the relays "https://relay.example.org"
      And an introduced contact carries the route hints <hints>
      And its endpoint claim is current
      And the daemon knows no address for its endpoint
      When the daemon receives the contact
      And the daemon restarts after the endpoint claim ends
      Then the daemon dials the contact through no route
      And the contact is not a sync target

      Examples:
        | hints                       |
        | "https://relay.example.org" |
        | none                        |
