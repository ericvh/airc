use airc_proto::lifecycle::{
    LifecycleApproval, LifecycleApprover, LifecycleAuthorityHead, LifecycleSeatTransfer,
    LifecycleStatement, SeatTransferStatement,
};
use airc_proto::migration::MigrationHistory;
use airc_proto::owner::{OwnerChange, OwnerRecord, RecoveryPolicy, VerifiedOwnerHistory};

use super::*;

#[derive(Default)]
pub(super) struct Example {
    statement: Option<LifecycleStatement>,
    approvals: Vec<Signed<LifecycleApproval>>,
    transfers: Vec<LifecycleSeatTransfer>,
    owner_path: Vec<OwnerRecord>,
    outcome: Option<Result<(), Error>>,
}

#[given(regex = r"^the lifecycle statement (deletes the group|archives the group at genesis)$")]
fn lifecycle_statement(s: &mut Scenario, action: String) {
    let c = s.channel();
    let registry = c.world.registry.clone();
    let statement = if action == "deletes the group" {
        LifecycleStatement::delete(c.id.clone(), &registry)
    } else {
        let node = c.world.node(&c.admin.0);
        let genesis = node
            .valid_ids(&c.id)
            .unwrap()
            .into_iter()
            .find(|id| {
                matches!(
                    Envelope::open(&node.export(&c.id, id).unwrap(), &registry)
                        .unwrap()
                        .envelope
                        .body,
                    Body::Acl(AclOp::Create(..))
                )
            })
            .expect("the replica holds the genesis");
        let head = common::head_of(node, &c.id, &genesis, &registry);
        LifecycleStatement::archive(
            &MigrationHistory::new(c.id.clone(), vec![head], &registry).unwrap(),
            &registry,
        )
    };
    s.lifecycle.statement = Some(statement.unwrap());
}

#[given(regex = r"^the replica pins (\w+)'s owner enrollment with (\w+) as recovery signer$")]
fn lifecycle_enroll(s: &mut Scenario, owner: String, recovery: String) {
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
    c.world
        .node(&c.admin.0)
        .pin_owner(pin, std::slice::from_ref(&record))
        .unwrap();
    s.lifecycle.owner_path = vec![record];
}

#[given(
    regex = r"^the replica learns that (\w+) (rotated|recovered) owner signing authority to (\w+)$"
)]
fn lifecycle_owner_change(s: &mut Scenario, signer: String, action: String, next: String) {
    let path = &mut s.lifecycle.owner_path;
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
    c.world.node(&c.admin.0).pin_owner(pin, path).unwrap();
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
