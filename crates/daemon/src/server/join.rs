//! Local, token-free progress for invitation joins.

use std::collections::{BTreeMap, BTreeSet};

use airc_net::PeerId;
use airc_proto::{ChannelId, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Core, Shared, api, compact, now, text};
use crate::state::{self, Journal, Paths, Saved};

pub(super) const KEY: &[u8] = b"join-observations/v1";
const MAX_OBSERVATIONS: usize = 128;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct State(BTreeMap<ChannelId, Observation>);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Observation {
    recorded_ms: u64,
    expires_ms: u64,
    source: Source,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Source {
    Legacy { issuer: Vec<u8> },
    Compact { stage: CompactStage },
}

/// Stable journal codes for compact observations. The API may add stages
/// independently of this record.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct CompactStage(u8);

impl CompactStage {
    pub(super) const CONTACTING_ISSUER: Self = Self(0);
    pub(super) const AWAITING_GRANT: Self = Self(1);
    pub(super) const ISSUER_AUTHENTICATION_FAILED: Self = Self(2);
    pub(super) const ROUTE_APPROVAL_REQUIRED: Self = Self(3);
    pub(super) const EXCHANGE_INCOMPLETE: Self = Self(4);
    pub(super) const INVITATION_REQUIRED: Self = Self(5);

    fn as_api(self) -> api::JoinStage {
        use api::JoinStage;
        match self {
            Self::CONTACTING_ISSUER => JoinStage::ContactingIssuer,
            Self::AWAITING_GRANT => JoinStage::AwaitingGrant,
            Self::ISSUER_AUTHENTICATION_FAILED => JoinStage::IssuerAuthenticationFailed,
            Self::ROUTE_APPROVAL_REQUIRED => JoinStage::RouteApprovalRequired,
            Self::EXCHANGE_INCOMPLETE => JoinStage::ExchangeIncomplete,
            Self::INVITATION_REQUIRED => JoinStage::InvitationRequired,
            _ => JoinStage::Unknown,
        }
    }
}

impl State {
    pub(super) fn load(journal: &Journal, paths: &Paths) -> Result<Self, state::Error> {
        Self::decode(journal.private(KEY)?, paths)
    }

    fn decode(bytes: Option<Vec<u8>>, paths: &Paths) -> Result<Self, state::Error> {
        bytes.map_or_else(
            || Ok(Self::default()),
            |bytes| decode_strict(&bytes).map_err(|_| state::Error::Malformed(paths.journal())),
        )
    }

    pub(super) fn stopped_reclamation_pending(
        paths: &Paths,
        deleted: &BTreeSet<ChannelId>,
    ) -> Result<bool, state::Error> {
        if deleted.is_empty() {
            return Ok(false);
        }
        let state = Self::decode(airc_store::read_private(&paths.journal(), KEY)?, paths)?;
        Ok(state.channels().any(|channel| deleted.contains(channel)))
    }

    /// The tombstone is durable before the driver removes join progress.
    pub(super) fn reclaim_deleted(
        &mut self,
        deleted: &BTreeSet<ChannelId>,
        journal: &mut Journal,
        paths: &Paths,
    ) -> Result<(), state::Error> {
        let before = self.0.len();
        self.0.retain(|channel, _| !deleted.contains(channel));
        if self.0.len() != before {
            journal.replace_private_for_purge(KEY, &self.encode(paths)?)?;
        }
        Ok(())
    }

    pub(super) fn store(&self, journal: &mut Journal, paths: &Paths) -> Result<(), state::Error> {
        let bytes = self.encode(paths)?;
        journal.append_with_private(&[], Some(airc_store::Change::Put(KEY, &bytes)))
    }

    pub(super) fn encode(&self, paths: &Paths) -> Result<Vec<u8>, state::Error> {
        encode(self).map_err(|_| state::Error::Malformed(paths.journal()))
    }

    /// Earlier builds have retry credentials but no separate observations.
    pub(super) fn seed(&mut self, saved: &Saved, compact: &compact::State, at: u64) -> bool {
        let mut changed = false;
        for (channel, expires_ms) in compact.pending_channels() {
            if !self.0.contains_key(channel) {
                self.insert(
                    channel,
                    expires_ms,
                    Source::Compact {
                        stage: CompactStage::CONTACTING_ISSUER,
                    },
                    at,
                );
                changed = true;
            }
        }
        for invitation in saved
            .joins
            .iter()
            .rev()
            .filter_map(|token| text::parse_invite(token))
        {
            if self.0.len() == MAX_OBSERVATIONS {
                break;
            }
            if !self.0.contains_key(&invitation.channel) {
                self.insert(
                    &invitation.channel,
                    invitation.expires_ms,
                    Source::Legacy {
                        issuer: invitation.addr.peer.0,
                    },
                    at,
                );
                changed = true;
            }
        }
        changed
    }

    fn insert(&mut self, channel: &ChannelId, expires_ms: u64, source: Source, at: u64) {
        if self.0.len() == MAX_OBSERVATIONS && !self.0.contains_key(channel) {
            let oldest = self
                .0
                .iter()
                .min_by_key(|(_, state)| state.recorded_ms)
                .map(|(id, _)| id.clone())
                .expect("an observation exists");
            self.0.remove(&oldest);
        }
        self.0.insert(
            channel.clone(),
            Observation {
                recorded_ms: at,
                expires_ms,
                source,
            },
        );
    }

    pub(super) fn channels(&self) -> impl Iterator<Item = &ChannelId> {
        self.0.keys()
    }

    pub(super) fn observe_compact(
        &self,
        channel: &ChannelId,
        expires_ms: u64,
        stage: CompactStage,
    ) -> Option<Self> {
        let source = Source::Compact { stage };
        if self
            .0
            .get(channel)
            .is_some_and(|held| held.expires_ms == expires_ms && held.source == source)
        {
            return None;
        }
        let mut state = self.clone();
        state.insert(channel, expires_ms, source, now());
        Some(state)
    }

    pub(super) fn update_compact(
        &self,
        channel: &ChannelId,
        expires_ms: u64,
        stage: CompactStage,
    ) -> Option<Self> {
        if self.0.get(channel).is_some_and(|held| {
            held.expires_ms != expires_ms || matches!(held.source, Source::Legacy { .. })
        }) {
            // Another invitation was submitted while this exchange was running.
            return None;
        }
        self.observe_compact(channel, expires_ms, stage)
    }
}

impl Shared {
    pub(super) fn observe_full_join(
        &self,
        core: &mut Core,
        channel: &ChannelId,
        issuer: &PeerId,
        expires_ms: u64,
    ) -> Result<(), api::Error> {
        let mut state = core.join_observations.clone();
        state.insert(
            channel,
            expires_ms,
            Source::Legacy {
                issuer: issuer.0.clone(),
            },
            now(),
        );
        self.commit_join_observations(core, state)
    }

    pub(super) fn join_stage(&self, core: &Core, channel: &ChannelId) -> Option<api::JoinStage> {
        use api::JoinStage;

        if self.me != self.main {
            return None;
        }
        let observation = core.join_observations.0.get(channel)?;
        if matches!(
            observation.source,
            Source::Compact {
                stage: CompactStage::AWAITING_GRANT,
            }
        ) {
            // The issuer has acknowledged its durable grant. Replication has
            // no invitation lifetime.
            return Some(JoinStage::AwaitingGrant);
        }
        if observation.expires_ms <= now() {
            return Some(JoinStage::Expired);
        }
        Some(match &observation.source {
            Source::Legacy { issuer } => {
                let (active, contact) = self.transport.peer_state(&PeerId(issuer.clone()));
                if active.is_some() {
                    JoinStage::AwaitingGrant
                } else if contact.authentication_failed {
                    JoinStage::IssuerAuthenticationFailed
                } else if contact.failing_since_ms.is_some() {
                    JoinStage::IssuerUnreachable
                } else {
                    JoinStage::ContactingIssuer
                }
            }
            Source::Compact { stage } => match core.compact.pending_resume(channel) {
                Some(false) => JoinStage::ResumeRequired,
                Some(true) => stage.as_api(),
                None => JoinStage::InvitationRequired,
            },
        })
    }

    /// Forgets completed joins once admission has reached the local replica.
    pub(super) fn forget_join_observations(&self, core: &mut Core) {
        if core.join_observations.0.is_empty() || core.journal_failed {
            return;
        }
        let mut state = core.join_observations.clone();
        state
            .0
            .retain(|channel, _| !core.node.has_member(channel, &self.main));
        let _ = self.commit_join_observations(core, state);
    }

    pub(super) fn commit_join_observations(
        &self,
        core: &mut Core,
        state: State,
    ) -> Result<(), api::Error> {
        if state == core.join_observations {
            return Ok(());
        }
        if core.journal_failed {
            return Err(compact::journal_unavailable());
        }
        if let Err(error) = state.store(&mut core.journal, &self.paths) {
            tracing::error!(%error, "join observations could not be written; stopping");
            self.fail_journal(core);
            return Err(compact::journal_unavailable());
        }
        core.join_observations = state;
        self.touch();
        Ok(())
    }
}
