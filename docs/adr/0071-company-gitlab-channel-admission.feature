Feature: Admission requests through a GitLab forge

  Acceptance scenarios for ADR 0071.
  The requester submits an admission request through an authenticated GitLab account.
  Rae is a requester, Kai is the AiRC identity proposed for the grant, and Noor reviews the request.
  The scenarios cover GitLab intake, admission review, and group channel membership.

  Background:
    Given Noor creates the group channel "design-review"

  Rule: The intake project accepts confidential issues from accounts with permission to create them

    Background:
      Given Noor configures a company-managed GitLab project as the group channel's forge
      And Noor publishes a request link for a private intake project on that instance

    Scenario: The published request link opens a prefilled confidential issue form
      Given Rae can create issues in the intake project
      When Rae opens the link
      Then GitLab opens a new issue form with confidentiality selected
      And the form names "design-review" and asks for a contact token and a role
      And the link contains no invitation, channel key, or peer address

    Scenario: A GitLab account without intake access cannot submit a request
      Given Eli has a GitLab account with no access to the private intake project
      When Eli tries to submit an admission request through the published link
      Then the intake project contains no new admission request from Eli

    Scenario: GitLab records the author and limits access to the confidential issue
      Given Rae has the Guest role in the private intake project
      And Sam has only Guest access to the private intake project
      And Noor can review confidential issues in the intake project
      And Eli has no access to the intake project
      When Rae submits a confidential admission request with Kai's contact token and no assignee
      Then GitLab records Rae's account as the issue author
      And Rae and Noor can read the issue
      And Sam and Eli cannot read the issue

    Scenario: Resuming returns the requester's own pending issue
      Given Rae and Sam each have a pending confidential admission request for "design-review"
      And Rae has a closed admission request for "design-review"
      When Rae runs the intake helper with "--resume" for "design-review"
      Then the helper returns Rae's pending issue

  Rule: The intake configuration maps each published label to one group channel

    Scenario: A request for one channel cannot be reviewed for a different channel
      Given the intake configuration maps "design-review" to the design group channel
      And Rae submits an admission request for "design-review"
      When Noor selects the release group channel for review
      Then the helper refuses the review

  Rule: The reviewer checks eligibility against the current group channel forge

    Scenario: A pending issue cannot establish eligibility after the forge is cleared
      Given Noor configures "company/design" as the group channel's GitLab forge
      And Rae submits an admission request with Kai's contact token while that forge is configured
      And Noor clears the group channel's forge
      When Noor reviews Rae's pending admission request
      Then Noor has no configured admission identity provider for the group channel
      And the group channel has no grant to Kai

    Scenario Outline: Access to <project> cannot establish eligibility for the configured forge
      Given Noor configures "company/design" on "gitlab.example.test" as the group channel's forge
      And Rae has a pending admission request with Kai's contact token on "gitlab.example.test"
      And Rae has access to <project>
      And Rae has no access to "company/design" on "gitlab.example.test"
      When Noor reviews the admission request
      Then Noor finds that Rae lacks access to the current forge project
      And the group channel has no grant to Kai

      Examples:
        | project                                   |
        | "company/intake" on "gitlab.example.test" |
        | "company/design" on "other.example.test"  |

    Scenario: A new forge requires a new check on a pending request
      Given Noor sets the group channel's forge to the GitLab project "company/design"
      And Rae has access to "company/design" only
      And Noor verifies Rae's eligibility for the pending admission request naming Kai
      When Noor changes the group channel's forge to the GitLab project "company/review"
      And Noor reviews the pending admission request
      Then Noor finds that Rae lacks access to the current forge project
      And the group channel has no grant to Kai

    Scenario: Loss of project access blocks approval of a pending request
      Given Noor sets the group channel's forge to the GitLab project "company/design"
      And Noor verifies Rae's access to "company/design" for a pending admission request naming Kai
      When GitLab removes Rae's access to "company/design"
      And Noor reviews the pending admission request for approval
      Then Noor finds that Rae lacks access to the current forge project
      And the group channel has no grant to Kai

  Rule: The channel's admission criteria govern which contact token the reviewer can accept

    Background:
      Given Noor configures "company/design" on a company-managed GitLab instance as the group channel's forge
      And Rae has access to "company/design" through the designated company group
      And Rae can create issues in the separate intake project on that instance

    Scenario: An eligible account can designate an AiRC identity when the criteria permit it
      Given Noor accepts contact tokens designated by eligible GitLab accounts
      And Rae submits an admission request with Kai's contact token
      When Noor reviews the admission request
      Then Noor accepts Kai's contact token as the proposed recipient
      And the group channel has no grant to Kai

    Scenario: A fresh challenge verifies control for the admission request
      Given Noor requires proof of control of the identity in the contact token
      And Rae submits an admission request with Kai's contact token
      And Noor issues a fresh challenge for that request, channel, and contact token
      When Kai answers the challenge
      Then Noor can verify control of the AiRC identity for that admission request

    Scenario Outline: Proof for the original request cannot be used with <request>
      Given Noor requires proof of control of the identity in the contact token
      And Noor creates the group channel "release-review" with the same forge and admission criteria
      And Noor verifies a challenge for Rae's original admission request for "design-review" with Kai's contact token
      When Rae offers the original proof for <request>
      Then <request> stays pending until Noor verifies a fresh proof
      And Kai receives no grant in the group channel named in that request

      Examples:
        | request                                                     |
        | a separate admission request for "design-review"            |
        | an admission request for "release-review"                   |
        | the original request with a different contact token for Kai |

    Scenario: Proof from a designated identity cannot replace independent confirmation
      Given Noor has previously verified Rae's AiRC identity "Rae-work", which is distinct from Kai
      And Noor requires independent confirmation through "Rae-work"
      And an attacker controls Rae's eligible GitLab account and Kai's AiRC identity
      And the attacker submits an admission request with Kai's contact token through Rae's account
      And Noor verifies Kai's answer to a fresh challenge for that admission request
      When Noor reviews the admission request without a confirmation from "Rae-work"
      Then the admission request stays pending
      And the group channel has no grant to Kai

    Scenario: A previously verified identity can confirm the designated identity
      Given Noor has previously verified Rae's AiRC identity "Rae-work", which is distinct from Kai
      And Noor requires independent confirmation through "Rae-work"
      And Rae submits an admission request with Kai's contact token
      When Rae confirms the designation using "Rae-work"
      Then Noor can verify the required independent confirmation
      And the group channel has no grant to Kai

    Scenario: A verified proof expires before the grant
      Given Noor verifies a challenge for Rae's request with Kai's contact token
      When the challenge expires before Noor grants access
      Then the request stays pending until Noor verifies a fresh challenge
      And the group channel has no grant to Kai

  Rule: An admission request needs an AiRC grant to admit the designated identity

    Scenario: Submission, edits, and denial leave the designated identity outside the channel
      Given Noor posts "Design notes"
      And Rae can create issues in the private intake project
      When Rae submits an admission request with Kai's contact token
      Then the group channel has no grant to Kai

      When Rae edits the requested role
      Then the group channel still has no grant to Kai

      When Noor declines the admission request and closes the issue
      Then the group channel still has no grant to Kai
      And Kai cannot read "Design notes"

    Scenario: A contact token change makes the completed review stale
      Given Noor reviews Rae's pending admission request and accepts Kai's contact token
      When Rae replaces Kai's contact token with Lin's contact token before approval
      And Noor attempts to approve the admission request using the completed review
      Then the admission request stays pending until Noor reviews the replacement contact token
      And the group channel has no grant to Kai or Lin

    Scenario: Approval grants the selected role and history access to the designated identity
      Given Noor posts "Before admission"
      And Rae submits an admission request asking for the writer role for Kai
      And Noor verifies the admission request against the current forge and admission criteria
      When Noor approves the request and grants Kai the reader role with history access "new"
      Then the group channel records the grant to Kai with role "reader" and history access "new"
      And Noor sends the joining details privately
      And the issue contains no invitation, channel key, or peer address

      When Kai joins using the joining details
      And Noor posts "After admission"
      And Kai synchronizes with Noor
      Then Kai can read "After admission"
      And Kai cannot read "Before admission"

      When Kai tries to post "A reader's message"
      Then the group channel refuses Kai's message

  Rule: Invitations and ordinary grants are available without a GitLab account

    Scenario Outline: A participant can redeem an invitation with <forge>
      Given the group channel has <forge>
      And Kai has no GitLab account
      And Noor sends Kai an invitation privately
      When Kai redeems the invitation
      And Kai synchronizes with Noor
      Then Kai is a member of the group channel

      Examples:
        | forge           |
        | a GitLab forge  |
        | no forge        |

    Scenario Outline: A participant can join after an ordinary grant with <forge>
      Given the group channel has <forge>
      And Kai has no GitLab account
      When Noor grants access to Kai using Kai's contact token
      And Kai joins the group channel
      And Kai synchronizes with Noor
      Then Kai is a member of the group channel

      Examples:
        | forge           |
        | a GitLab forge  |
        | no forge        |

  Rule: Loss of GitLab eligibility requires AiRC membership revocation when eligibility must continue

    Scenario: The grant stays in force until explicit membership revocation
      Given continued access to the group channel's forge project is required
      And Kai joins through a grant that Noor issues after reviewing Rae's admission request
      When GitLab removes Rae's access to the forge project
      Then Kai remains a member of the group channel

      When Noor revokes Kai's membership
      And the replicas synchronize
      Then Kai is outside the group channel's membership
      And the new key epoch excludes Kai

      When Noor posts "After revocation"
      Then Noor can read "After revocation"

      When Kai obtains a copy of the sealed entry for "After revocation"
      Then Kai cannot decrypt that entry
