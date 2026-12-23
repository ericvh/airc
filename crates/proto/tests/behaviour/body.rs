//! The body of a scenario in `body/`: the body the protocol accepts for a
//! kind, the fields a step can set in it, and how the author writes it.
//!
//! A step sets one field to one value. The forms of a value:
//!
//! - The recipients of a key update: a list of identities, or
//!   `named by their fingerprints` or `named by their keys` for the form
//!   that names each of them.
//! - An identity: `the author`, `the successor`, or `identity N`. The
//!   numbered identities are in ascending order of their keys. The suffix
//!   ` of another suite` gives an identity of the other suite.
//! - A reference: `message N`, in ascending order, or any other words. A
//!   key: any words. Words that end in `of another suite` give a
//!   reference or a key of the other suite.
//! - A list of identities or of references, separated by `, `, or `none`.
//! - A channel: `the channel`, `another group channel`,
//!   `a direct channel`, or `a channel of another suite`.
//! - A body that has a count of items has that many different items in
//!   ascending order.
//! - A number: digits, `the shortest`, `the longest`, `the default`, or
//!   `the last` for the limit of the field, or `the` and the name of a
//!   limit in [`limit`], and after either ` + 1` or ` - 1`.
//! - A count, in the steps `it has <count> <items>` and
//!   `its <field> has <count> bytes`: digits, `the most`,
//!   `1 more than the most`, or `the default number of`. [`most`] holds
//!   the limit of each kind of item. No step states the value of a limit.
//! - A text in double quotes.
//!
//! The author writes the body with the public interface. When the author
//! cannot, [`Case::write`] also gives a reader an entry that holds the
//! body, made without the checks of the author, and the reader must
//! refuse it for the same reason.

use std::sync::OnceLock;

use airc_crypto::suites::Classic;
use airc_crypto::suites::insecure::Insecure;
use airc_crypto::{KemPublicKey, PublicKey, SeededEntropy, SuiteId, SymmetricKey};
use airc_proto::migration::MigrationId;
use airc_proto::{
    AclOp, BlobChunk, Body, Card, Chain, ChannelChange, ChannelId, Consistency, Content,
    ContractOp, Decision, Declaration, Dependent, EVIDENCE_BATCH, Electorate, EndReason, EntryRef,
    Envelope, EpochKeys, Error, ForgeLink, ForgeProvider, Genesis, Grant, HistoryAccess, IdemKey,
    KeyBundle, KeyUpdate, Mention, MentionTarget, MsgId, Observer, Outcome, ParticipantKind,
    QuorumClaim, QuorumDeclaration, QuorumKind, QuorumOp, QuorumPosition, QuorumProposal,
    QuorumRequest, QuorumStatement, Reason, ReasonCode, Role, Rotation, Sealed, Signable, Signed,
    Slot, Status, SubChange, SubOp, Threshold, TransportKind, Visibility, Wrap, encode, limits,
    signing_input,
};

/// The suite of the channels of a scenario.
const SUITE: SuiteId = Classic::ID;
/// The other suite.
const OTHER: SuiteId = Insecure::ID;

/// The limit that a value names.
fn limit(name: &str) -> u64 {
    match name {
        "number of pieces of the largest attachment" => {
            u64::try_from(limits::MAX_BLOB_BYTES / limits::BLOB_CHUNK_BYTES).unwrap()
        }
        "shortest lease" => limits::MIN_LEASE_MS,
        "longest lease" => limits::MAX_LEASE_MS,
        "default sub-delegation lifetime" => limits::DEFAULT_SUB_LIFETIME_MS,
        "shortest sub-delegation lifetime" => limits::MIN_SUB_LIFETIME_MS,
        "longest sub-delegation lifetime" => limits::MAX_SUB_LIFETIME_MS,
        "last entry log position" => u64::MAX,
        other => panic!("no limit named {other:?}"),
    }
}

/// The most `items` that a body may have.
fn most(items: &str) -> usize {
    match items {
        "mentions" | "targets" => limits::MAX_MENTIONS,
        "dependents" | "sub-identities" => limits::MAX_SUBS.into(),
        "observers" => limits::MAX_OBSERVERS,
        "recipients" | "witnesses" | "owners" => limits::MAX_WRAPS,
        "statements" => EVIDENCE_BATCH,
        "links" => limits::MAX_CHAIN_LINKS,
        "slots" => limits::MAX_SLOTS.into(),
        "bytes" => limits::BLOB_CHUNK_BYTES,
        "name bytes" | "token bytes" => limits::MAX_NAME_BYTES,
        "text bytes" => limits::MAX_TEXT_BYTES,
        "reason bytes" => limits::MAX_REASON_BYTES,
        "description bytes" => limits::MAX_ABOUT_BYTES,
        "forge address bytes" | "forge repository bytes" => limits::MAX_FORGE_URL_BYTES,
        "guide bytes" => limits::MAX_CHANNEL_GUIDE_BYTES,
        other => panic!("no limit for the number of {other:?}"),
    }
}

/// The number that `value` states. `own` holds the numbers of the body
/// that a value can name, such as `its lease`.
fn number<T: TryFrom<u64>>(value: &str, own: &[(&str, u64)]) -> T {
    let (base, step) = match (value.strip_suffix(" + 1"), value.strip_suffix(" - 1")) {
        (Some(base), _) => (base, 1),
        (_, Some(base)) => (base, -1),
        _ => (value, 0),
    };
    let base = base
        .parse()
        .ok()
        .or_else(|| own.iter().find(|(name, _)| *name == base).map(|own| own.1))
        .unwrap_or_else(|| limit(base.strip_prefix("the ").unwrap_or(base)));
    let number = base
        .checked_add_signed(step)
        .unwrap_or_else(|| panic!("{value:?} is out of range"));
    T::try_from(number)
        .unwrap_or_else(|_| panic!("{value:?} does not fit the field, and the type refuses it"))
}

fn text(value: &str) -> String {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or_else(|| panic!("expected a text in double quotes, got {value:?}"))
        .to_owned()
}

