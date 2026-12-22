//! Sponsored mailbox registration and bulk membership revocation requests.

use std::collections::BTreeSet;

use airc_net::{PeerAddr, PeerId};
use airc_proto::MailboxAddress;
use serde_json::{Value, json};

use super::{Shared, api, channel, idem, identity_arg, now, result, text};

/// As many addresses as a registration can carry. A machine with several
/// interfaces prints more, and this daemon keeps them all as routes.
fn first<T: Clone>(addresses: &[T]) -> Vec<T> {
    let count = addresses
        .len()
        .min(airc_proto::limits::MAX_MAILBOX_ADDRESSES);
    addresses[..count].to_vec()
}

impl Shared {
    pub(super) fn handle_mailbox_register(
        &self,
        api::op::MailboxRegister { channel, addr, key }: api::op::MailboxRegister,
    ) -> Result<Value, api::Error> {
        self.mailbox_register(&channel, &addr, key.as_deref())
    }

    pub(super) fn handle_mailbox_list(&self) -> Result<Value, api::Error> {
        self.mailbox_list()
    }

    pub(super) fn handle_mailbox_retry(
        &self,
        api::op::MailboxRetry { channel, addr }: api::op::MailboxRetry,
    ) -> Result<Value, api::Error> {
        self.mailbox_retry(&channel, &addr)
    }

    pub(super) fn handle_push_register(
        &self,
        api::op::PushRegister { handle }: api::op::PushRegister,
    ) -> Result<Value, api::Error> {
        if handle
            .as_deref()
            .is_some_and(|handle| !airc_proto::PushRegistration::valid_handle(handle))
        {
            return Err(api::Error::argument("push handle"));
        }
        let mut core = self.core();
        let muted = self.muted_channels(&core);
        core.node.set_push(handle, muted);
        Ok(json!({}))
    }

    pub(super) fn handle_channel_revoke_plan(
        &self,
        api::op::ChannelRevokePlan { identity }: api::op::ChannelRevokePlan,
    ) -> Result<Value, api::Error> {
        self.channel_revoke_plan(&identity)
    }

    pub(super) fn handle_channel_revoke_batch(
        &self,
        api::op::ChannelRevokeBatch { identity, targets }: api::op::ChannelRevokeBatch,
    ) -> Result<Value, api::Error> {
        self.channel_revoke_batch(&identity, targets)
    }

    fn mailbox_retry(&self, token: &str, addr: &str) -> Result<Value, api::Error> {
        let channel = channel(token)?;
        let endpoint = text::parse_peer_addr(addr)
            .ok_or_else(|| api::Error::argument("mailbox address"))?
            .peer;
        let mut core = self.core();
        if !core.node.sponsors_mailbox(&self.me, &channel, &endpoint) {
            return Err(api::Error::argument("active mailbox sponsorship required"));
        }
        self.transport.retry_peer(&endpoint);
        core.node
            .set_mailbox_peer_keys(self.transport.proven_peer_keys());
        self.request_sync(&mut core, &endpoint, now())
            .map_err(super::node_error)?;
        Ok(json!({}))
    }

    fn mailbox_register(
        &self,
        token: &str,
        addr: &str,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let addr =
            text::parse_peer_addr(addr).ok_or_else(|| api::Error::argument("mailbox address"))?;
        addr.validate()
            .map_err(|_| api::Error::argument("mailbox address"))?;
        let address = key
            .map(|key| {
                let peer_auth_key = text::parse_peer_auth_key(key)
                    .ok_or_else(|| api::Error::argument("mailbox peer authentication key"))?;
                Ok::<_, api::Error>(MailboxAddress {
                    peer_auth_key,
                    relays: first(&addr.relays),
                    direct: first(&addr.direct),
                })
            })
            .transpose()?;
        let mut core = self.core();
        core.node
            .register_mailbox(&self.me, &id, &addr.peer, address)
            .map_err(super::node_error)?;
        if key.is_some() {
            self.transport
                .add_peer(&addr)
                .map_err(api::Error::internal)?;
        }
        Ok(json!({}))
    }

