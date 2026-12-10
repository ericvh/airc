Feature: Forge links on channels and sub-channels

  A forge link identifies the repository for a channel or sub-channel.
  An admin can set or clear each link separately.
  Other members can read the setting after synchronization.
  An operator can create a sub-channel. The link change requires the admin role.

  Background:
    Given Alice creates a channel
    And these participants join the channel:
      | Participant | Role     |
      | Ben         | operator |
      | Cara        | writer   |
    And the replicas synchronize
    And Ben creates the sub-channel "web"
    And the replicas synchronize

  @forge_links
  Scenario Outline: The admin controls the forge link on the <target>
    When these participants request forge links with these results:
      | Participant | Target   | Provider   | URL   | Repository   | Result                       |
      | Ben         | <target> | <provider> | <url> | <repository> | Rejected because of the role |
      | Alice       | <target> | <provider> | <url> | <repository> | Accepted                     |
    And the replicas synchronize
    Then Cara reads these forge settings:
      | Target   | Provider   | URL   | Repository   |
      | <target> | <provider> | <url> | <repository> |

    When Alice removes the forge link from the <target>
    And the replicas synchronize
    Then Cara reads these forge settings:
      | Target   | Provider | URL | Repository |
      | <target> | No link  |     |            |

    Examples:
      | target            | provider | url                         | repository        |
      | channel           | GitHub   | https://github.com          | team/project      |
      | sub-channel "web" | GitLab   | https://gitlab.example.org/ | team/platform/web |

  @forge_link_scope
  Scenario: Clearing a sub-channel link leaves the channel link in place
    When these participants request forge links with these results:
      | Participant | Target            | Provider | URL                         | Repository        | Result   |
      | Alice       | channel           | GitHub   | https://github.com          | team/project      | Accepted |
      | Alice       | sub-channel "web" | GitLab   | https://gitlab.example.org/ | team/platform/web | Accepted |
    And the replicas synchronize
    Then Cara reads these forge settings:
      | Target            | Provider | URL                         | Repository        |
      | channel           | GitHub   | https://github.com          | team/project      |
      | sub-channel "web" | GitLab   | https://gitlab.example.org/ | team/platform/web |

    When Alice removes the forge link from the sub-channel "web"
    And the replicas synchronize
    Then Cara reads these forge settings:
      | Target            | Provider | URL                | Repository   |
      | channel           | GitHub   | https://github.com | team/project |
      | sub-channel "web" | No link  |                    |              |
