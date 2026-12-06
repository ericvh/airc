//! Quorum inputs and their membership projections.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, Decision, Electorate, MsgId, QuorumOp, Role};

use super::Channel;
use crate::quorum::{self, Evaluation, Move, Voters};

impl Channel {
    pub(crate) fn quorum_state(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> Vec<Evaluation> {
        let ids = self
            .views
            .get(reader)
            .map(|view| view.quorum.clone())
            .unwrap_or_default();
        let mut moves = Vec::new();
        let mut heads = BTreeSet::new();
        let current = self.acl_heads();
        heads.insert(current.clone());
        for id in ids {
            let Some(Body::Quorum(op)) = self.body_for(reader, &id, registry) else {
                continue;
            };
            let envelope = &self.entries[&id].envelope;
            let (author, auth) = (envelope.author.clone(), envelope.auth.clone());
            if matches!(op, QuorumOp::Declare(_)) {
                heads.insert(auth.clone());
            }
            if let QuorumOp::Propose(proposal) | QuorumOp::Certificate { proposal, .. } = &op
                && let Decision::Reconfigure { auth } = &proposal.decision
            {
                heads.insert(auth.clone());
            }
            let valid = self.is_valid(&id);
            let (owner, kind) = self.principal(&id).expect("quorum move is held");
            let role = self.author_role(&id);
            moves.push(Move {
                id,
                author,
                owner,
                kind,
                auth,
                valid,
                op,
                writer: role.is_some_and(|role| role >= Role::Writer),
                admin: role == Some(Role::Admin),
            });
        }
        let at: BTreeMap<_, _> = heads
            .into_iter()
            .filter_map(|auth| {
                if auth.iter().any(|id| !self.acl.contains(id)) {
                    return None;
                }
                let members = self.members_at(&auth);
                Some((auth, members))
            })
            .collect();
        quorum::evaluate(
            &self.id,
            &moves,
            &current,
            |auth, rule| {
                if let Some((a, b)) = &self.direct {
                    return Some(BTreeMap::from([
                        (a.clone(), a.clone()),
                        (b.clone(), b.clone()),
                    ]));
                }
                let voters: Voters = at
                    .get(auth)?
                    .iter()
                    .filter(|(_, member)| match rule {
                        Electorate::Owners(owners) => owners.binary_search(&member.owner).is_ok(),
                        Electorate::Role(role) => member.role >= *role,
                    })
                    .map(|(identity, member)| (identity.clone(), member.owner.clone()))
                    .collect();
                Some(voters)
            },
            registry,
        )
    }

    pub(crate) fn quorum_auto_renews(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> bool {
        matches!(
            self.body_for(reader, id, registry),
            Some(Body::Quorum(QuorumOp::Request {
                auto_renew: true,
                ..
            }))
        )
    }
}
