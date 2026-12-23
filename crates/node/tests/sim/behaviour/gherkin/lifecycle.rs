use super::*;
use airc_proto::lifecycle::{
    ArchiveBoundary, ArchiveStructuralRange, DeletionClaim, LifecycleApproval, LifecycleApprover,
    LifecycleAuthorityHead, LifecycleClaim, LifecycleEvidence, LifecycleExchange, LifecycleProof,
    LifecycleSeatTransfer, LifecycleStatement, SeatTransferStatement,
};
use airc_proto::migration::{MigrationHead, MigrationHistory};
use airc_proto::owner::{OwnerChange, OwnerRecord, RecoveryPolicy, VerifiedOwnerHistory};

#[derive(Default)]
pub(super) struct Example {
    statement: Option<LifecycleStatement>,
    genesis: Option<(airc_proto::Genesis, MigrationHead)>,
    boundary: Option<ArchiveBoundary>,
    approvals: Vec<Signed<LifecycleApproval>>,
    transfers: Vec<LifecycleSeatTransfer>,
    owner_path: Vec<OwnerRecord>,
    portable: Option<Vec<u8>>,
    proofs: BTreeMap<String, Vec<u8>>,
    prepared: Option<(String, Option<Stored>)>,
    outcome: Option<Result<(), Error>>,
    replayed: Option<Result<(), Error>>,
    history_archives: Option<(airc_node::HistoryExport, airc_node::HistoryExport)>,
    queued_history: Option<airc_node::OutboundDatagram>,
    latest_claim_ms: Option<u64>,
}

#[given(
    regex = r#"^the lifecycle statement (deletes the group|archives the group at genesis|archives the group as held by \w+)(?: keeping ("[^"]+"|the \w+ grant to \w+) for ancestry only|( using heads only))?$"#
)]
fn lifecycle_statement(s: &mut Scenario, action: String, structural: String, legacy: String) {
    let c = s.channel.as_mut().unwrap();
    let registry = c.world.registry.clone();
    let (_, head) = s.lifecycle.genesis.get_or_insert_with(|| {
        let node = c.world.node(&c.admin.0);
        let (id, genesis) = group_genesis(node, &c.id, &registry);
        let head = common::head_of(node, &c.id, &id, &registry);
        (genesis, head)
    });
    let (statement, boundary) = if action == "deletes the group" {
        (
            LifecycleStatement::delete(c.id.clone(), &registry).unwrap(),
            None,
        )
    } else if let Some(replica) = action.strip_prefix("archives the group as held by ") {
        let preview = c
            .world
            .node(&c.participants[replica].0)
            .preview_archive(&c.id)
            .unwrap();
        let statement = preview.statement(false).unwrap();
        let history = preview.boundary().history();
        if !legacy.is_empty() {
            (
                LifecycleStatement::archive(history, &registry).unwrap(),
                Some(history.clone().into()),
            )
        } else if structural.is_empty() {
            (statement.clone(), Some(preview.boundary().clone()))
        } else {
            let node = c.world.node(&c.participants[replica].0);
            let id = if let Some((role, member)) = structural
                .strip_prefix("the ")
                .and_then(|grant| grant.split_once(" grant to "))
            {
                let identity = &c.participants[member].1;
                let role = member_role(role);
                node.valid_ids(&c.id)
                    .unwrap()
                    .into_iter()
                    .find(|id| {
                        node.export(&c.id, id).is_some_and(|signed| {
                            matches!(Envelope::open(&signed, &registry).unwrap().envelope.body,
                            Body::Acl(AclOp::Grant(grant)) if &grant.subject == identity && grant.role == role)
                        })
                    })
                    .expect("the member was admitted")
            } else {
                c.messages[structural.trim_matches('"')].clone()
            };
            let entry = common::head_of(node, &c.id, &id, &registry);
            let index = history
                .heads()
                .binary_search_by(|head| head.author.cmp(&entry.author))
                .unwrap();
            let range = ArchiveStructuralRange {
                head: u16::try_from(index).unwrap(),
                first: entry.seq,
                last: entry.seq,
            };
            let boundary = ArchiveBoundary::new(history.clone(), vec![range]).unwrap();
            (
                LifecycleStatement::archive_boundary(&boundary, &registry).unwrap(),
                Some(boundary),
            )
        }
    } else {
        let history = MigrationHistory::new(c.id.clone(), vec![head.clone()], &registry).unwrap();
        let boundary = if legacy.is_empty() {
            ArchiveBoundary::new(history, Vec::new()).unwrap()
        } else {
            history.into()
        };
        (
            LifecycleStatement::archive_boundary(&boundary, &registry).unwrap(),
            Some(boundary),
        )
    };
    s.lifecycle.statement = Some(statement);
    s.lifecycle.boundary = boundary;
    s.lifecycle.approvals.clear();
}

fn group_genesis(
    node: &mut Node,
    channel: &ChannelId,
    registry: &Registry,
) -> (MsgId, airc_proto::Genesis) {
    node.valid_ids(channel)
        .unwrap()
        .into_iter()
        .find_map(|id| {
            let signed = node.export(channel, &id)?;
            match Envelope::open(&signed, registry).unwrap().envelope.body {
                Body::Acl(AclOp::Create(genesis, _)) => Some((id, genesis)),
                _ => None,
            }
        })
        .expect("the replica holds the genesis")
}

