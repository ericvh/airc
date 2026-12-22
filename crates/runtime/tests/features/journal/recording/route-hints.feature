@introduction @recipient @route_hints
Feature: Route hints in introduced contacts
  A recipient who consents signs relay URLs, its route hints, into the
  contact it releases (ADR 0094). Shares names the hints a recipient
  consents to share: none, or a quoted list. A request of version 2 allows
  them; the introducer issues one only when both recipients support route
  hints. Under a request of version 1, and without consent, the contact
  and its relay are those of version 1, as builds before route hints
  release them. The opposite recipient keeps the hints with the contact it
  received.

  Rule: A recipient shares route hints only with consent and under a request of version 2

    Scenario Outline: Charlie shares <charlie> with his <identity> identity and Bob shares <bob> under requests of version <version>
      Given Alice introduces Charlie then Bob in requests of version <version>
      When the recipients accept with these choices:
        | Recipient | Identity   | Shares    |
        | Charlie   | <identity> | <charlie> |
        | Bob       | primary    | <bob>     |
      And both recipients exchange their contacts
      Then these relays were released:
        | Sender  | Relay version   |
        | Charlie | <charlie relay> |
        | Bob     | <bob relay>     |
      And the recipients hold these contacts:
        | Recipient | Contact of | Route hints     |
        | Bob       | <chosen>   | <bob holds>     |
        | Charlie   | Bob        | <charlie holds> |

      Examples:
        | version | identity | charlie                                    | bob                   | charlie relay | bob relay | chosen  | bob holds                                  | charlie holds         |
        | 2       | primary  | "https://relay.example.org"                | none                  | 2             | 1         | Charlie | "https://relay.example.org"                | none                  |
        | 2       | private  | "https://relay.example.org"                | none                  | 2             | 1         | Cedar   | "https://relay.example.org"                | none                  |
        | 2       | primary  | "https://a.example.org", "http://b.example" | "https://c.example"   | 2             | 2         | Charlie | "https://a.example.org", "http://b.example" | "https://c.example"   |
        | 2       | primary  | none                                       | none                  | 1             | 1         | Charlie | none                                       | none                  |
        | 1       | primary  | "https://relay.example.org"                | "https://c.example"   | 1             | 1         | Charlie | none                                       | none                  |
        | 1       | private  | "https://relay.example.org"                | none                  | 1             | 1         | Cedar   | none                                       | none                  |

    Scenario: An agent cannot share route hints
      Given Alice introduces Charlie then Bob in requests of version 2
      And Charlie is a delegated agent
      Then Charlie cannot share route hints even with his owner's permission

    Scenario: A retried acceptance shares the route hints of the first
      Given Alice introduces Charlie then Bob in requests of version 2
      When the recipients accept with these choices:
        | Recipient | Identity | Shares                      |
        | Charlie   | primary  | "https://relay.example.org" |
        | Bob       | primary  | none                        |
      Then Charlie's retried acceptance must share "https://relay.example.org"

  Rule: The received route hints persist with the contact

    Scenario: The hints survive a restart of both recipients
      Given Alice introduces Charlie then Bob in requests of version 2
      When the recipients accept with these choices:
        | Recipient | Identity | Shares                      |
        | Charlie   | private  | none                        |
        | Bob       | primary  | "https://relay.example.org" |
      And both recipients exchange their contacts
      And both recipients restart and recover the contacts they received
      Then the recipients hold these contacts:
        | Recipient | Contact of | Route hints                 |
        | Bob       | Cedar      | none                        |
        | Charlie   | Bob        | "https://relay.example.org" |
      And Cedar's installed contact keeps the route hints "https://relay.example.org"

  Rule: Without route hints a journal holds what the previous build wrote

    Scenario Outline: Charlie shares <charlie> under requests of version 1
      Given Alice introduces Charlie then Bob in requests of version 1
      When the recipients accept with these choices:
        | Recipient | Identity | Shares    |
        | Charlie   | primary  | <charlie> |
        | Bob       | primary  | none      |
      And both recipients exchange their contacts
      Then the journals hold the rows the previous build wrote for this exchange

      Examples:
        | charlie                     |
        | none                        |
        | "https://relay.example.org" |

    Scenario: A journal of version 40 upgrades and its contacts recover
      Given the journals that the previous build wrote for this exchange at version 40
      When the recipients and Alice open their journals
      Then each journal is at the current version with its rows unchanged and a copy of version 40
      When both recipients restart and recover the contacts they received
      Then the recipients hold these contacts:
        | Recipient | Contact of | Route hints |
        | Bob       | Charlie    | none        |
        | Charlie   | Bob        | none        |
