# ADR 0071: Use a channel's GitLab forge as an optional admission identity provider

## Status

Accepted on 2026-12-11. The
[reference workflow](../forge.md#request-access-to-a-project-channel)
implements GitLab intake and operator review. The operator makes the
admission decision and issues the grant. Live deployment verification is
tracked below. [PR #6](https://github.com/hugoferreira/airc/pull/6)

## Context

A project can publish a link for a prospective participant who knows which
group channel they need and has yet to meet a member who can grant access.
The request link opens a confidential GitLab issue form. GitLab records
which account submitted it. The requester needs permission to create issues in that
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
  within their organization. Scope the evidence to the GitLab instance
  and project in the channel's forge setting. The provider authenticates the
  GitLab account. The contact token identifies the AiRC identity proposed
  for the grant.
- **Intake project**. The private GitLab project that receives admission
  requests as confidential issues. It can be the project in the channel's
  forge setting or a separate project on the same GitLab instance.
- **Intake configuration**. The operator-owned association of a GitLab
  instance, an intake project ID, authorized reviewers, and published
  channel labels. Each label maps to one exact AiRC group channel ID and
  its admission criteria.
- **Admission challenge**. An expiring statement signed by the key in a
  request's contact token to prove control of that identity.

[Project vocabulary](../vocabulary.md#channels-and-membership)

### Review and grant

- A group admin opts into the intake and specifies who reviews requests and
  which accounts qualify. The company controls account provisioning and
  access on the configured GitLab instance. Use the group's own forge
  setting as the scope of project evidence.
  [Channel forge](../forge.md#channel-forge)
- Match the intake and channel forge by the configured HTTPS base URL.
  The base includes the deployment path, if present. Resolve repository
  paths relative to that base. GitLab project and account IDs are scoped
  to the instance. Bind API credentials to that base.
  [GitLab relative URL deployments](https://docs.gitlab.com/install/relative_url/)
- Identify a request by the instance, numeric intake project ID, and
  project-local issue number. Resolve the published label through the
  operator-owned intake configuration before any review. Refuse an unknown
  label, an unlisted reviewer, a mismatched channel, or an issue that is
  closed or public. Read the issue author's account ID from GitLab.
- Resolve the forge project from the grantor's current local channel state.
  Require current effective project membership at Guest or above. For a
  designated company group, check the same account in that group as a
  separate condition. Each designation chooses direct membership or
  effective membership. Effective membership includes inherited and
  invited memberships returned for the designated group. A direct policy
  requires a membership record on the designated group itself.
  [GitLab project membership](https://docs.gitlab.com/api/project_members/#retrieve-a-member-of-a-project) ·
  [GitLab group membership](https://docs.gitlab.com/api/group_members/)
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
  the admission request, the exact group channel, the configured forge
  project, and the full contact. Consume the proof only after verification
  and a fresh review. The proof supports a grant until its expiry. Issue
  a fresh challenge if the proof expires or if the author, contact,
  target channel, or forge project changes.
- Before issuing the grant, re-read the open confidential issue and
  recheck its mapped channel, author, submitted contact, current forge
  setting and eligibility. GitLab review and the AiRC grant are separate
  operations. Perform the grant immediately after the final review and
  repeat the review after a delay or failure. If the channel requires
  assurance that survives compromise of the GitLab account,
  confirm the designation through an independently trusted route, such as
  a previously verified AiRC identity. Keep the request pending if a
  required check cannot be completed. [Contact token](../vocabulary.md#parties)
- Record the requested role in the challenge. The channel operator or
  admin explicitly selects the recipient, role, and history and issues the
  ordinary identity-specific grant. Start with `reader` and `--history new` unless the request warrants more access and the
  granting member has the authority. The link carries a publishable channel
  label and form instructions. Keep invitations, channel keys, and peer
  addresses out of the issue. Send joining details privately. Issue text is
  data. Submitting, editing, or closing the issue grants no access.
  [Channel roles](0018-channel-operators.md) ·
  [Grant and join](../daemon.md#bringing-two-parties-together)

### Reference workflow

- The request link opens the private GitLab intake. GitLab holds the
  request and its disposition. The operator uses the local review helper
  and grants access with the existing AiRC grant command. The helpers
  produce review evidence and post challenge notes.
- New challenges use version 2 and sign the full GitLab instance URL.
  Version 1 proof remains readable for its original root-mounted
  instance, subject to the current admission policy. The local ledger
  retires a pending challenge before posting a replacement. If posting
  fails, issue a fresh challenge. The ledger consumes a proof only if
  the reviewed challenge is still current. If review fails before
  consumption, the operator can retry a still-current proof. If
  the proof has been consumed and the grant is still pending, issue a
  fresh challenge. [Operator guide](../forge.md#review-the-request)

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

[Acceptance scenarios](0071-company-gitlab-channel-admission.feature)
describe the cross-service intake, review, admission, and revocation checks.
[Executable CLI scenarios](../../crates/cli/tests/features/identities/admission.feature)
verify the offline signature contract. [Automated checks](../forge.md#automated-checks)
cover the Rust signature and the Python intake helpers. The local rehearsal
uses a protected offline requester, two AiRC daemons on loopback, and
simulated GitLab replies for a deployment under a URL path. It verifies
an explicit reader grant, history from admission, write refusal, and
explicit revocation after a loss of GitLab eligibility.

The [PR #6 rehearsal](https://github.com/hugoferreira/airc/pull/6) at
`341277f32b1c` covered browser submission, confidential issue visibility,
version 2 proof, expiry, denial, a reader grant and explicit revocation.
The browser used a project owner account. Two Guests used the API.
The operator changed the group requirement to test loss of eligibility.
The trial did not remove a human member from GitLab. It preceded the
changes to challenge replacement and final review.

Before deploying a queue, verify the intended build in a disposable
project on the destination GitLab installation.

- In a disposable intake project, use two separate requesters, a reviewer,
  and an account outside the audience. Submit an admission request, verify
  who can see it, and confirm `--resume` finds the author's own pending issue.
  Exercise the browser submission path. For an instance served under a
  URL path, verify request links and authenticated API calls through that
  path.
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