#[given(
    regex = r"^the replica(?: for (\w+))? pins (\w+)'s owner enrollment with (\w+) as recovery signer$"
)]
fn lifecycle_enroll(s: &mut Scenario, replica: String, owner: String, recovery: String) {
    let c = s.channel();
    let registry = c.world.registry.clone();
    let owner = Identity::named(&registry, c.world.suite, &owner);
    let recovery = Identity::named(&registry, c.world.suite, &recovery);
    let change = OwnerChange::Enroll {
        keys: owner.keys.clone(),
        recovery: RecoveryPolicy::new(1, vec![recovery.keys.signing.clone()], &registry).unwrap(),
    };
    let record = common::sign(&change, [&owner, &recovery], &registry);
    let pin = change.enrollment_id(&registry).unwrap();
    let peer = if replica.is_empty() {
        &c.admin.0
    } else {
        &c.participants[&replica].0
    };
    c.world
        .node(peer)
        .pin_owner(pin, std::slice::from_ref(&record))
        .unwrap();
    s.lifecycle.owner_path = vec![record];
}

#[given(
    regex = r"^the replica(?: for (\w+))? learns that (\w+) (rotated|recovered) owner signing authority to (\w+)( from enrollment)?$"
)]
fn lifecycle_owner_change(
    s: &mut Scenario,
    replica: String,
    signer: String,
    action: String,
    next: String,
    branch: String,
) {
    let path = &mut s.lifecycle.owner_path;
    if !branch.is_empty() {
        path.truncate(1);
    }
    let c = s.channel.as_mut().unwrap();
    let registry = c.world.registry.clone();
    let signer = Identity::named(&registry, c.world.suite, &signer);
    let next = Identity::named(&registry, c.world.suite, &next);
    let pin = path[0].change().unwrap().enrollment_id(&registry).unwrap();
    let history = VerifiedOwnerHistory::verify(&pin, path, &registry).unwrap();
    let change = if action == "rotated" {
        OwnerChange::Rotate {
            link: common::link(&history),
            replacement: next.keys.clone(),
        }
    } else {
        OwnerChange::Recover {
            link: common::link(&history),
            authority: common::authority(&history),
            replacement: next.keys.clone(),
        }
    };
    path.push(common::sign(&change, [&signer, &next], &registry));
    let peer = if replica.is_empty() {
        &c.admin.0
    } else {
        &c.participants[&replica].0
    };
    c.world.node(peer).pin_owner(pin, path).unwrap();
}

#[when(
    regex = r"^(\w+) approves the lifecycle statement as (the creating owner|observer \w+)(?: under (the owner enrollment|the latest owner history|the seat transfer to \w+))?$"
)]
fn lifecycle_endorse(s: &mut Scenario, signer: String, authority: String, head: String) {
    let registry = &s.channel.as_ref().unwrap().world.registry;
    let approver = match authority.strip_prefix("observer ") {
        Some(name) => LifecycleApprover::Observer(key(name).1),
        None => LifecycleApprover::CreatingOwner,
    };
    let example = &mut s.lifecycle;
    let head = match head.as_str() {
        transfer if transfer.starts_with("the seat transfer to ") => {
            let successor = key(transfer.strip_prefix("the seat transfer to ").unwrap()).1;
            let proof = example
                .transfers
                .iter()
                .find(|proof| proof.statement().successor == successor)
                .unwrap();
            LifecycleAuthorityHead::SeatTransfer(proof.commitment(registry).unwrap())
        }
        "the owner enrollment" | "the latest owner history" => {
            let records = &example.owner_path;
            let pin = records[0]
                .change()
                .unwrap()
                .enrollment_id(registry)
                .unwrap();
            let path = VerifiedOwnerHistory::verify(&pin, records, registry).unwrap();
            let id = if head == "the owner enrollment" {
                &path.records()[0]
            } else {
                path.records().last().unwrap()
            };
            LifecycleAuthorityHead::OwnerHistory(id.clone())
        }
        _ => LifecycleAuthorityHead::Genesis,
    };
    example.approvals.push(
        example
            .statement
            .as_ref()
            .unwrap()
            .endorse(approver, head, &key(&signer).0, registry)
            .unwrap(),
    );
}

#[given(
    regex = r"^(\w+) and (\w+) endorse (matching|conflicting) lifecycle evidence for (\w+)'s seat$"
)]
fn lifecycle_transfer(
    s: &mut Scenario,
    former: String,
    successor: String,
    kind: String,
    seat: String,
) {
    let c = s.channel.as_ref().unwrap();
    let registry = &c.world.registry;
    let rotation = s.seat_rotations[&former].clone();
    let seat = key(&seat).1;
    let former = key(&former);
    let successor = key(&successor);
    let previous = s
        .lifecycle
        .transfers
        .iter()
        .find(|proof| proof.statement().successor == former.1 && proof.statement().seat == seat)
        .map(|proof| proof.commitment(registry).unwrap());
    let rotation = if kind == "matching" {
        rotation
    } else {
        MsgId(
            registry
                .get(c.id.suite())
                .unwrap()
                .hash(&[b"conflicting rotation", &rotation.0.bytes]),
        )
    };
    let transfer = SeatTransferStatement {
        channel: c.id.clone(),
        seat,
        rotation,
        previous,
        former: former.1,
        successor: successor.1,
    };
    let before = transfer.endorse(&former.0, registry).unwrap();
    let after = transfer.endorse(&successor.0, registry).unwrap();
    s.lifecycle
        .transfers
        .push(LifecycleSeatTransfer::new(transfer, before, after, registry).unwrap());
}

#[when(regex = r#"^(\w+) checks the lifecycle approvals(?: for the group named "([^"]+)")?$"#)]
fn lifecycle_check(s: &mut Scenario, reader: String, group: String) {
    let c = s.channel.as_mut().unwrap();
    let example = &mut s.lifecycle;
    let original = example.statement.as_ref().unwrap();
    let candidate = if group.is_empty() {
        original.clone()
    } else {
        LifecycleStatement::delete(s.channels[&group].clone(), &c.world.registry).unwrap()
    };
    let peer = &c.participants[&reader].0;
    example.outcome = Some(c.world.node(peer).verify_lifecycle_approvals(
        &candidate,
        &example.approvals,
        &example.transfers,
    ));
}

