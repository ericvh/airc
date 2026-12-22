@peer_address
Feature: Peer address tokens

  A peer address tells how to connect to an endpoint. It holds the
  endpoint key, the relay URLs, and the socket addresses of the endpoint.
  A client writes a peer address as a token. A reader parses that token.
  The token is the prefix `peer:` followed by the lowercase hexadecimal
  canonical encoding of the peer address.

  Rule: A peer address token keeps its encoding and parses back

    The caller writes the peer address. The reader parses the token and
    gives the same peer address. The relay URLs and the socket addresses
    keep their order. Each of the two lists can be empty.

    Scenario Outline: A peer address with relay URLs "<relays>" and socket addresses "<sockets>" parses back
      Given a peer address with relay URLs "<relays>" and socket addresses "<sockets>"
      When the caller writes the peer address
      Then the peer address token is "<token>"
      And the reader parses "<token>" as that peer address

      Examples:
        | relays | sockets | token |
        | https://relay.example/ | 127.0.0.1:4433, [::1]:4433 | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a34343333 |
        | https://relay.example/ |  | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f00 |
        |  | 127.0.0.1:4433, [::1]:4433 | peer:20070707070707070707070707070707070707070707070707070707070707070700020e3132372e302e302e313a343433330a5b3a3a315d3a34343333 |
        |  |  | peer:2007070707070707070707070707070707070707070707070707070707070707070000 |

  Rule: The reader refuses a token that is not the canonical encoding of a peer address

    One peer address has one token. A socket address is an IP address and
    a port.

    Scenario Outline: The reader refuses a peer address token that <defect>
      When the reader parses the peer address token "<token>"
      Then the reader refuses the peer address

      Examples:
        | defect | token |
        | has the prefix of a contact token | contact:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a34343333 |
        | has no prefix | 200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a34343333 |
        | has a byte after the peer address | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a3434333300 |
        | does not have the last byte | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a343433 |
        | has a length in more bytes than necessary | peer:a0000707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f020e3132372e302e302e313a343433330a5b3a3a315d3a34343333 |
        | has a host name in a socket address | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f011272656c61792e6578616d706c653a34343333 |
        | has a socket address without a port | peer:200707070707070707070707070707070707070707070707070707070707070707011668747470733a2f2f72656c61792e6578616d706c652f01093132372e302e302e31 |
