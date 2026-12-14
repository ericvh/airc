//! Release benchmark of ACL resolution over long, valid membership
//! histories: live latency, restart, and progress of an unrelated channel.

use std::time::Duration;

use airc_node::{MemberRoleChange, MemberRoleUpdate};
use airc_proto::limits::DEFAULT_SUB_LIFETIME_MS;
use common::bench::{micros_per, millis, timed};

use super::*;

/// One explicit operation of [`benchmark_membership_history`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Membership {
    Admit,
    Revoke,
    AdmitSub,
    RevokeSub,
    Promote,
    Demote,
}

/// The explicit operations of one cycle: an admission and removal of a
/// member, an admission and removal of a sub-identity, and 16 role changes
/// of 8 standing members. Each admission also delivers the control keys of
/// every earlier epoch, 128 per operation, in operations of its own.
const CYCLE: [Membership; 20] = {
    use Membership::*;
    [
        Admit, Promote, Promote, Promote, Promote, AdmitSub, Promote, Promote, Promote, Promote,
        RevokeSub, Demote, Demote, Demote, Demote, Revoke, Demote, Demote, Demote, Demote,
    ]
};

/// Counts of the ACL envelopes in `records`.
#[derive(Clone, Copy, Default)]
struct AclCounts {
    operations: usize,
    /// Operations that only deliver earlier keys.
    rekeys: usize,
    /// Encoded bytes of the ACL envelopes.
    bytes: usize,
}

/// Adds the ACL envelopes of `records` to `counts`.
fn count_acl(counts: &mut AclCounts, records: &[Stored]) {
    for signed in records.iter().filter_map(Stored::envelope) {
        let envelope: Envelope = airc_proto::decode_strict(signed.payload()).unwrap();
        if let Body::Acl(op) = &envelope.body {
            counts.operations += 1;
            counts.rekeys += usize::from(matches!(op, AclOp::Rekey(_)));
            counts.bytes += signed.payload().len();
        }
    }
}

/// The mean and largest of `samples`, in microseconds.
fn mean_max(samples: &[Duration]) -> (f64, f64) {
    let total: Duration = samples.iter().sum();
    let max = samples.iter().max().copied().unwrap_or_default();
    (micros_per(total, samples.len()), micros_per(max, 1))
}

/// Writes `count` messages in `channel` on `peer` and delivers each.
/// Returns the mean time per message in microseconds.
fn unrelated_messages(
    world: &mut World,
    peer: &PeerId,
    me: &PublicKey,
    channel: &ChannelId,
    count: usize,
) -> f64 {
    let ((), elapsed) = timed(|| {
        for index in 0..count {
            world.say(peer, me, channel, &format!("unrelated {index}"));
            world.run();
        }
    });
    micros_per(elapsed, count)
}

/// The identity derived from `name`, with its KEM key recorded for grants.
fn identity(world: &mut World, name: &str) -> Identity {
    let keys = Identity::named(&world.registry, world.suite, name);
    world
        .kems
        .insert(keys.keys.signing.clone(), keys.keys.encapsulation.clone());
    keys
}

/// Writes explicit operation `index` of the history as `alice` on `a`.
struct Writer {
    a: PeerId,
    alice: PublicKey,
    channel: ChannelId,
    standing: Vec<PublicKey>,
    transient: Option<PublicKey>,
    sub: Option<PublicKey>,
    promoted: usize,
    demoted: usize,
}

impl Writer {
    fn write(&mut self, world: &mut World, index: usize) {
        let key = world.fresh();
        let (a, alice, channel) = (&self.a, &self.alice, &self.channel);
        let step = CYCLE[index % CYCLE.len()];
        match step {
            Membership::Admit => {
                let member = identity(world, &format!("transient {index}")).keys.signing;
                world.grant(
                    a,
                    alice,
                    channel,
                    &member,
                    Role::Writer,
                    HistoryAccess::FromGrant,
                );
                self.transient = Some(member);
            }
            Membership::Revoke => {
                let member = self.transient.take().unwrap();
                world
                    .node(a)
                    .revoke(alice, channel, &member, key, NOW)
                    .unwrap();
            }
            Membership::AdmitSub => {
                let keys = identity(world, &format!("sub {index}"));
                let admission = SubIdentityAdmission {
                    secret: keys.secret,
                    kem_secret: keys.kem,
                    kind: ParticipantKind::Agent,
                    role: Role::Writer,
                    lifetime_ms: DEFAULT_SUB_LIFETIME_MS,
                };
                let granted = world
                    .node(a)
                    .admit_sub(alice, channel, admission, key, NOW)
                    .unwrap();
                self.sub = Some(granted.subject);
            }
            Membership::RevokeSub => {
                let helper = self.sub.take().unwrap();
                let node = world.node(a);
                node.revoke(alice, channel, &helper, key, NOW).unwrap();
                node.remove_identity(&helper);
            }
            Membership::Promote | Membership::Demote => {
                let (counter, change, role) = if step == Membership::Promote {
                    (
                        &mut self.promoted,
                        MemberRoleChange::Promote,
                        Role::Operator,
                    )
                } else {
                    let previous = Role::Operator;
                    let change = MemberRoleChange::Demote { previous };
                    (&mut self.demoted, change, Role::Writer)
                };
                let subject = &self.standing[*counter % self.standing.len()];
                *counter += 1;
                let update = MemberRoleUpdate {
                    subject,
                    role,
                    change,
                };
                world
                    .node(a)
                    .change_member_role(alice, channel, update, key, NOW)
                    .unwrap();
            }
        }
    }
}

