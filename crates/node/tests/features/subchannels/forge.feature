Feature: Forge links on channels and sub-channels

  A forge link identifies the repository for a channel or sub-channel.
  An admin can set or clear each link separately. Other members can read the setting after synchronization.
  An operator can create a sub-channel. Changing its forge link requires the admin role.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Ben         | operator |
      | Cara        | writer   |
    And the replicas synchronize
    When Ben creates the sub-channel "web"
    And the replicas synchronize

  # Review whether the same sequence is clear for both channel scopes.
  @forge_links @manual_review
  Scenario Outline: The admin controls the forge link on the <target>
    When Ben sets the <provider> link "<url>" for "<repository>" on the <target>
    Then the node rejects the link change because of the role

    When Alice sets the <provider> link "<url>" for "<repository>" on the <target>
    Then the node accepts the link change
    When the replicas synchronize
    Then Cara reads the <provider> link "<url>" for "<repository>" on the <target>

    When Alice removes the link on the <target>
    And the replicas synchronize
    Then Cara reads no link on the <target>

    Examples:
      | target            | provider | url                         | repository        |
      | channel           | GitHub   | https://github.com          | team/project      |
      | sub-channel "web" | GitLab   | https://gitlab.example.org/ | team/platform/web |

  @forge_link_scope
  Scenario: Clearing a sub-channel link leaves the channel link in place
    When Alice sets the GitHub link "https://github.com" for "team/project" on the channel
    Then the node accepts the link change
    When Alice sets the GitLab link "https://gitlab.example.org/" for "team/platform/web" on the sub-channel "web"
    Then the node accepts the link change
    When the replicas synchronize
    Then Cara reads the GitHub link "https://github.com" for "team/project" on the channel
    And Cara reads the GitLab link "https://gitlab.example.org/" for "team/platform/web" on the sub-channel "web"

    When Alice removes the link on the sub-channel "web"
    And the replicas synchronize
    Then Cara reads no link on the sub-channel "web"
    And Cara reads the GitHub link "https://github.com" for "team/project" on the channel
