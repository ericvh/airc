//! A seeded channel and named participants for node scenarios.
use super::*;

mod gherkin;
use airc_node::{Policy, RetractionKind};
use airc_proto::Visibility;
use revisions::{edit, item, retract, set_policy};

impl World {
    fn fresh_request(&mut self, peer: &PeerId) -> (&mut Node, IdemKey, u64) {
        let retry = self.fresh();
        let now = self.now_ms;
        (self.node(peer), retry, now)
    }
}

struct Channel {
    world: World,
    id: ChannelId,
    admin: (PeerId, PublicKey),
    participants: BTreeMap<String, (PeerId, PublicKey)>,
    messages: BTreeMap<String, MsgId>,
    helper_admissions: BTreeMap<String, u64>,
}

#[derive(Debug, PartialEq, Eq)]
enum EntryParts {
    Absent,
    HeaderOnly,
    HeaderAndBody,
}

impl Channel {
    fn new(creator: &str, terms: airc_node::ChannelTerms) -> Self {
        Self::new_in(World::new(3507), creator, terms)
    }

    /// A channel of `world`'s suite.
    fn new_in(mut world: World, creator: &str, terms: airc_node::ChannelTerms) -> Self {
        let admin = world.add(creator);
        let id = world
            .node(&admin.0)
            .create_channel_with(&admin.1, "moderated", &[], terms, idem(1), NOW)
            .unwrap();
        Self::from_created(world, id, creator, admin)
    }

    fn from_created(
        world: World,
        id: ChannelId,
        creator: &str,
        admin: (PeerId, PublicKey),
    ) -> Self {
        let participants = BTreeMap::from([(creator.to_owned(), admin.clone())]);
        Self {
            world,
            id,
            admin,
            participants,
            messages: BTreeMap::new(),
            helper_admissions: BTreeMap::new(),
        }
    }

    fn add(&mut self, name: &str) -> (PeerId, PublicKey) {
        assert!(
            !self.participants.contains_key(name),
            "duplicate participant {name}"
        );
        let participant = self.world.add(name);
        self.participants
            .insert(name.to_owned(), participant.clone());
        participant
    }

    fn admit(&mut self, name: &str, role: Role, history: HistoryAccess) {
        let (peer, identity) = self.add(name);
        self.world.grant(
            &self.admin.0,
            &self.admin.1,
            &self.id,
            &identity,
            role,
            history,
        );
        self.world.node(&peer).join(&self.id);
    }

    fn delegate(&mut self, issuer: &str, agent: &str) {
        let (peer, subject) = self.add(agent);
        let now = self.world.now_ms;
        let chain = [Signed::seal(
            &Delegation {
                issuer: self.participants[issuer].1.clone(),
                subject: subject.clone(),
                kind: ParticipantKind::Agent,
                may_delegate: false,
                channels: ChannelScope::Any,
                not_before_ms: now,
                not_after_ms: None,
                sub: false,
            },
            &key(issuer).0,
            &self.world.registry,
        )
        .unwrap()];
        let kem = self.world.kems[&subject].clone();
        let retry = self.world.fresh();
        self.world
            .node(&self.admin.0)
            .grant(
                &self.admin.1,
                &self.id,
                MemberAdmission {
                    subject: &subject,
                    kem_key: &kem,
                    chain: &chain,
                    role: Role::Writer,
                    history: HistoryAccess::Full,
                },
                retry,
                now,
            )
            .unwrap();
        self.world
            .node(&peer)
            .set_delegation(&subject, &chain, now)
            .unwrap();
        self.world.node(&peer).join(&self.id);
    }

    fn send(
        &mut self,
        author: &str,
        text: &str,
        mention: Option<&str>,
        reply_to: Option<&str>,
    ) -> Result<MsgId, Error> {
        self.send_in(author, text, mention, reply_to, None, None)
    }

    /// Writes `texts` as one request, signed as runs (ADR 0090).
    fn send_batch(&mut self, author: &str, texts: &[String]) -> Result<Vec<MsgId>, Error> {
        let (peer, key) = self.participants[author].clone();
        let mut messages = Vec::with_capacity(texts.len());
        let mut now_ms = 0;
        for text in texts {
            assert!(
                !self.messages.contains_key(text),
                "duplicate message label {text:?}"
            );
            let (_, retry, now) = self.world.fresh_request(&peer);
            now_ms = now;
            let body = Body::Chat {
                content: Content::text(text),
                reply_to: None,
            };
            messages.push((body, Some(retry)));
        }
        let ids = self
            .world
            .node(&peer)
            .author_run(&key, &self.id, messages, now_ms)?;
        for (text, id) in texts.iter().zip(&ids) {
            self.messages.insert(text.clone(), id.clone());
        }
        Ok(ids)
    }

    fn send_in(
        &mut self,
        author: &str,
        text: &str,
        mention: Option<&str>,
        reply_to: Option<&str>,
        channel: Option<&ChannelId>,
        sub: Option<&MsgId>,
    ) -> Result<MsgId, Error> {
        assert!(
            !self.messages.contains_key(text),
            "duplicate message label {text:?}"
        );
        let (peer, key) = &self.participants[author];
        let mut content = Content::text(text);
        if let Some(target) = mention {
            content.mentions.push(Mention {
                target: MentionTarget::Identity(self.participants[target].1.clone()),
                span: None,
            });
        }
        let parent = reply_to.map(|name| self.messages[name].clone());
        let (node, retry, now_ms) = self.world.fresh_request(peer);
        let id = node.author_in(
            key,
            channel.unwrap_or(&self.id),
            sub,
            Body::Chat {
                content,
                reply_to: parent,
            },
            Some(retry),
            now_ms,
        )?;
        self.messages.insert(text.to_owned(), id.clone());
        Ok(id)
    }