/// The suite that `value` names, and the value without the words that name it.
fn suite(value: &str) -> (&str, SuiteId) {
    match value.strip_suffix(" of another suite") {
        Some(rest) => (rest, OTHER),
        None => (value, SUITE),
    }
}

use super::support::{key as key_pair, registry};

pub(super) fn identity(value: &str) -> PublicKey {
    let (name, suite) = suite(value);
    match name {
        "the author" => key_pair(suite, "author").1,
        "the successor" => key_pair(suite, "successor").1,
        _ => {
            let position: usize = name
                .strip_prefix("identity ")
                .and_then(|position| position.parse().ok())
                .unwrap_or_else(|| panic!("expected an identity, got {value:?}"));
            numbered(suite)[position - 1].clone()
        }
    }
}

/// The numbered identities of `suite`, in ascending order.
fn numbered(suite: SuiteId) -> &'static [PublicKey] {
    static POOLS: [OnceLock<Vec<PublicKey>>; 2] = [OnceLock::new(), OnceLock::new()];
    // The channel suite needs one identity more than the largest list.
    let (pool, count) = if suite == SUITE {
        (&POOLS[0], limits::MAX_WRAPS + 2)
    } else {
        (&POOLS[1], 4)
    };
    pool.get_or_init(|| {
        let mut pool: Vec<PublicKey> = (0..count)
            .map(|number| key_pair(suite, &format!("identity {number}")).1)
            .collect();
        pool.sort();
        pool
    })
}

/// The numbered references of the channel suite, in ascending order.
pub(super) fn messages() -> &'static [MsgId] {
    static MESSAGES: OnceLock<Vec<MsgId>> = OnceLock::new();
    MESSAGES.get_or_init(|| {
        let registry = registry();
        let suite = registry.get(SUITE).unwrap();
        let mut pool: Vec<MsgId> = (0..limits::MAX_WRAPS + 2)
            .map(|number| MsgId(suite.hash(&[b"message", &number.to_le_bytes()])))
            .collect();
        pool.sort();
        pool
    })
}

fn identities(value: &str) -> Vec<PublicKey> {
    if value == "none" {
        return Vec::new();
    }
    value.split(", ").map(identity).collect()
}

fn mention(value: &str) -> MentionTarget {
    match value.strip_prefix("the owner ") {
        Some(owner) => MentionTarget::Owner(identity(owner)),
        None => MentionTarget::Identity(identity(value)),
    }
}

fn kem(value: &str) -> KemPublicKey {
    registry()
        .get(suite(value).1)
        .unwrap()
        .kem_keygen(&mut SeededEntropy::new(b"encryption key"))
        .unwrap()
        .1
}

/// The reference that `value` names: a numbered message, or the reference
/// that stands for any other entry of the suite that `value` names.
pub(super) fn reference(value: &str) -> MsgId {
    let (name, suite) = suite(value);
    let position = name
        .strip_prefix("message ")
        .and_then(|position| position.parse::<usize>().ok());
    match (suite, position) {
        (SUITE, Some(position)) => messages()[position - 1].clone(),
        (SUITE, None) => MsgId(another_group().digest().clone()),
        (other, _) => MsgId(registry().get(other).unwrap().hash(&[b"elsewhere"])),
    }
}

pub(super) fn references(value: &str) -> Vec<MsgId> {
    if value == "none" {
        return Vec::new();
    }
    value.split(", ").map(reference).collect()
}

/// The numbered identities from `first`, `count` of them.
fn several(first: usize, count: usize) -> Vec<PublicKey> {
    numbered(SUITE)[first - 1..first - 1 + count].to_vec()
}

fn filler(value: &str) -> String {
    "a".repeat(number(value, &[]))
}

fn named_role(value: &str) -> Role {
    match value {
        "reader" => Role::Reader,
        "writer" => Role::Writer,
        "operator" => Role::Operator,
        "admin" => Role::Admin,
        other => panic!("expected a role, got {other:?}"),
    }
}

fn yes(value: &str) -> bool {
    match value {
        "yes" => true,
        "no" => false,
        other => panic!("expected yes or no, got {other:?}"),
    }
}

/// A statement of the author about `position`.
fn statement(
    channel: &ChannelId,
    position: &QuorumPosition,
    number: u64,
) -> Signed<QuorumStatement> {
    let (secret, signer) = key_pair(SUITE, "author");
    Signed::seal(
        &QuorumStatement {
            channel: channel.clone(),
            signer,
            position: position.clone(),
            timestamp_ms: number,
            claim: QuorumClaim::Ballot(true),
        },
        &secret,
        &registry(),
    )
    .unwrap()
}

fn genesis(nonce: u8) -> Genesis {
    Genesis {
        suite: SUITE,
        creator: identity("the author"),
        name: "ops".into(),
        creator_kem: kem("a key"),
        creator_chain: Vec::new(),
        nonce: [nonce; 16],
        observers: Vec::new(),
        max_hops: limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: limits::DEFAULT_MAX_SUBS,
    }
}

pub(super) fn another_group() -> ChannelId {
    genesis(1).channel_id(&registry()).unwrap()
}

pub(super) fn epoch() -> EpochKeys {
    EpochKeys::generate(SUITE, &registry(), &mut SeededEntropy::new(b"epoch")).unwrap()
}

/// What the author prepares.
#[derive(Debug)]
enum Draft {
    Body(Body),
    /// The first entry of a group channel. The genesis gives the channel.
    Creation(Genesis),
    /// A rekey.
    KeyExchange,
    /// A seat rotation with this consent of the successor.
    Rotation(Rotation),
    /// A signed quorum statement, which travels in quorum evidence.
    Statement(QuorumStatement),
}

/// The body of a scenario and the channel it is for.
#[derive(Debug)]
pub struct Case {
    direct: bool,
    draft: Draft,
    /// The identities that the key update of the body is wrapped to.
    recipients: Vec<PublicKey>,
    /// Whether the key update starts an epoch.
    fresh: bool,
    /// Whether the key update names its recipients by the fingerprints of
    /// their keys.
    named: bool,
    /// The recipients of the first epoch of a genesis, when they are not the
    /// creator and the observers.
    first_epoch: Option<Vec<PublicKey>>,
    /// Whether the author signs the consent of a seat rotation in place
    /// of the successor.
    consent_by_author: bool,
}

