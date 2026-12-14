@delegation
Feature: Delegating from an owner to an agent
  Each link starts at 1000 ms and expires at 2000 ms.

  Scenario Outline: Reject signing a delegation <defect>
    When the owner signs a delegation <defect>
    Then the protocol refuses the body: "<reason>"

    Examples:
      | defect               | reason                              |
      | to itself            | delegation to self                  |
      | across suites        | delegation crosses suites           |
      | without channels     | delegation scope lists no channels  |
      | with an empty window | delegation validity window is empty |

  Scenario Outline: Resolve <count> links at <time> ms
    When the recipient checks <count> delegation links at <time> ms <context>
    Then the principal is the <principal>

    Examples:
      | count    | time | context                | principal     |
      | 0        | 0    | without channel scope  | owner         |
      | 1        | 1000 | without channel scope  | owner's agent |
      | 2        | 1500 | in the allowed channel | owner's agent |
      | the most | 1999 | in the allowed channel | owner's agent |

  Scenario Outline: Reject <count> links at <time> ms <context>
    When the recipient checks <count> delegation links at <time> ms <context>
    Then chain verification refuses "<reason>"

    Examples:
      | count                | time | context                         | reason                                  |
      | 1                    | 999  | without channel scope           | link not yet valid                      |
      | 1                    | 2000 | without channel scope           | link expired                            |
      | 1                    | 1500 | for a stranger                  | chain does not end at the subject       |
      | 1                    | 1500 | with a substituted subject      | invalid signature                       |
      | 1                    | 1500 | with another issuer's signature | invalid signature                       |
      | 2                    | 1500 | without onward permission       | issuer may not delegate                 |
      | 2                    | 1500 | in another channel              | channel outside delegation scope        |
      | 2                    | 1500 | with a disconnected issuer      | link issuer is not the previous subject |
      | 1 more than the most | 1500 | in the allowed channel          | too many links                          |
