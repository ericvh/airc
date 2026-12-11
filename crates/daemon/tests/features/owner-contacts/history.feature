@owner_contact_history
Feature: Startup and exchange of owner contact history

  The provider and watcher are separate daemons. A watcher can learn a
  verified owner path over a configured contact route without joining a
  channel. The journal keeps the verified path for the next startup.

  Rule: A daemon must hold a local owner signing key to provide updates

    Scenario: A refused share leaves the owner's history out of the journal
      Given a provider and watcher with separate daemon identities
      And the provider has the owner's signed enrollment and recovery
      And the provider starts
      And the watcher configures owner contacts with the full history:
        | route | peer     | address    |
        | share | provider | advertised |
      When the operator checks the watcher's owner contact file
      Then the offline check accepts the owner contact file
      When the operator attempts to start the watcher
      Then the watcher refuses to serve because it holds no local owner signing key
      And its journal has no pin for that owner
      When the watcher keeps the signed history and removes the share route
      And the watcher starts
      Then the watcher's journal holds the full owner history
      When the watcher stops
      And the provider stops
      Then the watcher's journal holds the full owner history in one record

    Scenario: Invalid route syntax is refused even with signed owner records
      Given a provider and watcher with separate daemon identities
      And the provider has the owner's signed enrollment and recovery
      And the watcher is configured with that history and a malformed watch address
      When the operator checks the watcher's owner contact file
      Then the offline check reports an invalid address in the first owner entry

  Rule: A watched owner route can use a separately configured endpoint and a durable pin

    Scenario: The watcher reconnects using the verified history from its journal
      Given a provider and watcher with separate daemon identities
      And the provider has the owner's signed enrollment and recovery
      And the watcher announces its endpoint before the pairing is installed
      And the provider configures owner contacts with the full history:
        | route | peer    | address       |
        | share | watcher | endpoint only |
      And the provider starts
      And the watcher configures owner contacts with the enrollment:
        | route | peer     | address    |
        | watch | provider | advertised |
      When the watcher starts
      Then both daemons have no joined channels
      And the watcher's journal receives the full owner history
      When the watcher stops
      And the watcher saves the provider as an ordinary peer without route hints
      Then the saved peer entry has the provider's endpoint and no route hints
      When the watcher configures owner contacts with the journal pin:
        | route | peer     | address    |
        | watch | provider | advertised |
      And the watcher starts
      Then the watcher's only listed peer has the provider's configured address
      And the watcher reconnects to the provider with hybrid key exchange
      When the watcher stops
      And the provider stops
      Then the watcher's journal holds the enrollment followed by the full owner history

  Rule: An owner-only route carries owner traffic and stays out of peer discovery

    Scenario: A private contact neither serves channel sync nor appears in discovery
      Given a watcher with an owner-only route to a contact
      And the watcher starts with ordinary peer discovery enabled
      When an unrelated peer requests the watcher's discovery addresses
      Then the watcher returns no discovery addresses
      When the contact sends a channel sync request to the watcher
      Then the next two datagrams to the contact are owner history requests
      And the watcher has observed no channel sync from the contact
      When an unrelated peer requests the watcher's discovery addresses
      Then the watcher returns no discovery addresses
      When the provider starts as an ordinary peer
      And the watcher adds the provider as an ordinary peer
      And an unrelated peer requests the watcher's discovery addresses
      Then the watcher returns only the ordinary peer's endpoint
      When the watcher adds the contact as an ordinary peer
      And the contact sends a channel sync request to the watcher
      Then the contact receives a channel sync reply from the watcher
      And the watcher has observed channel sync from the contact
      When the watcher and all test peers stop