impl Case {
    /// The body that the protocol accepts for `kind`.
    pub fn new(kind: &str, direct: bool) -> Self {
        let mut case = Self {
            direct,
            draft: Draft::KeyExchange,
            recipients: vec![identity("the author")],
            fresh: true,
            named: false,
            first_epoch: None,
            consent_by_author: false,
        };
        let channel = case.channel();
        let position = QuorumPosition {
            contract: reference("a contract"),
            epoch: reference("an epoch"),
            parent: reference("a candidate"),
        };
        let proposal = QuorumProposal {
            position: position.clone(),
            decision: Decision::Outcome(true),
            witnesses: Vec::new(),
        };
        let here = reference("a message");
        let author = identity("the author");
        let body = match kind {
            "a message" => Body::Chat {
                content: Content::text("hello"),
                reply_to: None,
            },
            "a task request" => Body::Request {
                content: Content::text("do"),
                deadline_ms: None,
            },
            "a card" => Body::Card(Card {
                display_name: "author".into(),
                kind: ParticipantKind::Human,
                chain: Vec::new(),
                model: None,
                skills: Vec::new(),
                about: String::new(),
                avatar: None,
            }),
            "a status" => Body::Status(Status {
                emoji: None,
                text: "away".into(),
                until_ms: None,
            }),
            "a key request" => Body::KeyRequest { delivery: None },
            "a leave" => Body::Acl(AclOp::Leave),
            "a channel policy" => Body::Acl(AclOp::ChannelPolicy {
                edits: true,
                operator_retraction: false,
            }),
            "a retraction" => Body::Retract {
                target: here,
                visibility: Visibility::Shown,
                reason: None,
            },
            "a reaction" => Body::Reaction {
                target: here,
                emoji: "👍".into(),
                active: true,
            },
            "an edit" => Body::Edit {
                target: here,
                text: "hello".into(),
                mentions: Vec::new(),
            },
            "a moderation notice" => Body::ModerationNotice {
                channel: another_group(),
                target: here.clone(),
                retraction: here,
                reason: Reason {
                    code: ReasonCode::Spam,
                    text: None,
                },
            },
            "a sub-channel mention notice" => Body::SubMention {
                sub: here.clone(),
                source: here,
                targets: vec![MentionTarget::Everyone],
            },
            "an attachment piece" => Body::BlobChunk(BlobChunk {
                hash: here.0,
                upload: IdemKey([0; 16]),
                index: 0,
                bytes: vec![1],
            }),
            "a grant" => Body::Acl(AclOp::Grant(Grant {
                subject: identity("identity 1"),
                chain: Vec::new(),
                role: Role::Writer,
                history: HistoryAccess::Full,
                kem_key: kem("a key"),
                keys: KeyUpdate::default(),
            })),
            "a removal" => Body::Acl(AclOp::Revoke {
                subject: identity("identity 1"),
                through_seq: None,
                dependents: Vec::new(),
                keys: KeyUpdate::default(),
            }),
            "a demotion" => Body::Acl(AclOp::Demote {
                subject: identity("identity 1"),
                admission: here,
                role: Role::Reader,
                through_seq: None,
                dependents: Vec::new(),
            }),
            "a mailbox authorization" => Body::Acl(AclOp::Mailbox {
                transport: TransportKind::Iroh,
                endpoint: vec![1; 32],
                enabled: true,
            }),
            "a contract declaration" => Body::Contract(ContractOp::Declare(Declaration {
                name: "deploy".into(),
                arbiter: author,
                slots: 1,
                lease_ms: limits::MIN_LEASE_MS,
                margin_ms: 0,
            })),
            "a lease request" => Body::Contract(ContractOp::Request {
                contract: here,
                token: "main".into(),
            }),
            "a lease grant" | "a lease extension" => {
                let entry = EntryRef {
                    id: here.clone(),
                    author: identity("identity 1"),
                    seq: 0,
                };
                Body::Contract(if kind == "a lease grant" {
                    ContractOp::Grant {
                        contract: here,
                        request: entry,
                    }
                } else {
                    ContractOp::Extend {
                        contract: here.clone(),
                        grant: here,
                        renew: entry,
                    }
                })
            }
            "history keys" => {
                let slot = Slot {
                    channel: &channel,
                    author: &author,
                    seq: 0,
                };
                let bundle = KeyBundle {
                    fresh: Some(epoch()),
                    earlier: Vec::new(),
                };
                let wrap = Wrap::seal(
                    slot,
                    airc_proto::Recipient::Key(identity("identity 1")),
                    &kem("a key"),
                    &bundle,
                    &registry(),
                    &mut SeededEntropy::new(b"history"),
                )
                .unwrap();
                Body::HistoryKeys {
                    source: another_group(),
                    cutover: MigrationId(here.0),
                    wrap,
                }
            }
            "a quorum request" => Body::Quorum(Box::new(QuorumOp::Request {
                contract: here,
                request: QuorumRequest::Acquire("main".into()),
                auto_renew: false,
            })),
            "a sub-channel creation" => Body::Subchannel(SubOp::Create {
                parent: None,
                name: "design".into(),
                description: String::new(),
            }),
            "a sealed body" => Body::Sealed(Sealed {
                chain: Chain::Content,
                epoch: here,
                ciphertext: vec![1],
            }),
            "a lease renewal" => Body::Contract(ContractOp::Renew {
                contract: here.clone(),
                grant: here,
            }),
            "a lease release" => Body::Contract(ContractOp::Release {
                contract: here.clone(),
                request: here,
            }),
            "a lease end" => Body::Contract(ContractOp::End {
                contract: here.clone(),
                grant: here,
                reason: EndReason::Released,
            }),
            "a task progress" => Body::Progress {
                task: here,
                content: Content::text("half"),
            },
            "a task result" => Body::Result {
                task: here,
                outcome: Outcome::Success,
                content: Content::text("done"),
            },
            "a task cancellation" => Body::Cancel { task: here },
            "a forward" => Body::Forward {
                channel: another_group(),
                message: here,
                content: Content::text("see"),
            },
            "a sub-channel edit" => Body::Subchannel(SubOp::Edit {
                sub: here.clone(),
                previous: here,
                change: SubChange::Rename("design".into()),
            }),
            "a sub-channel forge edit" => Body::Subchannel(SubOp::Edit {
                sub: here.clone(),
                previous: here,
                change: SubChange::Forge(None),
            }),
            "a forge change" => Body::Subchannel(SubOp::Channel {
                previous: Some(here),
                change: ChannelChange::Forge(None),
            }),
            "a guide publication" => Body::Subchannel(SubOp::Channel {
                previous: None,
                change: ChannelChange::Guide(Some("Post reviews here.".into())),
            }),
            "a quorum declaration" => Body::Quorum(Box::new(QuorumOp::Declare {
                declaration: QuorumDeclaration {
                    name: "release".into(),
                    electorate: Electorate::Role(Role::Writer),
                    threshold: Threshold::Majority,
                    consistency: Consistency::Strict,
                    kind: QuorumKind::Leases {
                        slots: 1,
                        lease_ms: limits::MIN_LEASE_MS,
                        margin_ms: 0,
                    },
                },
                roster: here,
            })),
            "a quorum proposal" => Body::Quorum(Box::new(QuorumOp::Propose(proposal))),
            "quorum evidence" => Body::Quorum(Box::new(QuorumOp::Evidence(vec![statement(
                &channel, &position, 0,
            )]))),
            "a quorum certificate piece" => Body::Quorum(Box::new(QuorumOp::Certificate {
                proposal,
                statements: vec![statement(&channel, &position, 0)],
            })),
            "a quorum statement" => {
                case.draft = Draft::Statement(QuorumStatement {
                    channel,
                    signer: author,
                    position,
                    timestamp_ms: 0,
                    claim: QuorumClaim::Ballot(true),
                });
                return case;
            }
            "a genesis" => {
                case.draft = Draft::Creation(genesis(0));
                return case;
            }
            "a rekey" => {
                case.recipients.push(identity("identity 1"));
                return case;
            }
            "a seat rotation" => {
                case.draft = Draft::Rotation(Rotation {
                    channel,
                    former: author,
                    replacement: identity("the successor"),
                    replacement_kem: kem("a key"),
                    replacement_chain: Vec::new(),
                });
                case.recipients = vec![identity("the successor")];
                case.fresh = false;
                return case;
            }
            other => panic!("no body named {other:?}"),
        };
        case.draft = Draft::Body(body);
        case
    }

