@introduction
Feature: Trust in one private introduction

  Rule: Alice needs each recipient's approval of this exact exchange

    Scenario Outline: Charlie selects a private contact and Bob selects a primary contact
      Given Charlie and Bob explicitly trust Alice for one <suite> introduction
      When Alice verifies the two signed decisions
      Then each recipient verifies only their own binding and the opposite contact
      And only the opposite recipient opens each relayed contact
      And a different introducer cannot replace the binding
      And a refusal receipt binds Alice to the exact negative decision
      And a coordinator-only version 1 confirmation cannot authorise contact release
      And Alice needs the opposite signature for the exact binding and fresh challenge
      And Alice cannot open the intended second request with a different salt
      And a signed choice inconsistent with the committed identity prevents disclosure

      Examples:
        | suite        |
        | classic      |
        | post-quantum |
        | hybrid       |

    Scenario Outline: Refuse when <change>
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And <change>
      When Alice verifies the two signed decisions
      Then the introduction fails with "<reason>"

      Examples:
        | change                                  | reason                                     |
        | Charlie accepts without trust           | introducer not trusted for this request    |
        | Bob accepts without trust               | introducer not trusted for this request    |
        | Charlie declines                        | introduction declined                      |
        | Bob declines                            | introduction declined                      |
        | Charlie trusts another introducer       | introducer not trusted for this request    |
        | Bob trusts another introducer           | introducer not trusted for this request    |
        | Charlie answers another request         | decision does not answer this introduction |
        | Bob answers another request             | decision does not answer this introduction |
        | Bob answers a different first approval  | unrelated introduction decisions           |
        | Alice changes the second recipient      | unrelated introduction decisions           |
        | Alice changes the second nonce          | unrelated introduction decisions           |
        | the introduction has reached its expiry | introduction expired                       |

    Scenario: Charlie accepts without trusting Alice
      Given Charlie and Bob explicitly trust Alice for one classic introduction
      And Charlie accepts without trust
      Then the first decision cannot start the second request