#[then(
    regex = r"^the lifecycle authority check (accepts the approvals|refuses the signer|requires every approval|refuses a different statement|requires the detached transfer|needs the accepted rotation|refuses the rotation|refuses an unrequired observer approval)$"
)]
fn lifecycle_authority(s: &mut Scenario, outcome: String) {
    let expected = match outcome.as_str() {
        "accepts the approvals" => Ok(()),
        "refuses the signer" => Err(Error::UnavailableSigner),
        "requires every approval" => Err(airc_proto::Error::Invalid(
            "lifecycle decision needs the owner and every required observer approval",
        )
        .into()),
        "refuses a different statement" => {
            Err(airc_proto::Error::Invalid("lifecycle approval signs a different statement").into())
        }
        "requires the detached transfer" => Err(airc_proto::Error::Invalid(
            "accepted seat rotation needs detached lifecycle evidence",
        )
        .into()),
        "needs the accepted rotation" => {
            Err(airc_proto::Error::Invalid("lifecycle seat rotation is not accepted here").into())
        }
        "refuses an unrequired observer approval" => Err(airc_proto::Error::Invalid(
            "lifecycle observer approval does not name a required unapproved seat",
        )
        .into()),
        "refuses the rotation" => Err(airc_proto::Error::Invalid(
            "lifecycle evidence does not match the accepted seat rotation",
        )
        .into()),
        _ => unreachable!("the matcher restricts the outcome"),
    };
    assert_eq!(s.lifecycle.outcome.take().unwrap(), expected);
}

#[when(
    regex = r#"^the parties package the portable lifecycle proof( with owner history)?(?: as "([^"]+)")?$"#
)]
fn package_lifecycle(s: &mut Scenario, include_history: String, label: String) {
    let c = s.channel.as_mut().unwrap();
    let example = &mut s.lifecycle;
    let registry = c.world.registry.clone();
    let statement = example.statement.as_ref().unwrap();
    let (genesis, _) = example.genesis.as_ref().unwrap();
    let proof = LifecycleProof::new(
        statement.clone(),
        LifecycleEvidence {
            genesis: genesis.clone(),
            boundary: example.boundary.clone(),
            approvals: example.approvals.clone(),
            seat_transfers: example.transfers.clone(),
            owner_history: if include_history.is_empty() {
                Vec::new()
            } else {
                example.owner_path.clone()
            },
        },
        &registry,
    )
    .unwrap();
    let bytes = proof.to_bytes(&registry).unwrap();
    if !label.is_empty() {
        assert!(example.proofs.insert(label, bytes.clone()).is_none());
    }
    example.portable = Some(bytes);
}

#[when(regex = r"^(?:(\w+)|the mailbox) records received lifecycle evidence$")]
fn record_lifecycle_evidence(s: &mut Scenario, actor: String) {
    let peer = s.replica_peer(&actor).clone();
    let c = s.channel();
    let node = c.world.node(&peer);
    while let Some((channel, proof)) = node.take_lifecycle_candidate() {
        let receipt = node.prepare_lifecycle_receipt(&channel, &proof).unwrap();
        receipt.authority.unwrap();
        if let Some(record) = receipt.record {
            node.restore(record).unwrap();
        }
    }
}

#[when(
    regex = r#"^(\w+|the mailbox|a new replica) checks the portable lifecycle proof(?: "([^"]+)")?(?: for (?:the group named "([^"]+)"|(the direct channel)))?$"#
)]
fn portable_receipt(
    s: &mut Scenario,
    replica: String,
    label: String,
    group: String,
    direct: String,
) {
    let c = s.channel.as_mut().unwrap();
    let example = &mut s.lifecycle;
    let proof = if label.is_empty() {
        example.portable.as_ref().unwrap()
    } else {
        &example.proofs[&label]
    };
    let expected = if !group.is_empty() {
        &s.channels[&group]
    } else if direct.is_empty() {
        &c.id
    } else {
        s.direct.as_ref().unwrap()
    };
    if replica == "a new replica" {
        let mut node = common::node(c.world.registry.clone(), b"fresh", b"fresh proof check");
        example.outcome = Some(
            node.verify_lifecycle_proof_authority(expected, proof)
                .map(drop),
        );
        assert!(node.channels().next().is_none());
        return;
    }
    let peer = if replica == "the mailbox" {
        s.mailbox.as_ref().unwrap()
    } else {
        &c.participants[&replica].0
    };
    example.outcome = Some(
        c.world
            .node(peer)
            .verify_lifecycle_proof_authority(expected, proof)
            .map(drop),
    );
}

#[then(
    regex = r"^the receipt check (succeeds|refuses the signer|finds conflicting owner pins|refuses the held rotation|refuses the held archive history|requires a known group|refuses another group)$"
)]
fn receipt_authority(s: &mut Scenario, result: String) {
    let expected = match result.as_str() {
        "succeeds" => Ok(()),
        "refuses the signer" => Err(Error::UnavailableSigner),
        "finds conflicting owner pins" => {
            Err(airc_proto::Error::Invalid("lifecycle anchor has conflicting owner pins").into())
        }
        "refuses the held rotation" => Err(airc_proto::Error::Invalid(
            "lifecycle evidence does not match the accepted seat rotation",
        )
        .into()),
        "refuses the held archive history" => Err(airc_proto::Error::Invalid(
            "archive boundary does not match the held history",
        )
        .into()),
        "requires a known group" => Err(Error::UnknownChannel),
        "refuses another group" => {
            Err(airc_proto::Error::Invalid("lifecycle proof names another group").into())
        }
        _ => unreachable!("result is constrained"),
    };
    assert_eq!(s.lifecycle.outcome.take().unwrap(), expected);
}