    /// The channel of the scenario: the direct channel of the author and
    /// identity 1, or the group channel that the genesis gives.
    fn channel(&self) -> ChannelId {
        let registry = registry();
        match &self.draft {
            Draft::Creation(genesis) => genesis.channel_id(&registry).unwrap(),
            _ if self.direct => {
                ChannelId::direct(&identity("the author"), &identity("identity 1"), &registry)
                    .unwrap()
            }
            _ => genesis(0).channel_id(&registry).unwrap(),
        }
    }

    fn channel_named(&self, value: &str) -> ChannelId {
        match value {
            "the channel" => self.channel(),
            "another group channel" => another_group(),
            "a channel of another suite" => ChannelId::direct(
                &identity("identity 1 of another suite"),
                &identity("identity 2 of another suite"),
                &registry(),
            )
            .unwrap(),
            "a direct channel" => ChannelId::direct(
                &identity("identity 2"),
                &identity("identity 3"),
                &registry(),
            )
            .unwrap(),
            other => panic!("expected a channel, got {other:?}"),
        }
    }

    /// Gives the body `count` of `items`: a number, `the most`,
    /// `1 more than the most`, or `the default number of`.
    pub fn count(&mut self, items: &str, count: &str) {
        let number = match count {
            "the most" => most(items),
            "1 more than the most" => most(items) + 1,
            "the default number of" if items == "sub-identities" => limits::DEFAULT_MAX_SUBS.into(),
            digits => digits
                .parse()
                .unwrap_or_else(|_| panic!("expected a number of {items}, got {count:?}")),
        };
        let field = match items.strip_suffix("bytes") {
            Some(of) => format!("{of}size"),
            None => format!("number of {items}"),
        };
        self.set(&field, &number.to_string());
    }