/// A long, valid membership history in one channel, written by its
/// creator on one node and received by a member on a second node, in
/// cycles of [`CYCLE`]. Each time the receiver holds a count of ACL
/// operations of `AIRC_ACL_OPERATIONS` (comma separated, default
/// `1000,5000,10000`), prints the mean and largest time of the last 100
/// operations on the author and of their delivery to the receiver, the
/// time of a message in an unrelated channel of the same two nodes, the
/// receiver's journal replayed into a new node, and the receiver's
/// checkpoint encoded and restored, each followed by the first membership
/// query.
#[test]
#[ignore = "release benchmark of ACL resolution over long membership histories"]
fn benchmark_membership_history() {
    let milestones: Vec<usize> = std::env::var("AIRC_ACL_OPERATIONS")
        .unwrap_or_else(|_| "1000,5000,10000".into())
        .split(',')
        .map(|count| count.trim().parse().expect("AIRC_ACL_OPERATIONS"))
        .collect();
    let mut world = if std::env::var_os("AIRC_ACL_HYBRID").is_some() {
        World::hybrid(17)
    } else {
        World::new(17)
    };
    println!("suite={}", world.suite.0);
    let (a, alice) = world.add("alice");
    let (b, bob) = world.add("bob");
    let channel = world
        .node(&a)
        .create_channel(&alice, "ops", &[], idem(1), NOW)
        .unwrap();
    let unrelated = world
        .node(&a)
        .create_channel(&alice, "other", &[], idem(2), NOW)
        .unwrap();
    // The simulation's clock stands still, so the default quota, refilled
    // over time, would admit only its burst of the creator's entries.
    world.node(&b).set_quota(None);
    for joined in [&channel, &unrelated] {
        world.grant(&a, &alice, joined, &bob, Role::Writer, HistoryAccess::Full);
        world.node(&b).join(joined);
    }
    world.settle();
    let unrelated_before = unrelated_messages(&mut world, &a, &alice, &unrelated, 20);

    let standing: Vec<PublicKey> = (0..8)
        .map(|index| {
            let member = identity(&mut world, &format!("standing {index}"))
                .keys
                .signing;
            world.grant(
                &a,
                &alice,
                &channel,
                &member,
                Role::Writer,
                HistoryAccess::FromGrant,
            );
            member
        })
        .collect();
    world.run();
    let mut writer = Writer {
        a: a.clone(),
        alice: alice.clone(),
        channel: channel.clone(),
        standing,
        transient: None,
        sub: None,
        promoted: 0,
        demoted: 0,
    };

    let mut records = world.node(&b).take_stored();
    let mut counts = AclCounts::default();
    count_acl(&mut counts, &records);
    let (mut author, mut delivery) = (Vec::new(), Vec::new());
    let mut explicit = 0;
    let mut progressed = 0;
    for milestone in milestones {
        let counts = loop {
            let ((), wrote) = timed(|| writer.write(&mut world, explicit));
            let ((), delivered) = timed(|| world.run());
            author.push(wrote);
            delivery.push(delivered);
            explicit += 1;
            let received = world.node(&b).take_stored();
            let before = counts.operations;
            count_acl(&mut counts, &received);
            records.extend(received);
            if counts.operations > before {
                progressed = explicit;
            }
            assert!(
                explicit - progressed < CYCLE.len(),
                "the receiver stops accepting ACL operations at {before}"
            );
            if counts.operations >= milestone {
                break counts;
            }
        };

        let window = author.len().saturating_sub(100);
        let (author_mean, author_max) = mean_max(&author[window..]);
        let (delivery_mean, delivery_max) = mean_max(&delivery[window..]);
        let unrelated_us = unrelated_messages(&mut world, &a, &alice, &unrelated, 20);
        records.extend(world.node(&b).take_stored());
        let members = world.node(&b).members(&channel).unwrap().len();

        let (mut replayed, _) = world.detached_node("bob", "bob", "replayed");
        let replay_records = records.clone();
        let ((), replay) = timed(|| {
            for stored in replay_records {
                replayed.restore(stored).unwrap();
            }
            replayed.restored();
        });
        let (replay_members, replay_query) = timed(|| replayed.members(&channel).unwrap().len());
        assert_eq!(replay_members, members);

        let (checkpoint, encode) = timed(|| world.node(&b).checkpoint().unwrap());
        let (mut reopened, _) = world.detached_node("bob", "bob", "reopened");
        let ((), reopen) = timed(|| {
            reopened.restore_checkpoint(&checkpoint).unwrap();
            reopened.restored();
        });
        let (reopen_members, reopen_query) = timed(|| reopened.members(&channel).unwrap().len());
        assert_eq!(reopen_members, members);

        let us = micros_per;
        println!(
            "acl_operations={} rekeys={} acl_bytes={} explicit={explicit} records={} \
             members={members} author_us={author_mean:.0} author_max_us={author_max:.0} \
             delivery_us={delivery_mean:.0} delivery_max_us={delivery_max:.0} \
             unrelated_before_us={unrelated_before:.0} unrelated_us={unrelated_us:.0} \
             replay_ms={:.0} replay_query_us={:.0} checkpoint_encode_ms={:.0} \
             checkpoint_state_bytes={} reopen_ms={:.0} reopen_query_us={:.0}",
            counts.operations,
            counts.rekeys,
            counts.bytes,
            records.len(),
            millis(replay),
            us(replay_query, 1),
            millis(encode),
            checkpoint.state.len(),
            millis(reopen),
            us(reopen_query, 1),
        );
    }
}
