use airc_api::api::{self, Invite, Request, Role, Status, Written};
use airc_daemon::{
    identity::{self, Terms},
    state::Keys,
};
use airc_proto::ParticipantKind;
use egui::Id;

use super::{
    fixture::{Fixture, FixtureApi, Screen},
    loopback_ticket, wait_api,
};

fn create_channel(api: &FixtureApi<'_>) -> String {
    api.call_as::<api::Channel>(&Request::ChannelCreate {
        name: "Channel administration".into(),
        observers: Vec::new(),
        max_hops: None,
        sub_ttl_ms: None,
        max_subs: None,
        idem: None,
    })
    .unwrap()
    .channel
}

fn wait_for_role(screen: &mut Screen, identity: &str, role: Option<Role>) {
    screen.wait_for(&format!("{identity} has role {role:?}"), |screen| {
        let members = &screen.chat.app.group.as_ref()?.members;
        let held = members.iter().find(|member| member.identity == identity);
        (held.map(|member| member.role) == role).then_some(())
    });
}

#[test]
fn desktop_changes_the_selected_members_role_without_a_contact_token() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("owner");
    let principal = fixture.state("principal");
    let paths = fixture.state("member");
    let delegate = Keys::public(&paths).unwrap().identity;
    let delegation = identity::delegate(
        &principal,
        None,
        &delegate,
        Terms {
            kind: ParticipantKind::Agent,
            may_delegate: false,
            channels: Vec::new(),
            not_after_ms: None,
        },
        0,
    )
    .unwrap();
    identity::adopt(&paths, &delegation, 0).unwrap();
    let member = identity::load(&paths, 0).unwrap();
    let contact = member.contact();
    let identity = member.public.to_string();
    let owner_api = fixture.start(&owner);
    create_channel(&owner_api);
    let mut screen = Screen::new(&owner);
    screen.until("Message #Channel administration");

    screen.click_control(Id::unique("conversation-options"));
    screen.click("Grant access…");
    screen.until("Contact token");
    screen.input(&contact);
    screen.click("Grant access");
    wait_for_role(&mut screen, &identity, Some(Role::Writer));

    screen.click_control(Id::unique("conversation-details"));
    let menu = Id::unique(("member-options", Some(identity.as_str())));
    screen.click_control(menu);
    screen.click("Change role…");
    screen.until("Current role · Writer");
    screen.until("Read and send messages.");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "Contact token")
    );
    screen.click("Operator");
    screen.until("Manage ordinary members and sub-channels.");
    screen.click("Save role");
    wait_for_role(&mut screen, &identity, Some(Role::Operator));

    screen.click_control(menu);
    screen.click("Change role…");
    screen.until("Current role · Operator");
    screen.click("Reader");
    screen.until("Helpers stay admitted.");
    screen.click("Save role");
    wait_for_role(&mut screen, &identity, Some(Role::Reader));
    let held = screen
        .chat
        .app
        .group
        .as_ref()
        .unwrap()
        .members
        .iter()
        .find(|held| held.identity == identity)
        .unwrap();
    assert_eq!(held.owner, member.owner.to_string());
    assert_eq!(held.kind.as_deref(), Some("agent"));
}

#[test]
fn a_desktop_operator_can_request_keys_and_release_another_members_lease() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let operator = fixture.state("operator");
    let owner_api = fixture.start(&owner);
    let operator_api = fixture.start(&operator);
    let owner_status: Status = owner_api.call_as(&Request::Status).unwrap();
    let operator_status: Status = operator_api.call_as(&Request::Status).unwrap();
    let channel = create_channel(&owner_api);
    let invite: Invite = owner_api
        .call_as(&Request::ChannelInvite {
            channel: channel.clone(),
            role: Role::Writer,
            history: api::History::New,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        })
        .unwrap();
    operator_api
        .call(&Request::ChannelJoin {
            channel: loopback_ticket(&invite),
        })
        .unwrap();
    let mut screen = Screen::new(&operator);
    wait_for_role(&mut screen, &operator_status.identity, Some(Role::Writer));
    owner_api
        .call(&Request::ChannelGrant {
            channel: channel.clone(),
            contact: operator_status.contact,
            role: Role::Operator,
            history: api::History::New,
            idem: None,
        })
        .unwrap();
    wait_for_role(&mut screen, &operator_status.identity, Some(Role::Operator));

    screen.click_control(Id::unique("conversation-options"));
    screen.click("Request channel keys…");
    screen.click("Send request");
    screen.until("Channel key request sent.");
    screen.until("asked for the channel keys again");

    let contract: Written = owner_api
        .call_as(&Request::ContractDeclare {
            channel: channel.clone(),
            name: "Release gate".into(),
            arbiter: owner_status.identity,
            lease_ms: 120_000,
            slots: 1,
            margin_ms: 0,
            idem: None,
        })
        .unwrap();
    let list = Request::ContractList {
        channel: channel.clone(),
    };
    wait_api(&operator_api, list.clone(), "contracts");
    let lease: Written = owner_api
        .call_as(&Request::LeaseRequest {
            channel,
            contract: contract.id,
            token: "release-slot".into(),
            auto_renew: false,
            idem: None,
        })
        .unwrap();
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Leases");
    screen.until("1 granted");
    let fence = operator_api.call(&list).unwrap()["contracts"][0]["tokens"]["release-slot"]
        ["leases"][0]["counter"]
        .as_u64()
        .unwrap();
    screen.click_control(Id::unique(("lease-options", lease.id.as_str())));
    screen.click("Release lease…");
    screen.until(&format!("Release gate · Fence {fence}"));
    screen.click("Confirm release");
    screen.wait_for("the arbiter recognizes the release", |_| {
        let value = owner_api.call(&list).unwrap();
        value["contracts"][0]["tokens"]["release-slot"]["leases"]
            .as_array()
            .is_none_or(|active| {
                active
                    .iter()
                    .all(|entry| entry["request"] != lease.id || entry["released"] == "forced")
            })
            .then_some(())
    });
}
