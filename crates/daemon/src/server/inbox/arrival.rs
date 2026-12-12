//! Short-lived observations of committed envelopes. Inbox invalidations alone
//! cannot distinguish a new mention from an unmute or a cursor moving back.

use std::time::{Duration, Instant};

use airc_crypto::PublicKey;
use airc_proto::{ChannelId, MsgId};
use serde_json::Value;

use super::super::{channel, idem, identity_arg};
use super::{Core, REVISION_PREFIX, Shared, api, reference, result, text};

const LIFETIME: Duration = Duration::from_secs(120);
const PER_READER: usize = 8;
const TOTAL: usize = 128;

#[derive(Default)]
pub(in crate::server) struct Arrivals(Vec<Route>);

struct Route {
    reader: PublicKey,
    channel: ChannelId,
    author: PublicKey,
    held: usize,
    expires: Instant,
    epoch: String,
    sequence: u64,
    latest: Option<MsgId>,
}

impl Arrivals {
    pub(in crate::server) fn forget(&mut self, reader: &PublicKey) {
        self.0.retain(|route| route.reader != *reader);
    }

    fn observe(
        &mut self,
        reader: &PublicKey,
        channel: ChannelId,
        author: PublicKey,
        held: usize,
    ) -> Result<usize, api::Error> {
        let now = Instant::now();
        self.0.retain(|route| route.expires > now);
        if let Some(index) = self.0.iter().position(|route| {
            route.reader == *reader && route.channel == channel && route.author == author
        }) {
            self.0[index].expires = now + LIFETIME;
            return Ok(index);
        }
        if self.0.len() >= TOTAL
            || self
                .0
                .iter()
                .filter(|route| route.reader == *reader)
                .count()
                >= PER_READER
        {
            return Err(api::Error::retryable("busy", "too many inbox observations"));
        }
        self.0.push(Route {
            reader: reader.clone(),
            channel,
            author,
            held,
            expires: now + LIFETIME,
            epoch: text::hex(&idem(None)?.0),
            sequence: 0,
            latest: None,
        });
        Ok(self.0.len() - 1)
    }
}

impl Shared {
    pub(super) fn inbox_arrival(&self, token: &str, sender: &str) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let author = identity_arg(sender, "author")?;
        let mut core = self.core();
        let mutes = self.inbox_mutes(&core);
        let channels = self.inbox_channels(&mut core, &mutes)?;
        if author == self.me
            || !core.node.has_member(&id, &self.me)
            || !core.node.has_member(&id, &author)
        {
            return Err(api::Error::argument("inbox channel or author"));
        }
        let revision = self.inbox_revision(&mut core, &channels, &mutes);
        let held = core.node.held(&id);
        let index = core.arrivals.observe(&self.me, id, author, held)?;
        let mut arrivals = std::mem::take(&mut core.arrivals);
        let route = &mut arrivals.0[index];
        let entry = self.recheck_route(&mut core, route);
        core.arrivals = arrivals;
        let route = &core.arrivals.0[index];
        result(api::InboxArrival {
            identity: text::identity(&self.me),
            owner: text::identity(&self.acting(&core)?.owner),
            author: text::identity(&route.author),
            channel: text::channel(&route.channel),
            epoch: route.epoch.clone(),
            sequence: route.sequence,
            entry,
            revision: format!("{REVISION_PREFIX}{revision:016x}"),
        })
    }

    fn eligible(&self, core: &mut Core, route: &Route, target: &MsgId) -> Option<api::InboxEntry> {
        let item = core
            .node
            .unread_addressed_item(&self.me, &route.channel, target)
            .ok()??;
        if item.envelope.author != route.author
            || self.ignores_item(core, &item)
            || self
                .inbox_mutes(core)
                .get(&route.channel)
                .is_some_and(|rules| rules.mutes_item(&item))
        {
            return None;
        }
        Some(reference(&text::channel(&route.channel), &item))
    }

    fn recheck_route(&self, core: &mut Core, route: &mut Route) -> Option<api::InboxEntry> {
        let entry = self.eligible(core, route, route.latest.as_ref()?);
        if entry.is_none() {
            route.latest = None;
        }
        entry
    }

    // Discard pending signals immediately. Undoing a mute or an ack between
    // observations must never resurrect a signal.
    pub(in crate::server) fn recheck_arrivals(&self, core: &mut Core) {
        let mut arrivals = std::mem::take(&mut core.arrivals);
        for route in &mut arrivals.0 {
            if route.reader == self.me {
                self.recheck_route(core, route);
            }
        }
        core.arrivals = arrivals;
    }

    pub(in crate::server) fn record_arrivals(&self, core: &mut Core, ids: &[(ChannelId, MsgId)]) {
        if ids.is_empty() || core.arrivals.0.is_empty() {
            return;
        }
        let mut arrivals = std::mem::take(&mut core.arrivals);
        let now = Instant::now();
        arrivals.0.retain(|route| route.expires > now);
        for route in &mut arrivals.0 {
            let reader = Shared {
                me: route.reader.clone(),
                inner: self.inner.clone(),
            };
            for (id, target) in ids.iter().rev() {
                if id == &route.channel
                    && core
                        .node
                        .arrived_from_since(id, target, &route.author, route.held)
                    && reader.eligible(core, route, target).is_some()
                {
                    route.latest = Some(target.clone());
                    route.sequence += 1;
                    break;
                }
            }
            // A later journal batch can restore an old body at the same index.
            route.held = core.node.held(&route.channel);
        }
        core.arrivals = arrivals;
    }
}
