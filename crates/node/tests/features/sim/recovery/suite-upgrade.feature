Feature: A successor that requires a newer suite

  An older replica reports the suite it needs for a successor channel.
  After an upgrade it can follow the successor and read its messages.

  @successor_suite_upgrade
  Scenario: An older replica can read successor messages after upgrading
    Given the source channel has a replica without Hybrid support
    When the owners start the Hybrid successor
    And the upgrade replicas synchronize
    Then the older replica reports that the successor requires Hybrid

    When the creator sends "Successor report" in the Hybrid successor
    And the older replica restarts with Hybrid support
    And the upgrade replicas synchronize
    Then the upgraded replica learns the cutover to the Hybrid successor

    When the upgraded replica follows the Hybrid successor
    And the upgrade replicas synchronize
    Then the upgraded replica reads "Successor report" in the Hybrid successor