#[when(regex = r"^(\w+) learns of a competing rotation from (\w+) to (\w+)$")]
fn conflicting_rotation(s: &mut Scenario, replica: String, former: String, other: String) {
    let c = s.channel.as_mut().unwrap();
    let registry = c.world.registry.clone();
    let (from, old_key) = c.participants[&former].clone();
    let recipient = c.participants[&replica].0.clone();
    let original = &s.seat_rotations[&former];
    let source = c.world.node(&from);
    let first = source.export(&c.id, original).unwrap();
    let previous = source
        .valid_ids(&c.id)
        .unwrap()
        .into_iter()
        .filter(|id| id != original)
        .map(|id| source.export(&c.id, &id).unwrap())
        .collect::<Vec<_>>();

    let mut branch = common::node(registry.clone(), b"competing-seat", b"alternative rotation");
    let keys = Identity::named(&registry, c.world.suite, &former);
    let alternate_key = branch
        .add_identity(keys.secret, keys.kem, &[], c.world.now_ms)
        .unwrap();
    assert_eq!(alternate_key, old_key);
    branch.join(&c.id);
    for entry in previous {
        branch.restore(Stored::Envelope(entry)).unwrap();
    }

    let (next_peer, next_key) = c.add(&other);
    let now = c.world.now_ms;
    let consent = c
        .world
        .node(&next_peer)
        .rotation_proof(&next_key, &c.id, &old_key, now)
        .unwrap();
    let id = branch
        .rotate_identity(&old_key, &c.id, consent, c.world.fresh(), now)
        .unwrap();
    let second = branch.export(&c.id, &id).unwrap();
    c.world
        .inject(&from, &recipient, &Wire::Fork { first, second });
    assert!(c.world.node(&recipient).forked(&c.id).contains(&old_key));
}

#[then(regex = r"^the replica for (\w+) knows (\w+)'s log has forked$")]
fn knows_log_fork(s: &mut Scenario, replica: String, author: String) {
    let c = s.channel();
    let peer = &c.participants[&replica].0;
    let key = &c.participants[&author].1;
    assert!(c.world.node(peer).forked(&c.id).contains(key));
}

#[when(regex = r#"^(\w+) prepares receipt of "([^"]+)"$"#)]
fn prepare_receipt(s: &mut Scenario, actor: String, label: String) {
    let c = s.channel.as_mut().unwrap();
    let example = &mut s.lifecycle;
    let peer = &c.participants[&actor].0;
    let received = c
        .world
        .node(peer)
        .prepare_lifecycle_receipt(&c.id, &example.proofs[&label])
        .unwrap();
    example.outcome = Some(received.authority);
    example.prepared = Some((actor, received.record));
}

#[when("the prepared receipt is replayed after commit")]
fn replay_receipt(s: &mut Scenario) {
    let (actor, record) = s.lifecycle.prepared.take().unwrap();
    if let Some(record) = record {
        let c = s.channel();
        c.world
            .node(&c.participants[&actor].0)
            .restore(record)
            .unwrap();
    }
}

/// Replays `actor`'s journal on a new node, followed by the listed
/// records: `the prepared receipt`, or `a malformed record`, which stops
/// the replay where it stands.
#[when(regex = r"^(\w+) restarts from the journal followed by (.+)$")]
fn restart_with_records(s: &mut Scenario, actor: String, records: String) {
    let c = s.channel.as_mut().unwrap();
    let peer = c.participants[&actor].0.clone();
    let mut journal = c.world.node(&peer).take_stored();
    for record in names(&records) {
        journal.push(match record {
            "the prepared receipt" => {
                let (preparer, record) = s.lifecycle.prepared.take().unwrap();
                assert_eq!(
                    preparer, actor,
                    "the receipt was prepared on another replica"
                );
                record.expect("the prepared receipt is a new record")
            }
            "a malformed record" => Stored::MigrationBootstrapPin { bootstrap: vec![] },
            _ => panic!("unknown journal record {record:?}"),
        });
    }
    let mut node = delivery::restarted_node(c, &actor);
    let replayed = node.restore_journal(None, journal);
    if replayed.is_ok() {
        node.restored();
    }
    s.lifecycle.replayed = Some(replayed);
    c.world.nodes.insert(peer, node);
}

#[then(regex = r"^the journal replay (succeeds|stops at the malformed record)$")]
fn journal_replay(s: &mut Scenario, outcome: String) {
    let replayed = s
        .lifecycle
        .replayed
        .take()
        .expect("restart from the journal first");
    assert_eq!(replayed.is_ok(), outcome == "succeeds", "{replayed:?}");
}

#[then("the retry prepares no new receipt record")]
fn receipt_repeat(s: &mut Scenario) {
    assert!(s.lifecycle.prepared.as_ref().unwrap().1.is_none());
}

#[then(
    regex = r#"^the (?:replica for (\w+)|mailbox) (holds no selected lifecycle proof|selects "([^"]+)"|awaits history for "([^"]+)"|holds no pending archive)$"#
)]
fn received_decision(
    s: &mut Scenario,
    actor: String,
    result: String,
    selected: String,
    pending: String,
) {
    let peer = s.replica_peer(&actor).clone();
    let c = s.channel.as_mut().unwrap();
    let node = c.world.node(&peer);
    if result == "holds no pending archive" || !pending.is_empty() {
        let expected = (!pending.is_empty()).then(|| s.lifecycle.proofs[&pending].as_slice());
        assert_eq!(node.pending_lifecycle_archive(&c.id), expected);
    } else {
        let expected = (!selected.is_empty()).then(|| s.lifecycle.proofs[&selected].as_slice());
        assert_eq!(node.lifecycle_proof(&c.id), expected);
    }
}

