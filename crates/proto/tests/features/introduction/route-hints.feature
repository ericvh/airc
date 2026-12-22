@introduction
Feature: Route hints in an introduced contact (ADR 0094)

  Rule: A contact released under requests that allow route hints carries them, signed

    Scenario Outline: Bob receives Charlie's <suite> contact with its route hints
      Given Charlie and Bob explicitly trust Alice for one <suite> introduction
      And route hints are allowed in both requests
      And Charlie's route hints are "https://relay.example.org/", "http://relay.example.net:3340"
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      Then Bob opens Charlie's contact with the route hints
      And a changed route hint fails Charlie's signature

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

    Scenario Outline: Charlie's contact may carry <hints>
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      And Charlie's route hints are <hints>
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      Then Bob opens Charlie's contact with the route hints

      Examples:
        | hints                                        |
        | the most                                     |
        | one of the most bytes                        |
        | "https://relay.example.org"                  |
        | "https://relay.example.org", "https://relay.example.org/" |

    Scenario Outline: Charlie's <suite> contact may carry the most route hints of the most bytes
      Given Charlie and Bob explicitly trust Alice for one <suite> introduction
      And route hints are allowed in both requests
      And Charlie's route hints are the most of the most bytes
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      Then Bob opens Charlie's contact with the route hints

      Examples:
        | suite        |
        | post-quantum |
        | hybrid       |

    Scenario: A contact without route hints is version 1 under requests that allow them
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      Then Charlie's relay is version 1
      And Bob opens Charlie's contact with no route hints

    Scenario Outline: Charlie cannot sign the route hints <hints>
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      And Charlie's route hints are <hints>
      Then the hinted contact is refused: "<reason>"

      Examples:
        | hints                                                    | reason                                   |
        | an empty list                                            | a hinted contact names no route hint     |
        | "ftp://relay.example.org"                                | route hint is not HTTP or HTTPS          |
        | "relay.example.org"                                      | route hint is not HTTP or HTTPS          |
        | "HTTPS://relay.example.org"                              | route hint is not HTTP or HTTPS          |
        | "192.0.2.1:3340"                                         | route hint is not HTTP or HTTPS          |
        | "https://"                                               | route hint is not a plain relay address  |
        | "https:///relay"                                         | route hint is not a plain relay address  |
        | "https://user@relay.example.org"                         | route hint is not a plain relay address  |
        | "https://relay.example.org/?token=1"                     | route hint is not a plain relay address  |
        | "https://relay example.org"                              | route hint is not a plain relay address  |
        | "https://relay.example.org", "https://relay.example.org" | duplicate route hint                     |

    Scenario Outline: Charlie cannot sign route hints of <hints>
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      And Charlie's route hints are <hints>
      Then the hinted contact is refused: the <what> too large

      Examples:
        | hints                             | what            |
        | 1 more than the most              | route hints are |
        | one of 1 more than the most bytes | route hint is   |

  Rule: Route hints need requests that allow them, and both requests agree

    Scenario: Charlie cannot release route hints under requests that do not allow them
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And Charlie's route hints are "https://relay.example.org"
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      Then sealing fails with "route hints not agreed for this introduction"

    Scenario Outline: Alice cannot bind requests when route hints are allowed in <request> only
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in <request>
      When Alice verifies the two signed decisions
      Then the introduction fails with "unrelated introduction decisions"

      Examples:
        | request            |
        | the first request  |
        | the second request |

    Scenario: The second request inherits the first request's route hints
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      Then the first decision starts the second request with route hints allowed

  Rule: A relay names its version, and its version is bound to the request

    Scenario: Bob refuses a version 2 relay under requests that do not allow route hints
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      And Charlie's relay is relabelled as version 2
      Then Bob cannot open Charlie's relay: "route hints not agreed for this introduction"

    Scenario: Bob cannot open a version 2 relay relabelled as version 1
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      And Charlie's route hints are "https://relay.example.org"
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      And Charlie's relay is relabelled as version 1
      Then Bob cannot open Charlie's relay

    Scenario: Bob refuses a relay of a later version
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      When Alice verifies the two signed decisions
      And Charlie seals the contact for Bob
      And Charlie's relay is relabelled as version 3
      Then Bob cannot open Charlie's relay: "unsupported introduction relay version"

  Rule: A request or capability that allows route hints is version 2, and earlier builds refuse it

    Scenario Outline: The <statement> with route hints is version 2 of the statement
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And route hints are allowed in both requests
      And Bob advertises introductions in the classic suite with route hints
      Then the <statement> with route hints opens with route hints
      And the <statement> with route hints signed in the version 1 domain is refused
      And a build before route hints refuses the <statement> with route hints

      Examples:
        | statement     |
        | request       |
        | advertisement |

    Scenario Outline: The <statement> payload followed by the byte <byte> is refused
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And Bob advertises introductions in the classic suite without route hints
      Then the <statement> payload followed by the byte <byte> is refused

      Examples:
        | statement     | byte |
        | request       | 0    |
        | request       | 2    |
        | advertisement | 0    |
        | advertisement | 2    |

    Scenario Outline: Alice opens Bob's <suite> advertisement <support> route hints
      Given Bob advertises introductions in the <suite> suite <support> route hints
      Then Alice opens Bob's advertisement <support> route hints
      And Bob's advertisement is an introduction frame of version 1

      Examples:
        | suite        | support |
        | classic      | with    |
        | classic      | without |
        | post-quantum | with    |
        | hybrid       | with    |

  Rule: Statements without route hints keep the bytes of the build before route hints

    Scenario Outline: This build writes and opens the recorded version 1 <statement>
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And Bob advertises introductions in the classic suite without route hints
      When Alice verifies the two signed decisions
      Then this build writes and opens the recorded version 1 <statement>

      Examples:
        | statement      |
        | first request  |
        | second request |
        | contact        |
        | relay          |
        | advertisement  |
