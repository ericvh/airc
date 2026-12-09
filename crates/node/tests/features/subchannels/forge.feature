Feature: Forge links on channels and sub-channels

  A forge link identifies the repository for a channel or sub-channel.
  An admin can set or clear each link. Other members can read the setting after synchronization.
  An operator can create a sub-channel. Changing its forge link requires the admin role.

  # Review whether to compare channel and sub-channel links in one table or give each its own example.
  @forge_links @manual_review
  Scenario: An admin can change both links and an operator cannot
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Ben         | operator |
      | Cara        | writer   |
    When the replicas synchronize
    And Ben creates the sub-channel "web"
    And the replicas synchronize
    And Ben sets the GitHub link "https://github.com" for "team/project" on the channel
    Then the node rejects the link change because of the role
    When Ben sets the GitLab link "https://gitlab.example.org/" for "team/platform/web" on the sub-channel "web"
    Then the node rejects the link change because of the role

    When Alice sets the GitHub link "https://github.com" for "team/project" on the channel
    Then the node accepts the link change
    When Alice sets the GitLab link "https://gitlab.example.org/" for "team/platform/web" on the sub-channel "web"
    Then the node accepts the link change
    When the replicas synchronize
    Then Cara reads the GitHub link "https://github.com" for "team/project" on the channel
    And Cara reads the GitLab link "https://gitlab.example.org/" for "team/platform/web" on the sub-channel "web"

    When Alice removes the link on the sub-channel "web"
    And Alice removes the link on the channel
    And the replicas synchronize
    Then Cara reads no link on the sub-channel "web"
    And Cara reads no link on the channel
