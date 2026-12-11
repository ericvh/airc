//! Operator-staged, single-use approvals for channel admission.

use std::collections::{BTreeMap, btree_map::Entry};
use std::time::{Duration, Instant};

use airc_crypto::PublicKey;
use airc_proto::ChannelId;
use serde_json::Value;
use zeroize::Zeroizing;

use super::{Request, Shared, api, compact, idem, node_error, now, result, text};

const MAX_APPROVALS: usize = 16;
const APPROVAL_TTL_MS: u64 = 5 * 60 * 1000;

#[derive(Default)]
pub(super) struct Invitations(BTreeMap<String, Staged>);

struct Staged {
    token: Zeroizing<String>,
    identity: PublicKey,
    expires_ms: u64,
    deadline: Instant,
}

enum Invitation {
    Full(Box<text::Invite>),
    Compact(Box<text::compact::Invitation>),
}

impl Invitation {
    fn parse(token: &str) -> Result<Self, api::Error> {
        if token.len() > text::MAX_STAGED_INVITATION_BYTES {
            return Err(api::Error::argument("invitation length"));
        }
        if token.starts_with("invite:v") {
            return compact::parse_invitation_token(token)
                .map(|invite| Self::Compact(Box::new(invite)));
        }
        text::parse_invite(token)
            .map(|invite| Self::Full(Box::new(invite)))
            .ok_or_else(|| api::Error::argument("invitation"))
    }

    fn details(&self) -> (&ChannelId, u64) {
        match self {
            Self::Full(invite) => (&invite.channel, invite.expires_ms),
            Self::Compact(invite) => (&invite.channel, invite.capability.expires_ms),
        }
    }
}

impl Invitations {
    fn stage(
        &mut self,
        token: Zeroizing<String>,
        identity: &PublicKey,
        channel: &ChannelId,
        invite_expires_ms: u64,
        at: u64,
        clock: Instant,
    ) -> Result<api::InvitationApproval, api::Error> {
        self.expire(at, clock);
        let response = |approval, expires_ms| api::InvitationApproval {
            approval,
            identity: text::identity(identity),
            channel: text::channel(channel),
            expires_ms,
        };
        let expires_ms = invite_expires_ms.min(at.saturating_add(APPROVAL_TTL_MS));
        if expires_ms <= at {
            return Err(api::Error::new(
                "invitation_expired",
                "the invitation has expired",
            ));
        }
        if let Some((reference, staged)) = self.0.iter().find(|(_, staged)| {
            staged.identity == *identity && staged.token.as_str() == token.as_str()
        }) {
            return Ok(response(reference.clone(), staged.expires_ms));
        }
        if self.0.len() >= MAX_APPROVALS {
            return Err(api::Error::new(
                "invitation_approval_limit",
                "too many pending invitation approvals; redeem one or wait for it to expire",
            ));
        }
        let reference = format!("invite-ref:{}", text::hex(&idem(None)?.0));
        let Entry::Vacant(slot) = self.0.entry(reference.clone()) else {
            return Err(api::Error::internal(
                "could not allocate an invitation approval",
            ));
        };
        slot.insert(Staged {
            token,
            identity: identity.clone(),
            expires_ms,
            deadline: clock + Duration::from_millis(expires_ms - at),
        });
        Ok(response(reference, expires_ms))
    }

    fn token(
        &mut self,
        approval: &str,
        identity: &PublicKey,
        at: u64,
        clock: Instant,
    ) -> Result<&str, api::Error> {
        self.expire(at, clock);
        self.0
            .get(approval)
            .filter(|held| held.identity == *identity)
            .map(|held| held.token.as_str())
            .ok_or_else(refused)
    }

    fn consume(&mut self, approval: &str) -> Zeroizing<String> {
        self.0
            .remove(approval)
            .expect("approval was checked under the core lock")
            .token
    }

    pub(super) fn expire(&mut self, at: u64, clock: Instant) {
        self.0
            .retain(|_, held| held.expires_ms > at && held.deadline > clock);
    }
}

fn refused() -> api::Error {
    api::Error::new(
        "invitation_approval_refused",
        "this daemon has no live invitation approval for that reference; ask the operator to stage it again",
    )
}