    /// Sets `field` of the body to `value`.
    pub fn set(&mut self, field: &str, value: &str) {
        // `the longest + 1` names the limit of the field.
        let relative = ["the shortest", "the longest", "the default", "the last"]
            .iter()
            .find_map(|which| Some((which, value.strip_prefix(which)?)))
            .filter(|(_, rest)| {
                rest.is_empty() || rest.starts_with(" + ") || rest.starts_with(" - ")
            })
            .map(|(which, rest)| format!("{which} {field}{rest}"));
        let value = relative.as_deref().unwrap_or(value);
        match field {
            "recipients" if value == "named by their fingerprints" => return self.named = true,
            "recipients" if value == "named by their keys" => return self.named = false,
            "recipients" => return self.recipients = identities(value),
            "first epoch recipients" => return self.first_epoch = Some(identities(value)),
            "number of recipients" => {
                return self.recipients = several(1, number(value, &[]));
            }
            "consent signer" => {
                return self.consent_by_author = match value {
                    "the author" => true,
                    "the successor" => false,
                    other => panic!("expected the author or the successor, got {other:?}"),
                };
            }
            "keys" => {
                return self.fresh = match value {
                    "new" => true,
                    "earlier" => false,
                    other => panic!("expected new or earlier keys, got {other:?}"),
                };
            }
            "source" | "consent channel" => {
                let named = self.channel_named(value);
                match &mut self.draft {
                    Draft::Body(Body::ModerationNotice { channel, .. }) => *channel = named,
                    Draft::Body(Body::HistoryKeys { source, .. }) => *source = named,
                    Draft::Body(Body::Forward { channel, .. }) => *channel = named,
                    Draft::Rotation(rotation) => rotation.channel = named,
                    other => panic!("{other:?} has no field {field:?}"),
                }
                return;
            }
            _ => {}
        }
        let channel = self.channel();
        let mentions = |count: usize| -> Vec<Mention> {
            several(1, count)
                .into_iter()
                .map(|identity| Mention {
                    target: MentionTarget::Identity(identity),
                    span: None,
                })
                .collect()
        };
        let dependent = |identity| Dependent {
            identity,
            through_seq: None,
        };
        match (&mut self.draft, field) {
            (Draft::Rotation(rotation), _) => match field {
                "consent former identity" => rotation.former = identity(value),
                "successor" => rotation.replacement = identity(value),
                "successor KEM key" => rotation.replacement_kem = kem(value),
                "number of links" => {
                    // The stateless rule counts the links and does not read them.
                    let link = Signed::from_parts(
                        vec![1],
                        statement(&channel, &rotation_position(), 0)
                            .signature()
                            .clone(),
                    );
                    rotation.replacement_chain = vec![link; number(value, &[])];
                }
                other => panic!("a seat rotation has no field {other:?}"),
            },
            (Draft::Statement(statement), _) => match field {
                "signer" => statement.signer = identity(value),
                "contract" => statement.position.contract = reference(value),
                "electorate epoch" => statement.position.epoch = reference(value),
                "preceding candidate" => statement.position.parent = reference(value),
                "acknowledged candidate" => {
                    statement.claim = QuorumClaim::Acknowledge(reference(value));
                }
                other => panic!("a quorum statement has no field {other:?}"),
            },
            (Draft::Creation(genesis), _) => match field {
                "creator KEM key" => genesis.creator_kem = kem(value),
                "observers" => {
                    genesis.observers = identities(value)
                        .into_iter()
                        .map(|identity| Observer {
                            identity,
                            kem_key: kem("a key"),
                        })
                        .collect();
                }
                "observer KEM key" => {
                    for observer in &mut genesis.observers {
                        observer.kem_key = kem(value);
                    }
                }
                "number of observers" => {
                    genesis.observers = several(1, number(value, &[]))
                        .into_iter()
                        .map(|identity| Observer {
                            identity,
                            kem_key: kem("a key"),
                        })
                        .collect();
                }
                "name" => genesis.name = text(value),
                "name size" => genesis.name = filler(value),
                "sub-delegation lifetime" => genesis.sub_lifetime_ms = number(value, &[]),
                "number of sub-identities" => genesis.max_subs = number(value, &[]),
                other => panic!("a genesis has no field {other:?}"),
            },
            (Draft::Body(body), _) => match (body, field) {
                (Body::Chat { reply_to, .. }, "reply target") => {
                    *reply_to = Some(reference(value));
                }
                (Body::Chat { content, .. }, "mention") => {
                    content.mentions = vec![Mention {
                        target: mention(value),
                        span: None,
                    }];
                }
                (Body::Chat { content, .. }, "text size") => content.text = filler(value),
                (Body::Edit { text, .. }, "text size") => *text = filler(value),
                (Body::Chat { content, .. }, "number of mentions") => {
                    content.mentions = mentions(number(value, &[]));
                }
                (Body::Edit { mentions: held, .. }, "number of mentions") => {
                    *held = mentions(number(value, &[]));
                }
                (Body::ModerationNotice { reason, .. }, "reason size") => {
                    reason.text = Some(filler(value));
                }
                (Body::SubMention { targets, .. }, "number of targets") => {
                    *targets = several(1, number(value, &[]))
                        .into_iter()
                        .map(MentionTarget::Identity)
                        .collect();
                }
                (
                    Body::Progress { task, .. } | Body::Result { task, .. } | Body::Cancel { task },
                    "task",
                ) => *task = reference(value),
                (Body::Forward { message, .. }, "message") => *message = reference(value),
                (
                    Body::Acl(AclOp::Revoke { dependents, .. } | AclOp::Demote { dependents, .. }),
                    "number of dependents",
                ) => {
                    *dependents = several(2, number(value, &[]))
                        .into_iter()
                        .map(dependent)
                        .collect();
                }
                (
                    Body::Contract(
                        ContractOp::Renew { contract, .. }
                        | ContractOp::Release { contract, .. }
                        | ContractOp::End { contract, .. }
                        | ContractOp::Grant { contract, .. }
                        | ContractOp::Extend { contract, .. },
                    ),
                    "contract",
                ) => *contract = reference(value),
                (
                    Body::Contract(
                        ContractOp::Renew { grant, .. }
                        | ContractOp::End { grant, .. }
                        | ContractOp::Extend { grant, .. },
                    ),
                    "grant",
                ) => *grant = reference(value),
                (Body::Contract(ContractOp::Release { request, .. }), "request") => {
                    *request = reference(value);
                }
                (
                    Body::Contract(
                        ContractOp::Grant { request: entry, .. }
                        | ContractOp::Extend { renew: entry, .. },
                    ),
                    "entry",
                ) => entry.id = reference(value),
                (Body::Contract(ContractOp::Request { token, .. }), "token size") => {
                    *token = filler(value);
                }
                (Body::Subchannel(op), _) => set_sub_channel(op, field, value),
                (Body::Quorum(op), _) => set_quorum(op, field, value, &channel),
                (Body::Edit { mentions, .. }, "mention") => {
                    *mentions = vec![Mention {
                        target: mention(value),
                        span: None,
                    }];
                }
                (
                    Body::Reaction { target, .. }
                    | Body::Edit { target, .. }
                    | Body::ModerationNotice { target, .. },
                    "target",
                ) => *target = reference(value),
                (Body::Reaction { emoji, .. }, "emoji") => *emoji = text(value),
                (Body::ModerationNotice { retraction, .. }, "retraction") => {
                    *retraction = reference(value);
                }
                (Body::SubMention { sub, .. }, "sub-channel") => *sub = reference(value),
                (Body::SubMention { source, .. }, "message") => *source = reference(value),
                (Body::SubMention { targets, .. }, "targets") => {
                    *targets = if value == "none" {
                        Vec::new()
                    } else {
                        value.split(", ").map(mention).collect()
                    };
                }
                (Body::BlobChunk(piece), "hash") => piece.hash = reference(value).0,
                (Body::BlobChunk(piece), "index") => piece.index = number(value, &[]),
                (Body::BlobChunk(piece), "size") => piece.bytes = vec![1; number(value, &[])],
                (Body::Acl(AclOp::Grant(grant)), "subject") => grant.subject = identity(value),
                (Body::Acl(AclOp::Grant(grant)), "role") => grant.role = named_role(value),
                (Body::Acl(AclOp::Grant(grant)), "KEM key") => grant.kem_key = kem(value),
                (
                    Body::Acl(AclOp::Revoke { subject, .. } | AclOp::Demote { subject, .. }),
                    "subject",
                ) => *subject = identity(value),
                (
                    Body::Acl(AclOp::Revoke { dependents, .. } | AclOp::Demote { dependents, .. }),
                    "dependents",
                ) => *dependents = identities(value).into_iter().map(dependent).collect(),
                (Body::Acl(AclOp::Demote { admission, .. }), "admission") => {
                    *admission = reference(value);
                }
                (Body::Acl(AclOp::Demote { role, .. }), "role") => {
                    *role = named_role(value);
                }
                (Body::Acl(AclOp::Mailbox { transport, .. }), "transport") => {
                    *transport = match value {
                        "iroh" => TransportKind::Iroh,
                        "in-memory" => TransportKind::InMemory,
                        other => panic!("expected a transport, got {other:?}"),
                    };
                }
                (Body::Acl(AclOp::Mailbox { endpoint, .. }), "endpoint size") => {
                    *endpoint = vec![1; number(value, &[])];
                }
                (Body::Contract(ContractOp::Declare(declaration)), _) => match field {
                    "name" => declaration.name = text(value),
                    "name size" => declaration.name = filler(value),
                    "arbiter" => declaration.arbiter = identity(value),
                    "number of slots" => declaration.slots = number(value, &[]),
                    "lease" => declaration.lease_ms = number(value, &[]),
                    "margin" => {
                        declaration.margin_ms =
                            number(value, &[("its lease", declaration.lease_ms)]);
                    }
                    other => panic!("a contract declaration has no field {other:?}"),
                },
                (Body::Contract(ContractOp::Request { contract, .. }), "contract") => {
                    *contract = reference(value);
                }
                (Body::Contract(ContractOp::Request { token, .. }), "token") => {
                    *token = text(value);
                }
                (
                    Body::Contract(
                        ContractOp::Grant { request: entry, .. }
                        | ContractOp::Extend { renew: entry, .. },
                    ),
                    _,
                ) => match field {
                    "entry author" => entry.author = identity(value),
                    "entry log position" => entry.seq = number(value, &[]),
                    other => panic!("a lease grant or extension has no field {other:?}"),
                },
                (Body::HistoryKeys { cutover, .. }, "cutover") => cutover.0 = reference(value).0,
                (Body::HistoryKeys { wrap, .. }, "recipient") => {
                    wrap.recipient = airc_proto::Recipient::Key(identity(value))
                }
                (Body::HistoryKeys { wrap, .. }, "encapsulation") => {
                    wrap.encapsulation.suite = suite(value).1;
                }
                (Body::HistoryKeys { wrap, .. }, "wrapped keys size") => {
                    wrap.ciphertext = vec![1; number(value, &[])];
                }
                (Body::Sealed(sealed), "epoch") => sealed.epoch = reference(value),
                (Body::Sealed(sealed), "ciphertext size") => {
                    sealed.ciphertext = vec![1; number(value, &[])];
                }
                (body, field) => panic!("{body:?} has no field {field:?}"),
            },
            (draft, field) => panic!("{draft:?} has no field {field:?}"),
        }
    }

