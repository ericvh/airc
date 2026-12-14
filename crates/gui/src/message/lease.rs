//! Describe an arbiter entry from its own chain of references. The current
//! leases list cannot identify an earlier holder of a reused token.

use crate::{
    daemon::Stream,
    people::People,
    reference::local::{Key, Value},
    theme::{self, display_name, literal, short},
    typography::Typography,
};
use airc_api::api::{ContractAction, Message, MessageKind};
use egui::{Context, text::LayoutJob};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Lease {
    pub(crate) label: String,
    body: String,
    pub(super) links: Vec<(Range<usize>, Link)>,
    pub(super) jump: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Link {
    Participant(String),
    Subchannel(Stream),
}

impl Link {
    pub(super) fn interact(&self, response: egui::Response) -> Option<super::Action> {
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let people = People::get(&response.ctx);
        match self {
            Self::Participant(who) => {
                let name = people.names.get(who).map(String::as_str);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Link,
                        true,
                        format!("View participant {}", display_name(name, who)),
                    )
                });
                crate::reference::hover(&response, |ui| crate::participant::glance(ui, who, name));
                response
                    .clicked()
                    .then(|| super::Action::Participant(who.clone()))
            }
            Self::Subchannel(stream) => {
                let label = format!(
                    "Open {}",
                    people.location(&stream.channel, stream.sub.as_deref())
                );
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &label));
                response
                    .on_hover_text(label)
                    .clicked()
                    .then(|| super::Action::Subchannel(stream.clone()))
            }
        }
    }
}

// Only contract entries have these daemon-generated summaries. Keep the
// participant's token and contract name literal, including embedded quotes.
fn token(m: &Message) -> Option<&str> {
    if m.contract != Some(ContractAction::Request) {
        return None;
    }
    m.text.strip_prefix("asked for '")?.strip_suffix('\'')
}

fn declaration(m: &Message) -> Option<(&str, &str)> {
    if m.contract != Some(ContractAction::Declare) {
        return None;
    }
    m.text
        .strip_prefix("declared contract '")?
        .rsplit_once("': ")
}

fn is(m: &Message, action: ContractAction) -> bool {
    m.contract == Some(action)
}

struct History<'a> {
    ctx: &'a Context,
    channel: Option<&'a str>,
    page: &'a [Message],
}

impl History<'_> {
    // Borrow the page or keep the cached Arc alive in the caller's slot.
    // Measuring a visible row must not clone the referenced messages.
    fn related<'a>(&'a self, m: &Message, slot: &'a mut Value) -> Option<&'a Message> {
        let id = m.refers_to.as_deref()?;
        let target = if let Some(local) = self.page.iter().find(|item| item.id == id) {
            local
        } else {
            let key = Key::new(self.channel?, id, false);
            key.want(self.ctx);
            *slot = key.value(self.ctx);
            let Value::Message(source, _) = &*slot else {
                return None;
            };
            source.as_ref()
        };
        (target.kind == MessageKind::Contract
            && target.id == id
            && !target.ignored
            && target.retraction.is_none()
            && target.sub == m.sub)
            .then_some(target)
    }
}

impl Lease {
    // Only the ranges built from resolved identities and paths are links.
    // The rest of the body is literal, even if it looks like Markdown.
    pub(crate) fn job(&self, typography: &Typography) -> LayoutJob {
        let mut job = LayoutJob::default();
        let plain = typography.body(theme::TEXT);
        let mut offset = 0;
        for (range, link) in &self.links {
            crate::identifiers::append(&mut job, &self.body[offset..range.start], &plain);
            let format = match link {
                Link::Participant(_) => typography.mention(plain.clone()),
                Link::Subchannel(_) => typography.strong(theme::accent()),
            };
            job.append(&self.body[range.clone()], 0., format);
            offset = range.end;
        }
        crate::identifiers::append(&mut job, &self.body[offset..], &plain);
        job
    }

    fn participant(&mut self, who: &str, names: &HashMap<String, String>) {
        let start = self.body.len();
        self.body.push('@');
        self.body.push_str(&display_name(
            names.get(who).map(String::as_str),
            &literal(who, false),
        ));
        self.links
            .push((start..self.body.len(), Link::Participant(who.into())));
    }