impl Shared {
    pub(super) fn handle_join_approval(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::ChannelJoinStage { token } => {
                let token = Zeroizing::new(token);
                let invitation = Invitation::parse(&token)?;
                let (channel, expires_ms) = invitation.details();
                let mut core = self.core();
                if core.journal_failed {
                    return Err(compact::journal_unavailable());
                }
                let at = now();
                core.node
                    .check_join_authority(&self.me, channel, at)
                    .map_err(node_error)?;
                result(core.invitation_approvals.stage(
                    token,
                    &self.me,
                    channel,
                    expires_ms,
                    at,
                    Instant::now(),
                )?)
            }
            Request::ChannelJoinApproved { approval } => {
                let mut core = self.core();
                if core.journal_failed {
                    return Err(compact::journal_unavailable());
                }
                let at = now();
                let token =
                    core.invitation_approvals
                        .token(&approval, &self.me, at, Instant::now())?;
                let invitation = Invitation::parse(token)?;
                let channel = invitation.details().0.clone();
                let member = core.node.has_member(&channel, &self.me);
                if !member
                    && (core.compact_running.contains_key(&channel)
                        || core
                            .compact
                            .pending_channels()
                            .any(|(id, expiry)| *id == channel && expiry > at))
                {
                    return Err(api::Error::retryable(
                        "compact_pending",
                        "a compact invitation for this channel is already in progress",
                    ));
                }
                let token = core.invitation_approvals.consume(&approval);
                if !member {
                    match invitation {
                        Invitation::Full(invite) => {
                            self.import_full_invitation(&mut core, &token, &invite, at)?
                        }
                        Invitation::Compact(invite) => {
                            self.import_compact_invitation(&mut core, *invite, at)?
                        }
                    }
                }
                let join_stage = if member {
                    None
                } else {
                    self.join_stage(&core, &channel)
                };
                result(api::ApprovedJoin {
                    channel: text::channel(&channel),
                    member,
                    join_stage,
                })
            }
            _ => unreachable!("request belongs to invitation approvals"),
        }
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Digest, SuiteId};

    use super::*;

    #[test]
    fn an_approval_is_for_exact_bytes_and_one_redemption_by_its_identity() {
        let identity = PublicKey::new(SuiteId(1), vec![1]);
        let other = PublicKey::new(SuiteId(1), vec![2]);
        let channel = ChannelId::Group(Digest::new(SuiteId(1), vec![3]));
        let clock = Instant::now();
        let mut staged = Invitations::default();
        let first = staged
            .stage(
                Zeroizing::new("test-invite".to_owned()),
                &identity,
                &channel,
                u64::MAX,
                1,
                clock,
            )
            .unwrap();
        let repeated = staged
            .stage(
                Zeroizing::new("test-invite".to_owned()),
                &identity,
                &channel,
                u64::MAX,
                2,
                clock,
            )
            .unwrap();
        let different = staged
            .stage(
                Zeroizing::new("Test-invite".to_owned()),
                &identity,
                &channel,
                u64::MAX,
                2,
                clock,
            )
            .unwrap();
        assert_eq!(repeated.approval, first.approval);
        assert_eq!(repeated.expires_ms, 1 + APPROVAL_TTL_MS);
        assert_ne!(different.approval, first.approval);
        let altered = format!("{}0", first.approval);
        for (reference, actor) in [(&altered, &identity), (&first.approval, &other)] {
            assert_eq!(
                staged.token(reference, actor, 2, clock).err().unwrap().code,
                "invitation_approval_refused"
            );
        }
        assert_eq!(
            staged.token(&first.approval, &identity, 2, clock).unwrap(),
            "test-invite"
        );
        assert_eq!(staged.consume(&first.approval).as_str(), "test-invite");
        assert_eq!(
            staged
                .token(&first.approval, &identity, 2, clock)
                .err()
                .unwrap()
                .code,
            "invitation_approval_refused"
        );
    }

    #[test]
    fn approvals_expire_on_either_clock_and_have_a_capacity_limit() {
        let identity = PublicKey::new(SuiteId(1), vec![1]);
        let channel = ChannelId::Group(Digest::new(SuiteId(1), vec![2]));
        let clock = Instant::now();
        for (at, monotonic) in [(300, clock), (10, clock + Duration::from_millis(200))] {
            let mut staged = Invitations::default();
            for index in 0..MAX_APPROVALS {
                staged
                    .stage(
                        Zeroizing::new(index.to_string()),
                        &identity,
                        &channel,
                        300,
                        100,
                        clock,
                    )
                    .unwrap();
            }
            assert_eq!(
                staged
                    .stage(
                        Zeroizing::new("extra".to_owned()),
                        &identity,
                        &channel,
                        300,
                        100,
                        clock
                    )
                    .unwrap_err()
                    .code,
                "invitation_approval_limit"
            );
            staged.expire(at, monotonic);
            assert!(staged.0.is_empty());
        }
    }
}
