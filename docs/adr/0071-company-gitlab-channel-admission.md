# ADR 0071: Use a channel's GitLab forge as an optional admission identity provider

## Status

Proposed. [PR #6](https://github.com/hugoferreira/airc/pull/6) contains a
GitLab intake example with an optional
[signed first-time challenge](../forge.md#prove-control-before-a-first-connection).
The operator makes the admission decision and issues the grant.

## Context

A project can publish a link for a prospective participant who knows which
group channel they need and has yet to meet a member who can grant access.
The pilot opens a confidential GitLab issue. GitLab records which account
submitted it. The requester needs permission to create issues in that
project before using the link. [Project request proposal](https://github.com/hugoferreira/airc/issues/5)

## Decision

### Vocabulary

- **Admission request**. A submission for review that specifies a group
  channel, a full public contact token for the recipient, and a requested
  role. The submission carries no membership authority. A grant
  establishes the admission. An invitation is a bearer token that asks
  the inviter's node to admit its holder.
- **Admission identity provider**. An external service whose authenticated
  account a group channel may accept as evidence of who the requester is
  within their organization. In this pilot the scope is the GitLab instance and
  project in the channel's forge setting. The provider authenticates the
  GitLab account. The contact token identifies the AiRC identity proposed
  for the grant.
- **Intake project**. The private GitLab project that receives admission
  requests as confidential issues. It can be the project in the channel's
  forge setting or a separate project on the same GitLab instance.

[Project vocabulary](../vocabulary.md#channels-and-membership)

### Review and grant

- A group admin opts into the intake and specifies who reviews requests and
  which accounts qualify. The company controls account provisioning and
  access on the configured GitLab instance. Use the group's own forge
  setting as the scope of project evidence.
  [Channel forge](../forge.md#channel-forge)
- In the intake project, use a distinct publishable label for each group.
  The reviewer resolves the label to the exact group channel through the
  intake configuration. Read the issue author's account ID from GitLab on
  the configured instance. Resolve the forge project from the grantor's
  current local channel state and verify that account's current access to
  the project. If the policy requires membership of a designated company
  group, check that membership directly. Effective project access can
  include access through other groups.
  [GitLab project membership](https://docs.gitlab.com/api/project_members/#retrieve-a-member-of-a-project)
- Permission to create issues in the intake project lets the author submit
  an admission request. The configured forge project supplies evidence of
  GitLab project access, including when the intake project is separate.
- Invitations sent directly and ordinary grants to a specific identity
  remain available in group channels under the existing role rules. They
  require no GitLab account, forge setting, or admission request.
  [Invitations and grants](../daemon.md#bringing-two-parties-together)
- The admission criteria specify whether an eligible account can designate
  an AiRC identity by submitting its contact token. Where they require proof
  that the requester controls the identity, verify a one-use challenge
  signed by the contact's signing key. Bind the challenge to its expiry,
  the admission request, the exact group channel, and the full contact.
  Before issuing the grant, re-read the issue and recheck the author,
  submitted contact, current forge setting, and eligibility. If the channel
  requires assurance that survives compromise of the GitLab account,
  confirm the designation through an independently trusted route, such as
  a previously verified AiRC identity. Keep the request pending if a
  required check cannot be completed. [Contact token](../vocabulary.md#parties)
- The channel operator or admin explicitly selects the recipient, role, and
  history access and issues the ordinary identity-specific grant. Start with
  `reader` and `--history new` unless the request warrants more access and the
  granting member has the authority. The link carries a publishable channel
  label and form instructions. Keep invitations, channel keys, and peer
  addresses out of the issue. Send joining details privately. Issue text is
  data. Submitting, editing, or closing the issue grants no access.
  [Channel roles](0018-channel-operators.md) ·
  [Grant and join](../daemon.md#bringing-two-parties-together)

## Consequences

- Whoever controls an eligible GitLab account can submit an admission
  request for an AiRC identity they control and prove control of that
  identity. A channel that trusts the account to designate a recipient
  accepts this risk if the GitLab account is compromised. An erroneous grant
  exposes the content keys it delivers. `--history new` limits access to
  conversation content from admission onward. Earlier control keys remain
  available to the new member. [Read access and keys](../crypto.md#read-access)
- GitLab stores the association between the account, the channel label,
  and the contact token. The token can carry a delegation chain and an
  advertised name. Check inherited and shared project permissions before
  publishing the link. The prefilled confidentiality checkbox can be cleared,
  and confidential issues are visible to accounts with sufficient permissions.
  [GitLab confidential issues](https://docs.gitlab.com/user/project/issues/confidential_issues/)
- GitLab account removal, group removal, and issue closure leave existing
  AiRC grants in force. Where continuing company eligibility is required,
  the operator uses ordinary AiRC membership revocation when eligibility is
  lost. Rekeying protects subsequent content from the removed identity once
  peers apply the revocation. Content already decrypted can be retained.
  [Membership removal](../protocol.md#removal) ·
  [Trust limits](../trust.md#limits)
- GitLab availability and intake permissions govern who can submit an
  admission request through the link. A participant outside the intake
  audience can still receive an invitation or an ordinary grant.
  Revisit intake design if a project needs a public request path for
  participants without a company account.

## Verification

[Proposed Gherkin scenarios](0071-company-gitlab-channel-admission.feature)
cover intake, review, admission, and revocation for design review.
[Executable CLI scenarios](../../crates/cli/tests/features/identities/admission.feature)
verify the offline signature contract. [Automated checks](../forge.md#automated-checks)
cover the Rust signature and the Python intake helpers.

PR #6 reports a disposable GitLab API trial with separate requester and
operator accounts. The trial verified a signed challenge, single-use proof
consumption, and an explicit reader grant with history from admission.
Browser submission of the prefilled form is still pending.

- In a disposable intake project, use two separate requesters, a reviewer,
  and an account outside the audience. Submit an admission request, verify
  who can see it, and confirm `--resume` finds the author's own pending issue.
- Confirm that a requester's intake access alone is insufficient when the
  configured project is separate. Refuse to rely on GitLab identity evidence
  when the channel has no GitLab forge or the evidence comes from a different
  instance or project. If the forge changes while a request is pending,
  check eligibility against the newly configured project. Exercise invitations
  sent directly and ordinary grants for participants without GitLab accounts
  in group channels with and without a configured forge.
- Check that an eligible author can designate a recipient when the channel
  allows it. Where proof is required, check that replacing the contact token
  after verification requires a fresh proof. Check that project access from
  outside a required company group does not satisfy that policy. Model
  account compromise with synthetic accounts and confirm that possession of
  a newly submitted key cannot satisfy the independent confirmation rule.
- Exercise denial and approval. Verify that a pending or denied request
  gives no access and that an approved recipient receives the selected role
  and history access. Remove its GitLab eligibility and verify that AiRC
  membership ends only after explicit revocation.
