@channel @channel_id
Feature: Channel IDs
  Alice, Bob, and Carol have keys of one suite. Dave has a key of another
  suite.

  Rule: The ID of a group channel depends on the whole genesis

    Scenario Outline: <genesis> gives <result> group channel ID
      Given Alice computes the ID of a group channel from its genesis
      When Alice computes the ID again from <genesis>
      Then the two IDs are <result>
      And each ID is of a group channel

      Examples:
        | genesis                      | result    |
        | the same genesis             | the same  |
        | a genesis with another nonce | different |
        | a genesis with another name  | different |
        | a genesis of another creator | different |

  Rule: The two members of a direct channel compute the same ID, and each pair has its own

    Scenario Outline: The direct channel ID that <member> computes with <other> is <result> as that of Alice and Bob
      Given Alice computes the ID of the direct channel with Bob
      When <member> computes the ID of the direct channel with <other>
      Then the two IDs are <result>
      And each ID is of a direct channel

      Examples:
        | member | other | result    |
        | Bob    | Alice | the same  |
        | Alice  | Carol | different |

  Rule: A direct channel has two different members of one suite

    Scenario Outline: The protocol refuses a direct channel of Alice and <other>
      When Alice computes the ID of the direct channel with <other>
      Then the protocol refuses the channel: "<reason>"

      Examples:
        | other | reason                                      |
        | Alice | direct channel needs two distinct members   |
        | Dave  | direct channel members use different suites |