    /// The key update of the body: entry 0 of the author, wrapped to the
    /// recipients.
    fn keys(&self, channel: &ChannelId) -> KeyUpdate {
        let registry = registry();
        let author = identity("the author");
        let mut entropy = SeededEntropy::new(b"keys");
        let bundle = KeyBundle {
            fresh: self.fresh.then(epoch),
            earlier: Vec::new(),
        };
        let slot = Slot {
            channel,
            author: &author,
            seq: 0,
        };
        let key = kem("a key");
        let mut wraps: Vec<Wrap> = self
            .recipients
            .iter()
            .map(|recipient| {
                Wrap::seal(
                    slot,
                    airc_proto::Recipient::of(recipient, self.named),
                    &key,
                    &bundle,
                    &registry,
                    &mut entropy,
                )
            })
            .collect::<Result<_, _>>()
            .unwrap();
        wraps.sort_by(|a, b| a.recipient.cmp(&b.recipient));
        KeyUpdate {
            fresh: self.fresh,
            wraps,
        }
    }

    /// The channel of the scenario and the body that the author prepared
    /// for it.
    pub fn prepared(&self) -> (ChannelId, Body) {
        let channel = self.channel();
        let body = self.body(&channel);
        (channel, body)
    }

    fn body(&self, channel: &ChannelId) -> Body {
        match &self.draft {
            Draft::Body(Body::Acl(AclOp::Revoke {
                subject,
                through_seq,
                dependents,
                ..
            })) => Body::Acl(AclOp::Revoke {
                subject: subject.clone(),
                through_seq: *through_seq,
                dependents: dependents.clone(),
                keys: self.keys(channel),
            }),
            Draft::Body(body) => body.clone(),
            Draft::Statement(_) => unreachable!("a statement is not a body"),
            Draft::KeyExchange => Body::Acl(AclOp::Rekey(self.keys(channel))),
            Draft::Rotation(rotation) => Body::Acl(AclOp::Rotate {
                consent: signed_unchecked(
                    rotation,
                    if self.consent_by_author {
                        "author"
                    } else {
                        "successor"
                    },
                ),
                keys: self.keys(channel),
            }),
            Draft::Creation(genesis) => {
                // The first epoch goes to the creator and to each observer
                // that a valid key update can name, unless the scenario
                // names its recipients.
                let mut case = Self {
                    direct: false,
                    draft: Draft::KeyExchange,
                    consent_by_author: false,
                    named: self.named,
                    first_epoch: None,
                    recipients: genesis
                        .observers
                        .iter()
                        .map(|observer| observer.identity.clone())
                        .filter(|identity| identity.suite == SUITE)
                        .chain([identity("the author")])
                        .collect(),
                    fresh: true,
                };
                if let Some(recipients) = &self.first_epoch {
                    case.recipients.clone_from(recipients);
                }
                case.recipients.sort();
                case.recipients.dedup();
                Body::Acl(AclOp::Create(genesis.clone(), case.keys(channel)))
            }
        }
    }

