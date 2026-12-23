//! Introduction capability advertisements (ADR 0094).
use super::*;
use airc_proto::introduction::delivery::Frame;

#[when(regex = r"^(\w+) advertises introductions to (\w+)$")]
fn advertise(s: &mut Scenario, sender: String, receiver: String) {
    let c = s.channel();
    let (from, key) = c.participants[&sender].clone();
    let (to, own) = c.participants[&receiver].clone();
    let now = c.world.now_ms;
    let node = c.world.node(&from);
    node.take_outbox();
    node.advertise_introductions(&key, &to, now).unwrap();
    let sent = node.take_outbox();
    assert!(sent.iter().all(|datagram| datagram.to == to));
    let node = c.world.node(&to);
    s.advertisements = sent
        .iter()
        .map(
            |datagram| match node.open_introduction_frame(&own, datagram, now) {
                Ok(Frame::Advertise(cap)) => (cap.route.identity.clone(), cap.route_hints),
                _ => panic!("{receiver} cannot open an advertisement from {sender}"),
            },
        )
        .collect();
}

#[then("these advertisements arrive in order:")]
fn arrived(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel();
    let expected: Vec<_> = rows(step, ["Sender", "Capability version"])
        .map(|[sender, version]| {
            let route_hints = match version.as_str() {
                "1" => false,
                "2" => true,
                other => panic!("a capability has version 1 or 2, not {other:?}"),
            };
            (c.participants[sender].1.clone(), route_hints)
        })
        .collect();
    assert_eq!(s.advertisements, expected);
}
