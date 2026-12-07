//! Quorum inputs and their membership projections.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, Chain, Decision, Electorate, Envelope, MsgId, QuorumOp, Role, Slot};

use super::{Channel, Member};
use crate::quorum::{self, Evaluation, Move, Voters};

impl Channel {
    pub(crate) fn current_quorum_voters(&mut self, rule: &Electorate) -> Voters {
        let members = self.members();
        self.quorum_voters(&members, rule)
    }

    fn quorum_voters(&self, members: &BTreeMap<PublicKey, Member>, rule: &Electorate) -> Voters {
        if let Some((a, b)) = &self.direct {
            return BTreeMap::from([(a.clone(), a.clone()), (b.clone(), b.clone())]);
        }
        let mut representatives = BTreeMap::new();
        for (identity, member) in members {
            let eligible = match rule {
                Electorate::Owners(owners) => owners.binary_search(&member.owner).is_ok(),
                Electorate::Role(role) => member.role >= *role,
            };
            if eligible {
                let current = representatives.entry(&member.owner).or_insert(identity);
                if identity == &member.owner
                    || (member.kind.is_none() && members[*current].kind.is_some())
                {
                    *current = identity;
                }
            }
        }
        representatives
            .into_iter()
            .map(|(owner, identity)| (identity.clone(), owner.clone()))
            .collect()
    }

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
        let mut moves = BTreeMap::new();
        let mut declarations = BTreeMap::new();
        let mut published = BTreeSet::new();
        let mut heads = BTreeSet::new();
        let current = self.acl_heads();
        heads.insert(current.clone());
        for id in ids {
            let Some(Body::Quorum(op)) = self.body_for(reader, &id, registry) else {
                continue;
            };
            let valid = self.is_valid(&id);
            if let QuorumOp::DeclarationProof(proof) = op {
                let Ok(opened) = Envelope::open(&proof, registry) else {
                    continue;
                };
                let envelope = opened.envelope;
                if envelope.channel != self.id {
                    continue;
                }
                let Body::Sealed(sealed) = &envelope.body else {
                    continue;
                };
                let Some(keys) = self
                    .keyring
                    .get(reader)
                    .and_then(|ring| ring.get(&sealed.epoch))
                else {
                    continue;
                };
                if sealed.chain != Chain::Control {
                    continue;
                }
                let slot = Slot {
                    channel: &self.id,
                    author: &envelope.author,
                    seq: envelope.seq,
                };
                let Ok(Body::Quorum(op @ QuorumOp::Declare { .. })) = sealed
                    .open(slot, keys, registry)
                    .and_then(|body| envelope.opened(&body).map(|()| body))
                else {
                    continue;
                };
                let proof_id = opened.id;
                if let Some(item) = self.declaration_move(proof_id.clone(), &envelope, op, false) {
                    heads.insert(item.auth.clone());
                    moves.entry(proof_id.clone()).or_insert(item);
                    declarations.insert(proof_id.clone(), proof);
                    if valid {
                        published.insert(proof_id);
                    }
                }
                continue;
            }
            let envelope = self.entries[&id].envelope.clone();
            let (author, auth) = (envelope.author.clone(), envelope.auth.clone());
            if matches!(op, QuorumOp::Declare { .. }) {
                if let Some(item) = self.declaration_move(id.clone(), &envelope, op, valid) {
                    heads.insert(auth);
                    if let Some(signed) = &self.entries[&id].signed {
                        declarations.insert(id.clone(), signed.clone());
                    }
                    moves.insert(id, item);
                }
                continue;
            }
            if let QuorumOp::Propose(proposal) | QuorumOp::Certificate { proposal, .. } = &op
                && let Decision::Reconfigure { auth, .. } = &proposal.decision
            {
                heads.insert(auth.clone());
            }
            let (owner, kind) = self.principal(&id).expect("quorum move is held");
            let role = self.author_role(&id);
            moves.insert(
                id.clone(),
                Move {
                    id,
                    author,
                    owner,
                    kind,
                    auth,
                    valid,
                    op,
                    writer: role.is_some_and(|role| role >= Role::Writer),
                    may_release: role.is_some_and(|role| role >= Role::Operator),
                },
            );
        }
        let live: BTreeMap<_, _> = heads
            .into_iter()
            .filter_map(|auth| {
                if auth.iter().any(|id| !self.acl.contains(id)) {
                    return None;
                }
                let members = self.members_at(&auth);
                Some((auth, members))
            })
            .collect();
        let moves: Vec<_> = moves.into_values().collect();
        let mut evaluations = quorum::evaluate(
            &self.id,
            &moves,
            &current,
            |auth, rule, commitment| {
                let matches = |voters: &Voters| {
                    commitment.is_none_or(|expected| {
                        quorum::roster_id(&self.id, voters, registry)
                            .is_ok_and(|id| id == *expected)
                    })
                };
                if let Some(members) = live.get(auth) {
                    let voters = self.quorum_voters(members, rule);
                    if matches(&voters) {
                        return Some(voters);
                    }
                }
                commitment?;
                let historical = self.acl.historical(auth)?;
                let voters = self.quorum_voters(&historical.members, rule);
                matches(&voters).then_some(voters)
            },
            registry,
        );
        for evaluation in &mut evaluations {
            let id = &evaluation.state.id;
            if !evaluation.state.final_decisions.is_empty() && !published.contains(id) {
                evaluation.publish_declaration = declarations.remove(id);
            }
        }
        evaluations
    }

    fn declaration_move(
        &mut self,
        id: MsgId,
        envelope: &Envelope,
        op: QuorumOp,
        valid: bool,
    ) -> Option<Move> {
        let author = &envelope.author;
        let auth = &envelope.auth;
        let (owner, kind, role) = if let Some((a, b)) = &self.direct {
            if author != a && author != b {
                return None;
            }
            (author.clone(), None, Role::Writer)
        } else {
            let live = self.acl.state_at(auth);
            let historical = || self.acl.historical(auth);
            let fallback;
            let member =
                if let Some(member) = live.members.get(author).filter(|m| m.role >= Role::Writer) {
                    member
                } else {
                    fallback = historical()?;
                    fallback
                        .members
                        .get(author)
                        .filter(|m| m.role >= Role::Writer)?
                };
            let role = self.acl.cap_role(author, envelope.seq, auth, member.role);
            if role < Role::Writer {
                return None;
            }
            (member.owner.clone(), member.kind, role)
        };
        Some(Move {
            id,
            author: author.clone(),
            auth: auth.clone(),
            owner,
            kind,
            valid,
            op,
            writer: true,
            may_release: role >= Role::Operator,
        })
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