    /// Writes the body as entry 0 of the author and opens what was written.
    pub fn write(&self) -> Result<(), Error> {
        let registry = registry();
        let (secret, author) = key_pair(SUITE, "author");
        let channel = self.channel();
        if let Draft::Statement(statement) = &self.draft {
            let (secret, _) = key_pair(statement.signer.suite, "author");
            return check_author_and_reader(
                Signed::seal(statement, &secret, &registry),
                |signed| signed.open(&registry).map(|_| ()),
                || signed_unchecked(statement, "author"),
            );
        }
        let body = self.body(&channel);
        let slot = Slot {
            channel: &channel,
            author: &author,
            seq: 0,
        };
        let chain = if body.is_control() {
            Chain::Control
        } else {
            Chain::Content
        };
        let (epoch_id, keys) = (reference("an epoch"), epoch());
        let signed = matches!(
            body,
            Body::Acl(_) | Body::KeyRequest { .. } | Body::Sealed(_)
        );
        let mut envelope = Envelope::new(channel.clone(), author.clone(), 0, None, body.clone());
        if !channel.is_direct() && !matches!(body, Body::Acl(AclOp::Create(..))) {
            envelope.auth = vec![reference("an ACL head")];
        }
        if signed {
            return check_author_and_reader(
                envelope.seal(&secret, &registry),
                |signed| Envelope::open(signed, &registry).map(|_| ()),
                || signed_unchecked(&envelope, "author"),
            );
        }
        check_author_and_reader(
            Sealed::seal(slot, chain, &epoch_id, &keys, &body, &registry),
            |sealed| {
                assert_eq!(sealed.open(slot, &keys, &registry)?, body);
                Ok(())
            },
            || sealed_unchecked(slot, chain, &body),
        )
    }
}

/// Seals `body` for `slot` in the epoch of the scenario, without the checks
/// of [`Sealed::seal`].
pub(super) fn sealed_unchecked(slot: Slot<'_>, chain: Chain, body: &Body) -> Sealed {
    // The entry key and the padding, as `docs/crypto.md` states them for a
    // sealed body.
    let (registry, epoch_id, keys) = (registry(), reference("an epoch"), epoch());
    let suite = registry.get(SUITE).unwrap();
    let mut material = keys.key(chain).unwrap().to_vec();
    material.extend(encode(slot.author).unwrap());
    let key = suite.derive_key("airc entry key v1", &material, suite.aead_key_len());
    let key = SymmetricKey::new(SUITE, key.expose().to_vec());
    let mut nonce = vec![0; suite.aead_nonce_len()];
    nonce[..8].copy_from_slice(&slot.seq.to_le_bytes());
    let aad = encode(&(slot.channel, slot.author, slot.seq, chain, &epoch_id)).unwrap();
    let encoded = encode(body).unwrap();
    let mut plaintext = u32::try_from(encoded.len()).unwrap().to_le_bytes().to_vec();
    plaintext.extend(encoded);
    plaintext.resize(plaintext.len().next_multiple_of(256), 0);
    Sealed {
        chain,
        epoch: epoch_id,
        ciphertext: suite.seal(&key, &nonce, &aad, &plaintext).unwrap(),
    }
}

/// A successful write must open. A refused write must also be refused by
/// a reader when the same value is encoded without the writer's checks.
pub(super) fn check_author_and_reader<T>(
    written: Result<T, Error>,
    read: impl FnOnce(&T) -> Result<(), Error>,
    unchecked: impl FnOnce() -> T,
) -> Result<(), Error> {
    match written {
        Ok(value) => {
            read(&value).expect("a reader refused a value the author wrote");
            Ok(())
        }
        Err(refusal) => {
            assert_eq!(
                read(&unchecked()).as_ref(),
                Err(&refusal),
                "the author and reader refused the value differently"
            );
            Err(refusal)
        }
    }
}

#[test]
#[should_panic(expected = "a reader refused a value the author wrote")]
fn a_reader_refusal_cannot_stand_in_for_an_author_refusal() {
    let _ = check_author_and_reader(Ok(()), |()| Err(Error::Invalid("invalid value")), || ());
}

/// The position of a statement that only lends its signature.
fn rotation_position() -> QuorumPosition {
    QuorumPosition {
        contract: reference("a contract"),
        epoch: reference("an epoch"),
        parent: reference("a candidate"),
    }
}

/// Signs `value` as the key named `name` of the suite of its signer,
/// without the checks of [`Signed::seal`].
pub(super) fn signed_unchecked<T: Signable>(value: &T, name: &str) -> Signed<T> {
    let registry = registry();
    let suite = value.signer().suite;
    let payload = encode(value).unwrap();
    let header = value.signed_payload().unwrap();
    let input = signing_input(T::DOMAIN, header.as_deref().unwrap_or(&payload));
    let (secret, public) = key_pair(suite, name);
    let signature = registry
        .get(suite)
        .unwrap()
        .sign_as(&secret, &public, &input)
        .unwrap()
        .unwrap();
    Signed::from_parts(payload, signature)
}

/// A text of the size that `value` states and that starts with `start`.
fn padded(start: &str, value: &str) -> String {
    let size: usize = number(value, &[]);
    format!("{start}{}", "a".repeat(size - start.len()))
}

