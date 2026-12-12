@socket_helper_authority
Feature: Authorizing a helper on a bound local connection

  A launcher binds a connection to a helper the daemon holds. The
  connection keeps that helper's identity and channel scope for later
  requests.

  Background:
    Given the primary identity belongs to the groups Work and Private
    And Robin is a writer helper in Work
    And the launcher binds the local connection to Robin

  Rule: Only the admitted group is visible through a bound connection

    Scenario: A helper can discover and read the group it belongs to
      When the bound client lists its channels
      Then the list contains only Work
      When the bound client asks for Work's members by name
      Then the members include the helper

    Scenario: A group name is resolved inside the helper's scope
      Given the primary identity creates another group named Work
      When the primary identity asks for Work's members by name
      Then the daemon refuses with "ambiguous_channel"
      When the bound client asks for Work's members by name
      Then the members include the helper

    Scenario Outline: A helper cannot read a different group by <address>
      When the bound client asks for Private's members by <address>
      Then the daemon refuses with "unknown_channel"

      Examples:
        | address |
        | name    |
        | token   |

    Scenario: A helper can forward a readable message within its group
      Given the primary identity writes "A note" in Work
      When the bound client forwards that message from Work to Work
      Then Work contains the helper's forward

    Scenario Outline: Both ends of a forward have to belong to the helper's scope
      Given the primary identity writes "A note" in <source>
      When the bound client forwards that message from <source> to <destination>
      Then the daemon refuses with "unknown_channel"
      And Work contains no forward
      And Private contains no forward

      Examples:
        | source  | destination |
        | Private | Work        |
        | Work    | Private     |

  Rule: The bound connection keeps helper authority

    Scenario Outline: A helper cannot use <operation>
      When the bound client asks for <operation>
      Then the daemon refuses with "sub_identity"

      Examples:
        | operation               |
        | the daemon's peers      |
        | the daemon's profile    |
        | the daemon-wide changes |

    Scenario: A bound connection cannot switch to the primary identity
      When the bound client asks for its status as the primary identity
      Then the daemon refuses with "invalid_request"
      When the bound client asks for its status
      Then the status names the helper
      When the bound client asks for the daemon-wide changes
      Then the daemon refuses with "sub_identity"