#[then(
    regex = r#"^the (?:replica for (\w+)|mailbox) selects the lower archive commitment of "([^"]+)" and "([^"]+)"$"#
)]
fn lowest_archive(s: &mut Scenario, actor: String, a: String, b: String) {
    let peer = s.replica_peer(&actor).clone();
    let c = s.channel.as_mut().unwrap();
    let choices = [&s.lifecycle.proofs[&a], &s.lifecycle.proofs[&b]];
    let expected = choices
        .into_iter()
        .min_by_key(|proof| {
            LifecycleProof::from_bytes(proof, &c.id, &c.world.registry)
                .unwrap()
                .statement()
                .commitment(&c.world.registry)
                .unwrap()
        })
        .unwrap();
    assert_eq!(
        c.world.node(&peer).lifecycle_proof(&c.id),
        Some(expected.as_slice())
    );
}

#[then(regex = r#"^(\w+) reads "([^"]+)" exactly when "([^"]+)" is selected$"#)]
fn archive_read(s: &mut Scenario, actor: String, message: String, archive: String) {
    let c = s.channel.as_mut().unwrap();
    let (peer, identity) = &c.participants[&actor];
    let node = c.world.node(peer);
    let selected = node.lifecycle_proof(&c.id).expect("a selected archive");
    let expected = selected == s.lifecycle.proofs[&archive];
    if expected {
        c.check_text(&actor, &message, &message);
    } else {
        assert!(item(&mut c.world, peer, identity, &c.id, &c.messages[&message]).is_none());
    }
}

#[when(regex = r"^(?:(\w+)|the mailbox) purges retired history$")]
fn purge_history(s: &mut Scenario, actor: String) {
    let peer = s.replica_peer(&actor).clone();
    let node = s.channel().world.node(&peer);
    assert!(node.has_retired_history());
    node.purge_retired_history();
    assert!(!node.has_retired_history());
}

#[given("the earlier detached lifecycle transfers are set aside")]
fn set_aside_transfers(s: &mut Scenario) {
    s.lifecycle.transfers.clear();
}

#[then(
    regex = r"^the node (accepts the send|refuses the send because the group is (archived|deleted))$"
)]
fn lifecycle_send_result(s: &mut Scenario, outcome: String, state: String) {
    let (request, result) = s.last_request.take().expect("attempt a send first");
    assert_eq!(request, Request::Send);
    let expected = match outcome.as_str() {
        "accepts the send" => Ok(()),
        _ => Err(lifecycle_refusal(&state)),
    };
    assert_eq!(result.map(|_| ()), expected);
}

fn lifecycle_refusal(state: &str) -> Error {
    match state {
        "archived" => Error::ArchivedChannel,
        "deleted" => Error::DeletedChannel,
        _ => panic!("unknown closed group state {state}"),
    }
}

#[then(
    regex = r"^(\w+) cannot perform these channel operations because the group is (archived|deleted):$"
)]
fn closed_operations(
    s: &mut Scenario,
    actor: String,
    state: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let (author, drafted) = s.draft.as_ref().unwrap();
    let c = s.channel.as_mut().unwrap();
    let subject = Identity::named(&c.world.registry, c.world.suite, "invitee");
    let (peer, identity) = &c.participants[&actor];
    let now = c.world.now_ms;
    for [operation] in rows(step, ["Operation"]) {
        let retry = c.world.fresh();
        let node = c.world.node(peer);
        let result = match operation.as_str() {
            "Admit a new member" => node
                .grant(
                    identity,
                    &c.id,
                    MemberAdmission {
                        subject: &subject.keys.signing,
                        kem_key: &subject.keys.encapsulation,
                        chain: &[],
                        role: Role::Writer,
                        history: HistoryAccess::Full,
                    },
                    retry,
                    now,
                )
                .map(|_| ()),
            "Deliver source history" => node
                .deliver_history(identity, &c.id, identity, now)
                .map(|_| ()),
            "Request keys" => node.request_keys(identity, &c.id, None, now).map(|_| ()),
            "Request admission" => node.request_join(identity, peer, &c.id, [1; 16], now),
            "Register a mailbox" => node.register_mailbox(
                identity,
                &c.id,
                peer,
                Some(airc_proto::MailboxAddress {
                    peer_auth_key: subject.keys.signing.clone(),
                    relays: vec![],
                    direct: vec![],
                }),
            ),
            "Propose a cutover" => node
                .propose_migration(
                    identity,
                    &c.id,
                    &airc_node::SuccessorDraft {
                        suite: c.id.suite(),
                        name: "Other successor".into(),
                        terms: airc_node::ChannelTerms::default(),
                    },
                )
                .map(|_| ()),
            "Reserve a cutover vote" => node
                .prepare_migration_vote(&drafted.draft.proposal, &key(author).0)
                .map(|_| ()),
            "Sign a cutover vote" => node
                .endorse_migration(&drafted.draft.proposal, &key(author).0)
                .map(|_| ()),
            _ => panic!("unknown operation {operation}"),
        };
        assert_eq!(result, Err(lifecycle_refusal(&state)), "{operation}");
    }
}

#[when(regex = r"^(\w+) commits a vote lock for the drafted cutover$")]
fn commit_cutover_vote(s: &mut Scenario, actor: String) {
    let (author, drafted) = s.draft.as_ref().unwrap();
    assert_eq!(&actor, author);
    let c = s.channel.as_mut().unwrap();
    let node = c.world.node(&c.participants[&actor].0);
    let secret = key(&actor).0;
    let record = node
        .prepare_migration_vote(&drafted.draft.proposal, &secret)
        .unwrap()
        .unwrap();
    node.restore(record).unwrap();
}