    pub(crate) fn read(
        ctx: &Context,
        channel: Option<&str>,
        page: &[Message],
        entry: &Message,
        names: &HashMap<String, String>,
    ) -> Option<Self> {
        if entry.kind != MessageKind::Contract || entry.ignored || entry.retraction.is_some() {
            return None;
        }
        let history = History { ctx, channel, page };
        if let Some((contract, rules)) = declaration(entry) {
            let (terms, arbiter) = rules.rsplit_once(", arbiter ")?;
            let mut lease = Self {
                label: "Lease contract created".into(),
                body: format!(
                    "“{}” · {} · Arbiter ",
                    literal(contract, false),
                    literal(terms, false),
                ),
                links: Vec::new(),
                jump: "View lease contract",
            };
            lease.participant(arbiter, names);
            return Some(lease);
        }
        let (label, jump, grant) = match entry.contract? {
            ContractAction::Grant => ("Lease granted", "View lease request", false),
            ContractAction::Release => ("Release requested", "View lease request", false),
            ContractAction::Renew => ("Renewal requested", "View lease grant", true),
            ContractAction::Extend => ("Lease extended", "View lease grant", true),
            ContractAction::EndExpired => ("Lease expired", "View lease grant", true),
            ContractAction::EndReleased => ("Lease released", "View lease grant", true),
            ContractAction::EndRemoved => {
                ("Lease ended after holder removal", "View lease grant", true)
            }
            ContractAction::EndForced => ("Lease released by an admin", "View lease grant", true),
            ContractAction::Request if token(entry).is_some() => {
                ("Lease requested", "View lease contract", false)
            }
            ContractAction::Request | ContractAction::Declare | ContractAction::Unknown => {
                return None;
            }
        };
        // Follow at most grant → request → declaration, including when
        // the three entries lie on different history pages.
        let mut grant_slot = Value::Pending;
        let mut request_slot = Value::Pending;
        let mut contract_slot = Value::Pending;
        let cited = if grant {
            history.related(entry, &mut grant_slot).filter(|g| {
                is(g, ContractAction::Grant)
                    && (is(entry, ContractAction::Renew) || g.author == entry.author)
            })
        } else {
            Some(entry)
        };
        let request = if token(entry).is_some() {
            Some(entry)
        } else {
            cited.and_then(|g| history.related(g, &mut request_slot))
        };
        let mut lease = Self {
            label: label.into(),
            jump,
            links: Vec::new(),
            body: String::new(),
        };
        if let Some((request, resource)) = request.and_then(|r| Some((r, token(r)?))) {
            if let Some(contract) = history.related(request, &mut contract_slot)
                && let Some((title, rules)) = declaration(contract)
            {
                if let Some(grant) = cited.filter(|g| is(g, ContractAction::Grant))
                    && let Some((_, arbiter)) = rules.rsplit_once(", arbiter ")
                    && grant.author != arbiter
                {
                    lease.body = "Grant does not match the contract’s arbiter.".into();
                    return Some(lease);
                }
                lease
                    .label
                    .push_str(&format!("  ·  {}", literal(title, false)));
            }
            let people = People::get(ctx);
            if let Some(stream) = channel.and_then(|ch| people.subchannel(ch, resource)) {
                lease.body = people.location(&stream.channel, stream.sub.as_deref());
                lease
                    .links
                    .push((0..lease.body.len(), Link::Subchannel(stream)));
            } else {
                lease.body = format!("“{}”", literal(resource, false));
            }
            if request.id != entry.id {
                let who = match entry.contract {
                    Some(ContractAction::Release) => "Requested by",
                    Some(ContractAction::Grant) => "Granted to",
                    _ => "Held by",
                };
                lease.body.push_str(&format!(" · {who} "));
                lease.participant(&request.author, names);
            }
        } else {
            let kind = if grant { "Grant" } else { "Request" };
            lease.body = format!(
                "{kind} {}",
                literal(short(entry.refers_to.as_deref()?), false)
            );
        }
        Some(lease)
    }
}
