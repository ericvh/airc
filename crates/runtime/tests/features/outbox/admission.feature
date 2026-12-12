@runtime_outbox
Feature: Sending the runtime's queued datagrams

  The driver admits a datagram when it hands a send to the transport.

  Rule: The driver starts at most the configured number of sends and takes waiting datagrams in queue order

    Scenario: Two free places admit the next two datagrams
      Given the driver has a send limit of 2
      When the driver queues datagrams 1, 2, 3, 4 and 5
      Then the driver has admitted datagrams 1 and 2 in order
      And datagrams are waiting
      When the transport finishes sending datagrams 1 and 2
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1, 2, 3 and 4 in order
      And datagrams are waiting
      When the transport finishes sending datagrams 3 and 4
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1, 2, 3, 4 and 5 in order
      And no datagrams are waiting
      When the transport finishes sending datagram 5

    Scenario: One completed send admits only the oldest waiting datagram
      Given the driver has a send limit of 2
      When the driver queues datagrams 1, 2, 3 and 4
      Then the driver has admitted datagrams 1 and 2 in order
      When the transport finishes sending datagram 2
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1, 2 and 3 in order
      And datagrams are waiting
      When the transport finishes sending datagram 1
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1, 2, 3 and 4 in order
      And no datagrams are waiting
      When the transport finishes sending datagrams 3 and 4

    Scenario: A zero limit still allows one send at a time
      Given the driver has a send limit of 0
      When the driver queues datagrams 1 and 2
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the transport finishes sending datagram 1
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1 and 2 in order
      And no datagrams are waiting
      When the transport finishes sending datagram 2

  Rule: A send that reaches its deadline frees its place for another datagram

    Scenario: A stalled send times out while another datagram waits
      Given the driver has a send limit of 1
      When the driver queues datagrams 1 and 2
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the clock reaches just before the deadline for datagram 1
      Then the send of datagram 1 is still in progress
      When the clock reaches the send deadline
      Then the send of datagram 1 is cancelled
      When the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1 and 2 in order
      And no datagrams are waiting
      When the transport finishes sending datagram 2

  Rule: Clearing the outbox drops waiting datagrams and leaves active sends alone

    Scenario: The driver clears a queue while a send is in flight
      Given the driver has a send limit of 1
      When the driver queues datagrams 1, 2 and 3
      Then the driver has admitted datagram 1
      And datagrams are waiting
      And the send of datagram 1 is still in progress
      When the driver clears the waiting datagrams
      Then no datagrams are waiting
      And the send of datagram 1 is still in progress
      When the transport finishes sending datagram 1
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagram 1