#[then(
    regex = r"^(\w+)'s offline authority refuses a cutover vote since the group is (archived|deleted)$"
)]
fn offline_cutover_vote_refused(s: &mut Scenario, actor: String, state: String) {
    let (_, drafted) = s.draft.as_ref().unwrap();
    let c = s.channel.as_mut().unwrap();
    let peer = &c.participants[&actor].0;
    let checkpoint = c.world.node(peer).checkpoint().unwrap();
    let mut authority = common::node(c.world.registry.clone(), &peer.0, actor.as_bytes());
    authority
        .restore_migration_checkpoint(&checkpoint.state)
        .unwrap();
    assert_eq!(
        authority
            .endorse_migration(&drafted.draft.proposal, &key(&actor).0)
            .map(|_| ()),
        Err(lifecycle_refusal(&state))
    );
}

#[when(regex = r"^(\w+) receives the certified cutover(?: (with a mismatched history boundary))?$")]
fn receive_certified_cutover(s: &mut Scenario, actor: String, different_history: String) {
    let (author, drafted) = s.draft.as_ref().unwrap();
    let c = s.channel.as_mut().unwrap();
    let registry = c.world.registry.clone();
    let certificate = drafted.certificate(&key(author).0, &registry);
    let node = c.world.node(&c.participants[&actor].0);
    let history = if different_history.is_empty() {
        drafted.draft.history.clone()
    } else {
        let (genesis, _) = group_genesis(node, &c.id, &registry);
        MigrationHistory::new(
            c.id.clone(),
            vec![common::head_of(node, &c.id, &genesis, &registry)],
            &registry,
        )
        .unwrap()
    };
    let result = node.apply_migration(&certificate, &history, &drafted.draft.roster, None);
    s.lifecycle.outcome = Some(result.and_then(|records| {
        for record in records {
            node.restore(record)?;
        }
        Ok(())
    }));
}

#[then(
    regex = r"^the certified cutover is (applied|retained|unavailable|refused for (?:mismatched|missing) history) on (\w+)'s replica$"
)]
fn certified_cutover_result(s: &mut Scenario, outcome: String, actor: String) {
    let (expected, successor) = match outcome.as_str() {
        "applied" | "retained" => (
            Ok(()),
            Some(s.draft.as_ref().unwrap().1.draft.roster.successor().clone()),
        ),
        "unavailable" => (Err(Error::DeletedChannel), None),
        "refused for mismatched history" => (
            Err(airc_proto::Error::Invalid("migration history does not match the proposal").into()),
            None,
        ),
        "refused for missing history" => (
            Err(airc_proto::Error::Invalid("migration history has a missing log position").into()),
            None,
        ),
        _ => unreachable!("outcome restricted by the step pattern"),
    };
    if outcome != "retained" {
        assert_eq!(s.lifecycle.outcome.take().unwrap(), expected);
    }
    let c = s.channel();
    let actual = c.world.node(&c.participants[&actor].0).succession(&c.id);
    assert_eq!(actual.map(|found| found.successor), successor);
    if let Some(successor) = successor {
        s.channels.insert("successor".into(), successor);
    }
}

#[when(regex = r"^(\w+) saves single and multipart history archives$")]
fn save_history_archives(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let node = c.world.node(peer);
    let recipient = node.kem_key(identity).unwrap();
    let single = node.history_export(identity, &c.id, &recipient).unwrap();
    assert!(single.parts.is_empty());
    let multiple = node
        .history_export_in(identity, &c.id, &recipient, Some(1024))
        .unwrap();
    assert!(!multiple.parts.is_empty());
    assert!(
        node.history_import(&multiple.archive)
            .unwrap()
            .manifest
            .is_some()
    );
    s.lifecycle.history_archives = Some((single, multiple));
}

#[when(regex = r#"^(\w+) queues an answer to (\w+)'s fetch for "([^"]+)"$"#)]
fn queue_history(s: &mut Scenario, sender: String, receiver: String, message: String) {
    let c = s.channel();
    let from = &c.participants[&receiver].0;
    let to = &c.participants[&sender].0;
    let now = c.world.now_ms;
    let requester = c.world.node(from);
    requester.take_outbox();
    requester
        .fetch_history(to, &c.id, &c.messages[&message], now)
        .unwrap();
    let requests = requester.take_outbox();
    let node = c.world.node(to);
    node.take_outbound();
    for request in &requests {
        node.handle(request, now);
    }
    let queued = node
        .take_outbound()
        .into_iter()
        .find(|out| {
            out.datagram.to == *from
                && matches!(
                    airc_proto::Wire::from_bytes(&out.datagram.bytes),
                    Ok(airc_proto::Wire::History(_))
                )
        })
        .expect("the peer can fetch the message before deletion");
    assert!(queued.permit().is_valid());
    s.lifecycle.queued_history = Some(queued);
}

#[then("the queued history answer cannot be sent")]
fn queued_history_revoked(s: &mut Scenario) {
    assert!(
        !s.lifecycle
            .queued_history
            .as_ref()
            .unwrap()
            .permit()
            .is_valid()
    );
}

#[then(regex = r#"^(\w+) cannot access the deleted group's history for "([^"]+)"$"#)]
fn deleted_history(s: &mut Scenario, actor: String, message: String) {
    let c = s.channel.as_mut().unwrap();
    let (peer, identity) = &c.participants[&actor];
    let now = c.world.now_ms;
    let node = c.world.node(peer);
    let id = &c.messages[&message];
    let source = &c.id;
    assert_deleted_history(node, identity, source, id, peer, now);
    if let Some((single, multi)) = &s.lifecycle.history_archives {
        assert_eq!(
            node.history_import(&single.archive),
            Err(Error::DeletedChannel)
        );
        assert_eq!(
            node.history_import(&multi.archive),
            Err(Error::DeletedChannel)
        );
        assert_eq!(
            node.history_import_part(&multi.parts[0]),
            Err(Error::DeletedChannel)
        );
    }
}

