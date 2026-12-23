@history
Feature: Read earlier checkpoints and their tails

  Rule: An upgrade keeps history and a backup of the original

    Scenario Outline: Restore journal <journal> and write the current layout
      Given journal <journal> with checkpoint <layout> and a later message
      When I open the journal
      Then the journal opens at the current version
      And the original checkpoint and one later message survive
      And the backup keeps journal version <journal>
      When I checkpoint the restored node
      And I open the journal
      Then the journal holds a current checkpoint
      And the journal tail has 0 records
      And the history survives another restart

      Examples:
        | journal | layout |
        | 17      | 3      |
        | 18      | 4      |
        | 19      | 4      |
        | 20      | 4      |
        | 21      | 5      |
        | 22      | 5      |
        | 23      | 6      |
        | 24      | 7      |
        | 25      | 8      |
        | 26      | 9      |
        | 27      | 10     |
        | 28      | 11     |
        | 29      | 12     |
        | 30      | 13     |
        | 31      | 13     |
        | 32      | 14     |
        | 33      | 15     |
        | 34      | 16     |
        | 35      | 16     |
        | 36      | 16     |
        | 36      | 17     |
        | 37      | 17     |
        | 38      | 17     |
        | 38      | 18     |
        | 38      | 19     |
        | 39      | 19     |
        | 40      | 19     |

    Scenario Outline: Rewrite checkpoint <layout> in the current layout
      Given journal 41 with checkpoint <layout> and a later message
      When I open the journal
      Then the original checkpoint and one later message survive
      When I checkpoint the restored node
      And I open the journal
      Then the journal holds a current checkpoint
      And the history survives another restart

      Examples:
        | layout |
        | 17     |
        | 18     |

    Scenario: Recover the current layout
      Given journal 41 with checkpoint 19 and a later message
      When I open the journal
      Then the original checkpoint and one later message survive

    Scenario: Recover a later message saved in its row
      Given journal 41 with checkpoint 19 and a later message saved in its row
      When I open the journal
      Then the original checkpoint and one later message survive

    Scenario Outline: Rewrite a row journal <journal> saved for its tail in the current layout
      Given journal <journal> with checkpoint <layout> and a later message saved in its row
      When I open the journal
      Then the original checkpoint and one later message survive
      When I checkpoint the restored node
      And I open the journal
      Then the journal holds a current checkpoint
      And the history survives another restart

      Examples:
        | journal | layout |
        | 37      | 17     |
        | 38      | 17     |
        | 38      | 18     |
        | 39      | 19     |
        | 40      | 19     |

    Scenario: Preserve the envelope versions across the upgrade
      Given journal 21 with checkpoint 5 and a later message
      When I open the journal
      Then the original checkpoint and one later message survive
      And the envelopes have versions 22, 21 and 21

    Scenario: Learn a recovered owner after upgrading
      Given journal 20 with checkpoint 4 and a later message
      When I open the journal
      Then the original checkpoint and one later message survive
      When I pin an owner and learn its recovery after a checkpoint
      And I open the journal
      Then the journal holds a current checkpoint
      And the recovered owner and replica survive restart

  Rule: A migration vote stays locked after an upgrade

    Scenario Outline: Restore a vote from journal <journal>
      Given journal <journal> with checkpoint <layout> and a later message
      When I open the journal
      Then the original checkpoint and one later message survive
      And the old vote repeats and a competing vote is refused

      Examples:
        | journal | layout |
        | 23      | 6      |
        | 24      | 7      |
        | 25      | 8      |
        | 26      | 9      |
        | 27      | 10     |
        | 28      | 11     |
        | 29      | 12     |
        | 30      | 13     |
        | 31      | 13     |
        | 32      | 14     |
        | 33      | 15     |
        | 34      | 16     |
        | 35      | 16     |
        | 36      | 16     |
        | 37      | 17     |
        | 38      | 17     |
        | 38      | 18     |
        | 39      | 19     |
        | 40      | 19     |
        | 41      | 19     |
