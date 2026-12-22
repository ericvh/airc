@sends
Feature: When a send ends

  A send ends when the receiver has acknowledged every byte of the
  datagram. A driver that bounds the bytes in flight to a peer by the
  sends that have not ended then bounds bytes on the link, not bytes that
  QUIC holds in its buffers (ADR 0086).

  Rule: A send over a slow link ends no sooner than the link carries it

    The paced link forwards a fixed number of bytes per second in each
    direction between one endpoint and the relay. Before a datagram, a
    first exchange opens the connection.

    @slow_link
    Scenario: A send of a datagram waits for the link to carry it
      Given Alice uses the relay over a link of 131072 bytes per second
      And Ben uses the relay
      And Alice knows Ben's relay address over that link
      When Alice sends "ping" to Ben
      Then Ben receives "ping" from Alice until the deadline
      When Alice sends a datagram of 262144 bytes to Ben
      Then the send ended no sooner than the link carries the datagram
      And Ben receives that datagram from Alice until the deadline