pub(super) fn assert_deleted_history(
    node: &mut Node,
    identity: &PublicKey,
    source: &ChannelId,
    id: &MsgId,
    peer: &PeerId,
    now: u64,
) {
    assert_eq!(
        node.read(identity, source, 0, usize::MAX).map(|_| ()),
        Err(Error::DeletedChannel)
    );
    assert_eq!(
        node.history_entry(identity, source, id, now).map(|_| ()),
        Err(Error::DeletedChannel)
    );
    assert_eq!(
        node.fetch_history(peer, source, id, now),
        Err(Error::DeletedChannel)
    );
    let recipient = node.kem_key(identity).unwrap();
    assert_eq!(
        node.history_export(identity, source, &recipient),
        Err(Error::DeletedChannel)
    );
    assert!(node.export(source, id).is_none());
    assert!(!node.channels().any(|id| id == source));
}

#[then(regex = r#"^(\w+) cannot look up or transfer the archived group's entry "([^"]+)"$"#)]
fn entry_outside_archive(s: &mut Scenario, actor: String, message: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let id = &c.messages[&message];
    let now = c.world.now_ms;
    let node = c.world.node(peer);
    assert!(
        node.history_entry(identity, &c.id, id, now)
            .unwrap()
            .is_none()
    );
    assert!(node.export(&c.id, id).is_none());
    assert!(node.revisions(identity, &c.id, id).unwrap().is_none());
}

#[then(regex = r#"^(\w+) can recover the excluded entry "([^"]+)" with file contents "([^"]+)"$"#)]
fn recover_excluded_entry(s: &mut Scenario, actor: String, message: String, contents: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let node = c.world.node(peer);
    let id = &c.messages[&message];
    let recovered = node.archive_excluded(identity, &c.id).unwrap();
    let entry = recovered
        .iter()
        .find(|item| &item.id == id)
        .expect("excluded entry");
    let content = entry.body.content().unwrap();
    assert_eq!(content.text, message);
    let reference = &content.attachments[0];
    assert_eq!(
        node.archive_excluded_attachment(identity, &c.id, id, &reference.hash)
            .unwrap()
            .bytes,
        contents.as_bytes()
    );
}

#[then(regex = r#"^(\w+) cannot recover the excluded entry "([^"]+)"$"#)]
fn excluded_entry_not_recoverable(s: &mut Scenario, actor: String, message: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let id = &c.messages[&message];
    assert!(
        c.world
            .node(peer)
            .archive_excluded(identity, &c.id)
            .unwrap()
            .iter()
            .all(|item| &item.id != id)
    );
}

#[then(
    regex = r#"^(\w+) can use "([^"]+)" only as an archive dependency( under the signed boundary)?$"#
)]
fn structural_archive_entry(s: &mut Scenario, actor: String, message: String, signed: String) {
    let c = s.channel.as_mut().unwrap();
    let (peer, identity) = &c.participants[&actor];
    let id = &c.messages[&message];
    let now = c.world.now_ms;
    let registry = c.world.registry.clone();
    let node = c.world.node(peer);
    assert!(!node.valid_ids(&c.id).unwrap().contains(id));
    assert!(
        node.verify_archive_boundary(
            s.lifecycle.statement.as_ref().unwrap(),
            s.lifecycle.boundary.as_ref().unwrap()
        )
        .is_ok()
    );
    assert!(
        node.history_entry(identity, &c.id, id, now)
            .unwrap()
            .is_none()
    );
    if let Some(envelope) = node.export(&c.id, id) {
        let envelope = Envelope::open(&envelope, &registry).unwrap().envelope;
        assert!(!envelope.has_body());
        if !signed.is_empty() {
            assert!(
                s.lifecycle
                    .boundary
                    .as_ref()
                    .unwrap()
                    .is_structural(&envelope.author, envelope.seq)
            );
        }
    } else {
        assert!(
            signed.is_empty(),
            "the signed structural header can still travel"
        );
    }
}

#[when(regex = r"^(\w+) starts synchronization with (\w+)$")]
fn start_sync(s: &mut Scenario, sender: String, receiver: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let node = c.world.node(&c.participants[&sender].0);
    assert!(node.take_outbound().is_empty());
    node.sync(&c.participants[&receiver].0, now).unwrap();
}

#[then(regex = r"^(\w+) has queued no lifecycle frames for (\w+)$")]
fn no_lifecycle_frames(s: &mut Scenario, sender: String, receiver: String) {
    let c = s.channel();
    let peer = &c.participants[&receiver].0;
    let frames = c.world.node(&c.participants[&sender].0).take_outbound();
    let mut sync = false;
    for frame in frames {
        let datagram = frame.datagram;
        if datagram.to == *peer {
            assert!(!LifecycleExchange::recognizes(&datagram.bytes));
            sync |= Wire::from_bytes(&datagram.bytes)
                .is_ok_and(|wire| wire.sync_parts().is_some_and(|sync| !sync.reply));
        }
    }
    assert!(sync, "expected a sync request to {receiver}");
}

#[then(regex = r"^(\w+) has (a|no) report from (\w+) for the selected proof$")]
fn proof_report(s: &mut Scenario, actor: String, expected: String, sender: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let node = c.world.node(&c.participants[&actor].0);
    let (_, proof) = node.lifecycle_status(&c.id).unwrap().selected.unwrap();
    let reports = |at| {
        node.lifecycle_proof_peers(proof, at)
            .any(|peer| peer == &c.participants[&sender].0)
    };
    assert_eq!(reports(now), expected == "a");
    assert!(!reports(now + 60_000));
}