/// Sets `field` of a sub-channel operation.
fn set_sub_channel(op: &mut SubOp, field: &str, value: &str) {
    match (op, field) {
        (SubOp::Create { name, .. }, "name") => *name = text(value),
        (SubOp::Create { name, .. }, "name size") => *name = filler(value),
        (SubOp::Create { description, .. }, "description size") => *description = filler(value),
        (SubOp::Create { parent, .. }, "parent") => *parent = Some(reference(value)),
        (SubOp::Edit { sub, .. }, "sub-channel") => *sub = reference(value),
        (SubOp::Edit { previous, .. }, "previous") => *previous = reference(value),
        (SubOp::Edit { change, .. }, "name") => *change = SubChange::Rename(text(value)),
        (SubOp::Edit { change, .. }, "name size") => *change = SubChange::Rename(filler(value)),
        (SubOp::Edit { change, .. }, "description size") => {
            *change = SubChange::Describe(filler(value));
        }
        (SubOp::Channel { previous, .. }, "previous") => *previous = Some(reference(value)),
        (
            SubOp::Channel {
                change: ChannelChange::Guide(markdown),
                ..
            },
            "guide size",
        ) => {
            *markdown = Some(filler(value));
        }
        (
            SubOp::Channel {
                change: ChannelChange::Forge(forge),
                ..
            }
            | SubOp::Edit {
                change: SubChange::Forge(forge),
                ..
            },
            _,
        ) => {
            let link = forge.get_or_insert(ForgeLink {
                provider: ForgeProvider::Github,
                base_url: "https://forge.example".into(),
                repository: Some("owner/repository".into()),
            });
            match field {
                "forge provider" => {
                    link.provider = match value {
                        "GitHub" => ForgeProvider::Github,
                        "GitLab" => ForgeProvider::Gitlab,
                        other => panic!("expected a forge provider, got {other:?}"),
                    };
                }
                "forge address" => link.base_url = text(value),
                "forge address size" => link.base_url = padded("https://", value),
                "forge repository" => link.repository = Some(text(value)),
                "forge repository size" => link.repository = Some(padded("owner/", value)),
                other => panic!("a forge change has no field {other:?}"),
            }
        }
        (op, field) => panic!("{op:?} has no field {field:?}"),
    }
}

/// Sets `field` of a quorum operation in `channel`.
fn set_quorum(op: &mut QuorumOp, field: &str, value: &str, channel: &ChannelId) {
    if field == "number of statements" {
        let position = QuorumPosition {
            contract: reference("a contract"),
            epoch: reference("an epoch"),
            parent: reference("a candidate"),
        };
        let (QuorumOp::Evidence(statements) | QuorumOp::Certificate { statements, .. }) = op else {
            panic!("{op:?} has no statements");
        };
        *statements = (0..number(value, &[]))
            .map(|number| statement(channel, &position, number))
            .collect();
        return;
    }
    match op {
        QuorumOp::Declare {
            declaration,
            roster,
        } => match (field, &mut declaration.kind) {
            ("roster", _) => *roster = reference(value),
            ("name", _) => declaration.name = text(value),
            ("name size", _) => declaration.name = filler(value),
            ("electorate role", _) => {
                declaration.electorate = Electorate::Role(named_role(value));
            }
            ("owners", _) => declaration.electorate = Electorate::Owners(identities(value)),
            ("number of owners", _) => {
                declaration.electorate = Electorate::Owners(several(1, number(value, &[])));
            }
            ("number of slots", QuorumKind::Leases { slots, .. }) => *slots = number(value, &[]),
            ("lease", QuorumKind::Leases { lease_ms, .. }) => *lease_ms = number(value, &[]),
            (
                "margin",
                QuorumKind::Leases {
                    lease_ms,
                    margin_ms,
                    ..
                },
            ) => {
                *margin_ms = number(value, &[("its lease", *lease_ms)]);
            }
            (field, _) => panic!("a quorum declaration has no field {field:?}"),
        },
        QuorumOp::Request {
            contract,
            request,
            auto_renew,
        } => match field {
            "contract" => *contract = reference(value),
            "token" => *request = QuorumRequest::Acquire(text(value)),
            "token size" => *request = QuorumRequest::Acquire(filler(value)),
            "renewed lease" => *request = QuorumRequest::Renew(reference(value)),
            "released lease" => *request = QuorumRequest::Release(reference(value)),
            "automatic renewal" => *auto_renew = yes(value),
            field => panic!("a quorum request has no field {field:?}"),
        },
        QuorumOp::Propose(proposal) | QuorumOp::Certificate { proposal, .. } => {
            let here = reference("an entry");
            match (field, &mut proposal.decision) {
                ("contract", _) => proposal.position.contract = reference(value),
                ("electorate epoch", _) => proposal.position.epoch = reference(value),
                ("preceding candidate", _) => proposal.position.parent = reference(value),
                ("witnesses", _) => proposal.witnesses = references(value),
                ("number of witnesses", _) => {
                    let count: usize = number(value, &[]);
                    proposal.witnesses = messages()[..count].to_vec();
                }
                ("decision", decision) => {
                    *decision = match value {
                        "a grant" => Decision::Grant {
                            request: here,
                            token: "main".into(),
                            holder: identity("the author"),
                        },
                        "an extension" => Decision::Extend {
                            grant: here.clone(),
                            request: here,
                        },
                        "an end" => Decision::End {
                            grant: here,
                            release: None,
                        },
                        "a reconfiguration" => Decision::Reconfigure {
                            auth: vec![here.clone()],
                            roster: here,
                        },
                        other => panic!("expected a decision, got {other:?}"),
                    };
                }
                ("request", Decision::Grant { request, .. } | Decision::Extend { request, .. }) => {
                    *request = reference(value);
                }
                ("token", Decision::Grant { token, .. }) => *token = text(value),
                ("holder", Decision::Grant { holder, .. }) => *holder = identity(value),
                ("grant", Decision::Extend { grant, .. } | Decision::End { grant, .. }) => {
                    *grant = reference(value);
                }
                ("release", Decision::End { release, .. }) => *release = Some(reference(value)),
                ("ACL heads", Decision::Reconfigure { auth, .. }) => *auth = references(value),
                ("roster", Decision::Reconfigure { roster, .. }) => *roster = reference(value),
                (field, decision) => panic!("{decision:?} has no field {field:?}"),
            }
        }
        op => panic!("{op:?} has no field {field:?}"),
    }
}
