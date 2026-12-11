//! Resolve the guide from held encrypted control entries.

use airc_crypto::{PublicKey, Registry};
use airc_proto::{Body, Chain, ChannelChange, FORGE_ENVELOPE_VERSION, MsgId, Role, SubOp};

use super::{Channel, Reject};
use crate::subchannel::latest_guide;

/// One verified guide publication, including an explicit clear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuideRevision {
    /// Signed envelope that selects this revision.
    pub revision: MsgId,
    /// Identity that signed the publication.
    pub author: PublicKey,
    /// Owner accountable for the author at publication.
    pub owner: PublicKey,
    /// Peer-authored Markdown, absent for a clear.
    pub markdown: Option<String>,
}

/// What the replica can establish about its guide for the acting identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelGuide {
    /// Admission, control keys, or relevant control entries have yet to arrive.
    Pending,
    /// No guide revision resolves in the known control history.
    Absent,
    /// The selected publication or clear.
    Revision(GuideRevision),
}

impl Channel {
    pub(crate) fn channel_guide(
        &mut self,
        reader: &PublicKey,
        registry: &Registry,
    ) -> crate::Result<ChannelGuide> {
        if self.is_direct() {
            return Err(airc_proto::Error::Invalid("channel guide in a direct channel").into());
        }
        if self.awaiting_genesis() {
            return Ok(ChannelGuide::Pending);
        }
        let membership = self.acl.current();
        if !membership.members.contains_key(reader) {
            return Err(Reject::NotMember.into());
        }
        if !self.keyring.get(reader).is_some_and(|epochs| {
            epochs
                .values()
                .any(|keys| keys.key(Chain::Control).is_some())
        }) {
            return Ok(ChannelGuide::Pending);
        }

        // An earlier build keeps version-20 ciphertext but does not index
        // an unknown inner operation in its saved announcement views.
        let candidates: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                let envelope = &entry.envelope;
                envelope.version == FORGE_ENVELOPE_VERSION
                    || (membership.admin_history.contains(&envelope.author)
                        && envelope
                            .control_prev
                            .as_ref()
                            .is_some_and(|previous| !self.entries.contains_key(previous)))
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut changes = Vec::new();
        for id in candidates {
            if !self.is_valid(&id) {
                continue;
            }
            let envelope = &self.entries[&id].envelope;
            if membership.admin_history.contains(&envelope.author)
                && envelope
                    .control_prev
                    .as_ref()
                    .is_some_and(|previous| !self.entries.contains_key(previous))
            {
                return Ok(ChannelGuide::Pending);
            }
            if envelope.version != FORGE_ENVELOPE_VERSION
                || self.author_role(&id) != Some(Role::Admin)
            {
                continue;
            }
            let envelope = &self.entries[&id].envelope;
            let Some(sealed) = envelope
                .body
                .sealed()
                .filter(|body| body.chain == Chain::Control)
            else {
                continue;
            };
            if !self.entries[&id].holds_body() || self.sealing_keys(reader, sealed).is_none() {
                return Ok(ChannelGuide::Pending);
            }
            if let Some(Body::Subchannel(SubOp::Channel {
                previous,
                change: ChannelChange::Guide(markdown),
            })) = self.raw_body(reader, &id, registry)
            {
                if previous
                    .as_ref()
                    .is_some_and(|id| !self.entries.contains_key(id))
                {
                    return Ok(ChannelGuide::Pending);
                }
                changes.push((id, previous, markdown));
            }
        }
        let Some((revision, markdown)) = latest_guide(&changes) else {
            return Ok(ChannelGuide::Absent);
        };
        let envelope = self.entries[revision].envelope.clone();
        let (owner, _) = self.principal_for(&envelope, revision);
        Ok(ChannelGuide::Revision(GuideRevision {
            revision: revision.clone(),
            author: envelope.author.clone(),
            owner,
            markdown: markdown.clone(),
        }))
    }
}