    #[track_caller]
    fn check_history(
        &mut self,
        reader: &str,
        channel: Option<&ChannelId>,
        sub: Option<&MsgId>,
        after: u64,
        labels: &[&str],
        ordered: bool,
    ) {
        let mut expected: Vec<_> = labels
            .iter()
            .map(|&label| (&self.messages[label], label))
            .collect();
        let (peer, identity) = &self.participants[reader];
        let entries = self
            .world
            .node(peer)
            .read_in(
                identity,
                channel.unwrap_or(&self.id),
                sub,
                after,
                usize::MAX,
            )
            .unwrap();
        let mut actual: Vec<_> = entries
            .iter()
            .filter_map(|entry| match &entry.body {
                Body::Chat { content, .. } => Some((&entry.id, content.text.as_str())),
                _ => None,
            })
            .collect();
        if !ordered {
            actual.sort_unstable();
            expected.sort_unstable();
        }
        assert_eq!(actual, expected, "history for {reader}");
    }

    fn activity(&mut self, reader: &str) -> Vec<airc_node::ActivityEntry> {
        let (peer, key) = &self.participants[reader];
        let now_ms = self.world.now_ms;
        self.world.node(peer).activity_entries(key, now_ms).unwrap()
    }

    fn addressed(&mut self, reader: &str) -> Vec<MsgId> {
        let (peer, key) = &self.participants[reader];
        let node = self.world.node(peer);
        let expected: Vec<_> = node
            .read(key, &self.id, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .filter(|item| item.addressed)
            .map(|item| item.id)
            .collect();
        let indexed: Vec<_> = node
            .read_addressed(key, &self.id, 0, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(indexed, expected, "addressed index for {reader}");
        indexed
    }

    fn rotate(&mut self, former: &str, successor: &str) -> Result<MsgId, Error> {
        let (peer, key) = match self.participants.get(successor) {
            Some(existing) => existing.clone(),
            None => {
                let (peer, key) = self.add(successor);
                self.world.node(&peer).join(&self.id);
                (peer, key)
            }
        };
        let (source, old_key) = &self.participants[former];
        let now = self.world.now_ms;
        let proof = self
            .world
            .node(&peer)
            .rotation_proof(&key, &self.id, old_key, now)
            .unwrap();
        let retry = self.world.fresh();
        self.world
            .node(source)
            .rotate_identity(old_key, &self.id, proof, retry, now)
    }

    fn change_policy(
        &mut self,
        actor: &str,
        change: impl FnOnce(&mut Policy),
    ) -> Result<MsgId, Error> {
        let (peer, key) = &self.participants[actor];
        let mut policy = self
            .world
            .node(peer)
            .channel_policy(&self.id)?
            .unwrap_or_default();
        change(&mut policy);
        set_policy(&mut self.world, peer, key, &self.id, policy)
    }

    fn edit_message(&mut self, author: &str, message: &str, text: &str) -> Result<MsgId, Error> {
        let (peer, key) = &self.participants[author];
        edit(
            &mut self.world,
            peer,
            key,
            &self.id,
            &self.messages[message],
            text,
            Vec::new(),
        )
    }

    #[track_caller]
    fn check_text(&mut self, reader: &str, message: &str, expected: &str) {
        let (peer, key) = &self.participants[reader];
        let entry = item(
            &mut self.world,
            peer,
            key,
            &self.id,
            &self.messages[message],
        )
        .expect("message missing");
        let Body::Chat { content, .. } = entry.body else {
            panic!("expected a chat message for {message:?}")
        };
        assert_eq!(content.text, expected, "{reader} reading {message:?}");
    }

    fn request_retraction(
        &mut self,
        actor: &str,
        target: &MsgId,
        visibility: Visibility,
    ) -> Result<RetractionKind, Error> {
        let (peer, key) = &self.participants[actor];
        retract(&mut self.world, peer, key, &self.id, target, visibility).map(|r| r.kind)
    }

    #[track_caller]
    fn check_entry_parts(
        &mut self,
        peer: &PeerId,
        replica: &str,
        message: &str,
        expected: EntryParts,
    ) {
        let id = &self.messages[message];
        let actual = match self.world.node(peer).export(&self.id, id) {
            None => EntryParts::Absent,
            Some(entry) => {
                let verified = Envelope::open(&entry, &self.world.registry).unwrap();
                assert_eq!(&verified.id, id, "{replica}: ID for {message:?}");
                if verified.envelope.has_body() {
                    EntryParts::HeaderAndBody
                } else {
                    EntryParts::HeaderOnly
                }
            }
        };
        assert_eq!(actual, expected, "{replica}: parts of {message:?}");
    }
}

fn denied() -> Result<RetractionKind, Error> {
    Err(Error::NotRetractable(
        "this identity has no authority to retract the message",
    ))
}