    fn mailbox_list(&self) -> Result<Value, api::Error> {
        let mut core = self.core();
        let registrations = core
            .node
            .mailbox_registrations()
            .into_iter()
            .filter_map(|status| {
                let entry = status.registration;
                let members = core.node.members(&entry.channel).ok()?;
                let ours = members.get(&self.me)?;
                let endpoint = PeerId(entry.endpoint);
                let can_manage = status.active && entry.sponsor == self.me;
                let connected = self.transport.peer_connection(&endpoint).is_some();
                let key = entry
                    .address
                    .as_ref()
                    .filter(|_| can_manage)
                    .map(|address| address.peer_auth_key.to_string());
                let statistics = status.report.filter(|_| can_manage).map(|report| {
                    let stale = !connected
                        || now().saturating_sub(report.reported_ms) > 20_000
                        || entry.address.as_ref().is_none_or(|address| {
                            self.transport.proven_peer_key(&endpoint).as_ref()
                                != Some(&address.peer_auth_key)
                        });
                    let stats = report.statistics;
                    api::MailboxStatistics {
                        reported_ms: report.reported_ms,
                        stale,
                        last_sync_ms: stats.last_sync_ms,
                        retained_envelopes: stats.retained_envelopes,
                        ciphertext_bytes: stats.ciphertext_bytes,
                        received_envelopes: stats.received_envelopes,
                        offered_envelopes: stats.offered_envelopes,
                        stalled: stats.stalled,
                    }
                });
                let (relays, direct) = entry
                    .address
                    .map_or_default(|address| (address.relays, address.direct));
                let addr = text::peer_addr(&PeerAddr {
                    peer: endpoint.clone(),
                    relays,
                    direct,
                });
                Some(api::MailboxRegistration {
                    channel: text::channel(&entry.channel),
                    channel_name: self.channel_name(&mut core, &entry.channel),
                    sponsor: text::identity(&entry.sponsor),
                    sponsor_name: core
                        .node
                        .latest_card(&self.me, &entry.channel, &entry.sponsor)
                        .ok()
                        .flatten()
                        .map(|card| card.display_name),
                    endpoint: text::peer(&endpoint),
                    addr,
                    active: status.active,
                    connected,
                    can_revoke: ours.role == airc_proto::Role::Admin,
                    can_manage,
                    key,
                    statistics,
                })
            })
            .collect();
        result(api::MailboxRegistrations { registrations })
    }

    fn channel_revoke_plan(&self, identity: &str) -> Result<Value, api::Error> {
        let subject = identity_arg(identity, "identity")?;
        let mut core = self.core();
        let targets = core
            .node
            .creator_memberships(&self.me, &subject)
            .into_iter()
            .map(
                |(id, admission, permanent)| api::MembershipRevocationTarget {
                    channel: text::channel(&id),
                    name: self.channel_name(&mut core, &id),
                    admission: text::message(&admission),
                    permanent,
                },
            )
            .collect();
        result(api::MembershipRevocationPlan { targets })
    }

    fn channel_revoke_batch(
        &self,
        identity: &str,
        targets: Vec<api::MembershipRevocationTarget>,
    ) -> Result<Value, api::Error> {
        let subject = identity_arg(identity, "identity")?;
        let mut core = self.core();
        let mut seen = BTreeSet::new();
        // Parse every target before the first mutation.
        let parsed = targets
            .iter()
            .map(|target| {
                let channel = channel(&target.channel)?;
                if !seen.insert(channel.clone()) {
                    return Err(api::Error::argument(
                        "duplicate channel in membership revocation",
                    ));
                }
                let admission = text::parse_message(&target.admission)
                    .ok_or_else(|| api::Error::argument("admission"))?;
                Ok((channel, admission, idem(None)?))
            })
            .collect::<Result<Vec<_>, api::Error>>()?;
        let results = parsed.into_iter().map(|(channel, admission, key)| {
            let revoked = core.node.revoke_creator_membership(&self.me, &channel, &subject, &admission, key, now());
            let (id, reason) = match revoked {
                Ok(Some(id)) => (Some(text::message(&id)), None),
                Ok(None) => (None, Some("The admission changed, is permanent, or is outside the creator seat's authority.".to_owned())),
                Err(error) => (None, Some(error.to_string())),
            };
            api::MembershipRevocation { channel: text::channel(&channel), id, reason }
        }).collect();
        result(api::MembershipRevocations { results })
    }
}
