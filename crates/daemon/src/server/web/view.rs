//! Plaintext projection of a single admitted reader's stream.
use super::*;
use airc_node::{Item, Node};
use airc_proto::{Body, Content, IdemKey};
use airc_web::{Chat, OUTPUT, Page};

fn stream(sub: Option<&str>) -> Option<Option<MsgId>> {
    match sub {
        Some(token) => Some(Some(text::parse_message(token)?)),
        None => Some(None),
    }
}

fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if text::acts(c) && c != '\n' && c != '\t' {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

fn target(node: &mut Node, l: &Login, id: &MsgId) -> Option<Item> {
    let (sub, pos) = node.message_position(&l.helper, &l.group, id).ok()??;
    let item = node
        .read_in(&l.helper, &l.group, sub.as_ref(), pos.checked_sub(1)?, 1)
        .ok()?
        .pop()?;
    (item.id == *id && matches!(item.body, Body::Chat { .. })).then_some(item)
}

fn project(node: &mut Node, l: &Login, item: Item) -> Option<Chat> {
    let Body::Chat { content, reply_to } = item.body else {
        return None;
    };
    let reply = reply_to.and_then(|id| {
        let Body::Chat { content, .. } = target(node, l, &id)?.body else {
            return None;
        };
        Some((
            text::message(&id),
            visible(&content.text.chars().take(120).collect::<String>()),
        ))
    });
    Some(Chat {
        id: text::message(&item.id),
        author: text::identity(&item.envelope.author),
        at_ms: item.envelope.timestamp_ms,
        text: visible(&content.text),
        sub: item.envelope.sub.as_ref().map(text::message),
        reply,
    })
}

impl Core {
    pub(super) fn page(
        &mut self,
        id: &LoginId,
        before: Option<&str>,
        sub: Option<&str>,
    ) -> Option<Page> {
        self.browser_status(id, now())?;
        let l = self.web.logins.get(id)?;
        let sub = stream(sub)?;
        let mut anchor = None;
        if let Some(token) = before {
            let item = target(&mut self.node, l, &text::parse_message(token)?)?;
            if item.envelope.sub != sub {
                return None;
            }
            anchor = Some(item.position);
        }
        let mut messages = Vec::new();
        let mut used = 512;
        let mut more = false;
        'page: loop {
            let items = self
                .node
                .read_before(&l.helper, &l.group, sub.as_ref(), anchor, 32)
                .ok()?;
            if items.is_empty() {
                break;
            }
            for item in items {
                anchor = Some(item.position);
                let Some(chat) = project(&mut self.node, l, item) else {
                    continue;
                };
                used += serde_json::to_vec(&chat).ok()?.len() + 1;
                if messages.len() == 50 || used > OUTPUT {
                    if messages.is_empty() {
                        return None;
                    }
                    more = true;
                    break 'page;
                }
                messages.push(chat);
            }
            if now() >= l.expires_ms {
                return None;
            }
        }
        messages.reverse();
        let suite = self.node.registry().get(l.helper.suite).ok()?;
        let bytes = serde_json::to_vec(&(before, sub, &messages, more)).ok()?;
        let digest = suite.hash(&[b"airc/web-page/v1", id, &bytes]);
        Some(Page {
            cursor: text::hex(digest.bytes.as_slice()),
            messages,
            more,
        })
    }
}

impl Shared {
    pub(super) fn post(
        &self,
        id: &LoginId,
        body: String,
        retry: LoginId,
        reply: Option<String>,
        sub: Option<String>,
    ) -> Option<()> {
        let mut core = self.core();
        let sub = stream(sub.as_deref())?;
        let l = core.web.logins.get(id)?.clone();
        let reply_to = if let Some(reply) = reply {
            let item = target(&mut core.node, &l, &text::parse_message(&reply)?)?;
            if item.envelope.sub != sub {
                return None;
            }
            Some(item.id)
        } else {
            None
        };
        let digest =
            core.node
                .registry()
                .get(l.helper.suite)
                .ok()?
                .hash(&[b"airc/web-send/v1", id, &retry]);
        let key = IdemKey(digest.bytes.get(..16)?.try_into().ok()?);
        let body = Body::Chat {
            content: Content::text(body),
            reply_to,
        };
        let at = now();
        if !core.browser_status(id, at)?.writer {
            return None;
        }
        core.node
            .author_in(&l.helper, &l.group, sub.as_ref(), body, Some(key), at)
            .ok()?;
        core.signing_due = true;
        self.commit_web(&mut core).ok()?;
        Some(())
    }
}
