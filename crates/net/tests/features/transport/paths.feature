@paths
Feature: Datagram paths

  An endpoint is a transport key and the addresses at which other endpoints
  can reach it. A datagram is bytes in transit from one endpoint to another.
  A relay forwards encrypted traffic between endpoints. An endpoint that
  uses a relay and no IP path has a relay address and no direct address.
  An endpoint that uses IP paths and no relay has a direct address and no
  relay address. The largest datagram is the size named by the transport.
  A step that waits for a datagram retries until the deadline.

  Rule: Two endpoints with no IP path exchange datagrams through a relay

    When IP paths are unused, all traffic goes through the relay. A peer
    is reachable by a recorded relay address, or by answering on the
    connection that peer opened.

    @relay_path
    Scenario: Datagrams travel through a relay when no direct path exists
      Given Alice and Ben use the relay
      And Alice has no direct address
      And Alice names the relay
      And Alice knows Ben's relay address
      When Alice sends "ping" to Ben
      Then Ben receives "ping" from Alice until the deadline
      When Ben sends "pong" to Alice
      Then Alice receives "pong" from Ben until the deadline
      And Alice is connected to Ben
      And the connection of Alice and of Ben uses X25519MLKEM768

  Rule: Two endpoints with IP paths exchange datagrams without a relay

    Delivery is unordered. Each datagram still names its sender.

    @direct_path
    Scenario: Datagrams travel directly without a relay
      Given Alice and Ben use a direct path
      And Ben has no relay address
      And Alice knows Ben's address
      When Alice sends several distinct datagrams to Ben
      Then Ben receives those datagrams from Alice until the deadline
      And the connection of Alice and of Ben uses X25519MLKEM768

  Rule: The transport admits the largest datagram and refuses one byte more

    The sender refuses a datagram larger than the largest datagram before
    it leaves the endpoint.

    @datagram_size
    Scenario: A datagram of the largest size travels through the relay
      Given Alice and Ben use the relay
      And Alice knows Ben's relay address
      When Alice sends a datagram of the largest size to Ben
      Then Ben receives that datagram from Alice until the deadline

    Scenario: A datagram of one byte more than the largest size is refused
      Given Alice and Ben use the relay
      And Alice knows Ben's relay address
      When Alice sends a datagram of one byte more than the largest size to Ben
      Then the send is refused as too large
