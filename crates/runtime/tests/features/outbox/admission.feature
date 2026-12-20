@runtime_outbox
Feature: Sending the runtime's queued datagrams

  The daemon and the mailbox send what their node queues through the
  driver's peer outbox. The driver admits a datagram when it hands a send to
  the transport. Each datagram goes to a peer of its own unless a step names
  one peer for all of them.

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

  Rule: A peer's bytes in flight return when its send ends, also at the deadline

    Scenario: A peer's next datagram waits until its full send finishes
      Given the driver has a send limit of 2
      When the driver queues datagrams 1 and 2 to one peer, each of the bytes in flight per peer
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the transport finishes sending datagram 1
      And the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1 and 2 in order
      And no datagrams are waiting
      When the transport finishes sending datagram 2

    Scenario: A stalled send returns its peer's bytes at its deadline
      Given the driver has a send limit of 2
      When the driver queues datagram 1 to one peer, each of the bytes in flight per peer
      Then the driver has admitted datagram 1
      When the clock reaches halfway to the send deadline for datagram 1
      And the driver queues datagram 2 to one peer, each of the bytes in flight per peer
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the clock reaches the send deadline for datagram 1
      Then the send of datagram 1 is cancelled
      When the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1 and 2 in order
      And no datagram has been dropped
      When the transport finishes sending datagram 2

  Rule: A send that reaches its deadline frees its place, and a datagram that waited as long is dropped

    Scenario: A stalled send times out while a later datagram waits
      Given the driver has a send limit of 1
      When the driver queues datagram 1
      Then the driver has admitted datagram 1
      When the clock reaches halfway to the send deadline for datagram 1
      And the driver queues datagram 2
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the clock reaches just before the send deadline for datagram 1
      Then the send of datagram 1 is still in progress
      When the clock reaches the send deadline for datagram 1
      Then the send of datagram 1 is cancelled
      When the driver checks the queue for sends it can start
      Then the driver has admitted datagrams 1 and 2 in order
      And no datagrams are waiting
      When the transport finishes sending datagram 2

    Scenario: A datagram that waits through a stalled send's deadline is dropped
      Given the driver has a send limit of 1
      When the driver queues datagrams 1 and 2
      Then the driver has admitted datagram 1
      And datagrams are waiting
      When the clock reaches the send deadline for datagram 1
      Then the send of datagram 1 is cancelled
      When the driver checks the queue for sends it can start
      Then the driver has admitted datagram 1
      And no datagrams are waiting
      And one datagram has been dropped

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