#[when(regex = r"^(\w+) checks for an archive to report to (\w+)$")]
fn send_archive_claim(s: &mut Scenario, actor: String, receiver: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let peer = c.participants[&receiver].0.clone();
    let node = c.world.node(&c.participants[&actor].0);
    node.send_archive_claim(&c.id, &c.participants[&actor].1, &[peer].into(), now);
}

#[then(regex = r"^(\w+) has (an|no) archive claim from (\w+)$")]
fn archive_claim(s: &mut Scenario, actor: String, expected: String, sender: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let node = c.world.node(&c.participants[&actor].0);
    let (_, proof) = node.lifecycle_status(&c.id).unwrap().selected.unwrap();
    let claims = |at| {
        node.archive_claim_peers(proof, at)
            .any(|peer| peer == &c.participants[&sender].0)
    };
    assert_eq!(claims(now), expected == "an");
    assert!(!claims(now + 60_000));
}

#[when(regex = r"^(\w+) completes local purge and sends a deletion claim to (\w+)$")]
fn send_claim(s: &mut Scenario, actor: String, receiver: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let peer = c.participants[&receiver].0.clone();
    let node = c.world.node(&c.participants[&actor].0);
    node.purge_retired_history();
    node.send_deletion_claim(&c.id, &c.participants[&actor].1, &[peer].into(), now);
}

#[then(
    regex = r"^(\w+) has (a|no) deletion claim from (\w+)( until one minute after the latest issue time)?$"
)]
fn deletion_claim(
    s: &mut Scenario,
    actor: String,
    expected: String,
    sender: String,
    lifetime: String,
) {
    let c = s.channel.as_mut().unwrap();
    let now = c.world.now_ms;
    let node = c.world.node(&c.participants[&actor].0);
    let (_, proof) = node.lifecycle_status(&c.id).unwrap().selected.unwrap();
    let claims = |at| {
        node.deletion_claim_peers(proof, at)
            .any(|peer| peer == &c.participants[&sender].0)
    };
    assert_eq!(claims(now), expected == "a");
    if lifetime.is_empty() {
        assert!(!claims(now + 60_000));
    } else {
        let expires = s.lifecycle.latest_claim_ms.unwrap() + 60_000;
        assert!(claims(expires - 1));
        assert!(!claims(expires));
    }
}

#[when(
    regex = r"^(\w+) sends (\w+) a signed (archive|deletion) claim (for the selected proof|for another proof|for another endpoint|from the future|that has expired)$"
)]
fn signed_claim(s: &mut Scenario, actor: String, receiver: String, action: String, change: String) {
    match action.as_str() {
        "archive" => deliver_claim::<true>(s, &actor, &receiver, &change),
        "deletion" => deliver_claim::<false>(s, &actor, &receiver, &change),
        _ => unreachable!(),
    }
}

fn deliver_claim<const ARCHIVE: bool>(s: &mut Scenario, actor: &str, receiver: &str, change: &str) {
    let c = s.channel();
    let now = c.world.now_ms;
    let from = c.participants[actor].0.clone();
    let to = c.participants[receiver].0.clone();
    let node = c.world.node(&to);
    let (_, proof) = node.lifecycle_status(&c.id).unwrap().selected.unwrap();
    let (secret, signer) = key(actor);
    let mut claim = LifecycleClaim::<ARCHIVE> {
        proof: proof.clone(),
        signer,
        transport: airc_proto::TransportKind::InMemory,
        endpoint: from.0.clone(),
        issued_ms: now,
    };
    match change {
        "for the selected proof" => {}
        "for another proof" => {
            claim.proof = airc_proto::lifecycle::LifecycleProofRef::new(
                c.id.clone(),
                b"different proof",
                node.registry(),
            )
            .unwrap()
        }
        "for another endpoint" => claim.endpoint.clone_from(&to.0),
        "from the future" => claim.issued_ms += 1,
        "that has expired" => claim.issued_ms -= 60_000,
        _ => unreachable!(),
    }
    let bytes = claim.sign(&secret, node.registry()).unwrap();
    node.handle(
        &airc_net::Datagram {
            from,
            to,
            bytes: bytes.into(),
        },
        now,
    );
}

#[when(
    regex = r"^(\w+) receives (\w+)'s deletion (claim twice|claims in issue order|claims in reverse order)$"
)]
fn deliver_claims(s: &mut Scenario, receiver: String, sender: String, order: String) {
    let c = s.channel();
    let (from, signer) = &c.participants[&sender];
    let to = &c.participants[&receiver].0;
    let take_claim = |node: &mut Node| {
        node.take_outbox()
            .into_iter()
            .find(|d| d.to == *to && DeletionClaim::recognizes(&d.bytes))
            .expect("a signed deletion claim")
    };
    let original = take_claim(c.world.node(from));
    let latest = if order == "claim twice" {
        original.clone()
    } else {
        c.world.advance_to(c.world.now_ms + 1);
        let now = c.world.now_ms;
        let node = c.world.node(from);
        node.send_deletion_claim(&c.id, signer, &[to.clone()].into(), now);
        take_claim(node)
    };
    let issued = c.world.now_ms;
    let (first, second) = if order == "claims in issue order" {
        (original, latest)
    } else {
        (latest, original)
    };
    c.world.node(to).handle(&first, issued);
    // Keep both claims valid through the second delivery.
    c.world.advance_to(issued + 1);
    c.world.node(to).handle(&second, issued + 1);
    s.lifecycle.latest_claim_ms = Some(issued);
}
