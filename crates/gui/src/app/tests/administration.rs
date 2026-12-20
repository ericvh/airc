use airc_api::api::{self, Invite, Request, Role, Status, Written};
use airc_daemon::{
    identity::{self, Terms},
    state::Keys,
};
use airc_proto::ParticipantKind;
use egui::{Id, Key, Modifiers};

use super::{
    fixture::{Fixture, Screen},
    loopback_ticket, wait_api,
};

fn wait_for_role(screen: &mut Screen, identity: &str, role: Option<Role>) {
    screen.wait_for(&format!("{identity} has role {role:?}"), |screen| {
        let members = &screen.chat.app.group.as_ref()?.members;
        let held = members.iter().find(|member| member.identity == identity);
        (held.map(|member| member.role) == role).then_some(())
    });
}

#[test]
fn desktop_guide_requires_reload_after_a_conflicting_first_publication() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("owner");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Guide editors");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Guide editors");
    screen.click_control(Id::unique("conversation-options"));
    screen.click("Channel guide…");
    screen.until("There is no channel guide.");
    screen.click("Write guide");
    screen.input("A draft from the desktop.");

    let first: Written = daemon
        .call_as(&Request::ChannelGuideSet(api::op::ChannelGuideSet {
            channel: channel.clone(),
            markdown: Some("Check the test logs.".into()),
            expected_revision: None,
            idem: None,
        }))
        .unwrap();
    screen.click("Publish guide");
    screen.until("the channel guide changed");
    screen.click("Discard and reload");
    screen.until("Check the test logs.");
    screen.until(airc_api::text::short(&first.id));
    screen.until("Signed by");
    screen.until("Owner");

    screen.click("Edit guide");
    screen.key(Key::A, Modifiers::COMMAND);
    screen.input("Use the review queue.");
    screen.click("Publish guide");
    screen.until("Channel guide published.");

    let read = Request::ChannelGuide(api::op::ChannelGuide {
        channel,
        known_revision: None,
    });
    let published: api::ChannelGuide = daemon.call_as(&read).unwrap();
    assert_eq!(published.markdown.as_deref(), Some("Use the review queue."));
    screen.until("Use the review queue.");
    screen.click("Clear guide");
    screen.until("Channel guide cleared.");
    screen.until("There is no channel guide.");
    let cleared: api::ChannelGuide = daemon.call_as(&read).unwrap();
    assert!(cleared.markdown.is_none());
    assert_ne!(cleared.revision, published.revision);
}

#[test]
fn desktop_grant_rechecks_the_contact_after_edits_and_clears_it_after_saving() {
    let fixture = Fixture::new(1);
    let owner = fixture.state("owner");
    let guest = fixture.state("guest");
    let contact = identity::load(&guest, 0).unwrap().contact();
    let daemon = fixture.start(&owner);
    daemon.create("Check contacts");
    let mut screen = Screen::new(&owner);
    screen.until("Message #Check contacts");
    screen.open_channel_window();
    screen.click_top("Grant access");
    screen.click("contact:…");
    screen.input(&contact);
    screen.until("Contact of ");
    screen.key(Key::A, Modifiers::COMMAND);
    screen.input("invalid");
    screen.until("Paste a valid contact token.");
    screen.key(Key::A, Modifiers::COMMAND);
    screen.input(&contact);
    screen.until("Contact of ");
    screen.click_bottom("Grant access");
    screen.until("Access granted.");
    screen.until("contact:…");
    assert!(
        !screen
            .labels
            .iter()
            .any(|(s, _)| s.starts_with("Contact of "))
    );
}

#[test]
fn desktop_grant_reports_that_a_newer_compact_contact_requires_an_update() {
    let fixture = Fixture::new(1);
    let paths = fixture.state("owner");
    let daemon = fixture.start(&paths);
    daemon.create("Compact contact");
    let mut screen = Screen::new(&paths);
    screen.until("Message #Compact contact");

    screen.open_channel_window();
    screen.click_top("Grant access");
    screen.click("contact:…");
    screen.input("contact:v999.future_contact");
    screen.click_bottom("Grant access");
    screen.until("this daemon does not support the compact token version; check for an update");
}

#[test]
fn desktop_grant_reports_a_withdrawn_compact_contact() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("owner");
    let paths = airc_state::Paths::at(fixture.root.path().join("participant"));
    Keys::create_with_suite(&paths, airc_crypto::suites::Hybrid::ID, None).unwrap();
    let daemon = fixture.start(&owner);
    let issuer = fixture.start(&paths);
    let channel = daemon.create("Compact contact");
    let contact: airc_api::api::CompactContactIssued = issuer
        .call_as(&Request::ContactIssue(api::op::ContactIssue {
            ttl_ms: 120_000,
        }))
        .unwrap();
    let verified: api::CompactContactResolved = daemon
        .call_as(&Request::ContactResolve(api::op::ContactResolve {
            token: contact.contact.clone(),
        }))
        .unwrap();
    issuer
        .call(&Request::ContactWithdraw(api::op::ContactWithdraw {
            reference: contact.reference,
        }))
        .unwrap();

    let mut screen = Screen::new(&owner);
    screen.until("Message #Compact contact");
    screen.open_channel_window();
    screen.click_top("Grant access");
    screen.click("contact:…");
    screen.input(&contact.contact);
    screen.click_bottom("Grant access");
    screen.until("the compact capability was refused");
    let roster = daemon
        .call(&Request::ChannelMembers(api::op::ChannelMembers {
            channel,
        }))
        .unwrap();
    assert!(
        roster["members"]
            .as_array()
            .unwrap()
            .iter()
            .all(|member| member["identity"] != verified.identity)
    );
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
    owner_api.create("Channel administration");
    let mut screen = Screen::new(&owner);
    screen.until("Message #Channel administration");

    screen.open_channel_window();
    screen.click_top("Grant access");
    screen.click("contact:…");
    screen.input(&contact);
    screen.click_bottom("Grant access");
    wait_for_role(&mut screen, &identity, Some(Role::Writer));
    screen.until("Access granted.");
    screen.close_channel_window();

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
    screen.click("Show participant");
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
    assert_eq!(held.kind, Some(airc_api::api::AssertedKind::Agent));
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
    let channel = owner_api.create("Channel administration");
    let invite: Invite = owner_api
        .call_as(&Request::ChannelInvite(api::op::ChannelInvite {
            channel: channel.clone(),
            role: Role::Writer,
            history: api::History::New,
            ttl_ms: 60_000,
            uses: 1,
            name: true,
        }))
        .unwrap();
    operator_api
        .call(&Request::ChannelJoin(api::op::ChannelJoin {
            channel: loopback_ticket(&invite),
        }))
        .unwrap();
    let mut screen = Screen::new(&operator);
    wait_for_role(&mut screen, &operator_status.identity, Some(Role::Writer));
    owner_api
        .call(&Request::ChannelGrant(api::op::ChannelGrant {
            channel: channel.clone(),
            contact: operator_status.contact,
            role: Role::Operator,
            history: api::History::New,
            idem: None,
        }))
        .unwrap();
    wait_for_role(&mut screen, &operator_status.identity, Some(Role::Operator));

    screen.open_channel_window();
    screen.click_top("Keys");
    screen.click("Request keys");
    screen.until("Channel key request sent.");
    screen.until("asked for the channel keys again");
    screen.close_channel_window();

    let contract: Written = owner_api
        .call_as(&Request::ContractDeclare(api::op::ContractDeclare {
            channel: channel.clone(),
            name: "Release gate".into(),
            arbiter: owner_status.identity,
            lease_ms: 120_000,
            slots: 1,
            margin_ms: 0,
            idem: None,
        }))
        .unwrap();
    let list = Request::ContractList(api::op::ContractList {
        channel: channel.clone(),
    });
    wait_api(&operator_api, list.clone(), "contracts");
    let lease: Written = owner_api
        .call_as(&Request::LeaseRequest(api::op::LeaseRequest {
            channel,
            contract: contract.id,
            token: "release-slot".into(),
            auto_renew: false,
            idem: None,
        }))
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

#[test]
fn desktop_sets_channel_policy_and_forge_and_manages_its_helpers() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("settings-owner");
    let api = fixture.start(&owner);
    let channel = api.create("Manage channel");
    let mut screen = Screen::new(&owner);
    screen.until("Message #Manage channel");
    screen.open_channel_window();

    screen.click_top("Policy");
    screen.click("Authors can edit their messages");
    screen.click("Save policy");
    screen.wait_for("the policy changed", |screen| {
        (!screen.chat.app.group.as_ref()?.policy.as_ref()?.edits).then_some(())
    });
    screen.until("Policy saved.");

    screen.click_top("Forge");
    screen.click("GitLab");
    screen.click("owner/project");
    screen.input("team/tools/project");
    screen.click("Save forge");
    screen.wait_for("the GitLab forge was saved", |_| {
        let list = api.call(&Request::ChannelList).unwrap();
        (list["channels"][0]["forge"]["repository"] == "team/tools/project").then_some(())
    });

    screen.click_top("Helpers");
    screen.click("Channel limit");
    screen.input("1");
    screen.click("Create helper");
    let helper = screen.wait_for("the helper was admitted", |screen| {
        screen
            .chat
            .app
            .group
            .as_ref()?
            .members
            .iter()
            .find(|member| member.issuer.is_some())
            .cloned()
    });
    let menu = Id::unique(("helper-options", &helper.identity));
    screen.click_control(menu);
    screen.click("Renew…");
    screen.click("Renew helper");
    screen.wait_for("the helper's expiry advanced", |screen| {
        screen
            .chat
            .app
            .group
            .as_ref()?
            .members
            .iter()
            .find(|member| {
                member.identity == helper.identity && member.expires_ms > helper.expires_ms
            })
            .map(|_| ())
    });
    screen.click_control(menu);
    screen.click("Remove…");
    screen.click("Remove member");
    screen.wait_for("the helper was removed", |_| {
        let members = api
            .call(&Request::ChannelMembers(api::op::ChannelMembers {
                channel: channel.clone(),
            }))
            .unwrap();
        members["members"]
            .as_array()?
            .iter()
            .all(|member| member["identity"] != helper.identity)
            .then_some(())
    });
}

#[test]
fn showing_a_task_reveals_it_beyond_the_visible_inspector_rows() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let daemon = fixture.start(&paths);
    let channel = daemon.create("Task history");
    let request = |text: String| {
        daemon
            .call_as::<Written>(&Request::TaskRequest(api::op::TaskRequest {
                channel: channel.clone(),
                text,
                mentions: Vec::new(),
                deadline_ms: None,
                idem: None,
            }))
            .unwrap()
    };
    let target = request("Earlier task to reveal".into());
    for index in 0..18 {
        request(format!("Later task {index}"));
    }

    let mut screen = Screen::new(&paths);
    screen.until("Message #Task history");
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Tasks");
    screen.wait_for_label("latest task in the inspector", |label, position| {
        label == "Later task 17" && position.x > 905.0
    });
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, position)| { label == "Earlier task to reveal" && position.x > 905.0 })
    );
    screen.chat.act(crate::app::actions::Action::Message(
        crate::message::Action::ShowTask(target.id),
    ));
    screen.wait_for_label("earlier task in the inspector", |label, position| {
        label == "Earlier task to reveal" && position.x > 905.0
    });
}

#[test]
fn a_ballot_review_cannot_write_into_a_new_electorate() {
    let fixture = Fixture::new(2);
    let owner = fixture.state("vote-owner");
    let guest = fixture.state("new-voter");
    let daemon = fixture.start(&owner);
    let joining = fixture.start(&guest);
    let channel = daemon.create("Electorate change");
    let vote: Written = daemon
        .call_as(&Request::VoteDeclare(api::op::VoteDeclare {
            channel: channel.clone(),
            name: "Review before membership changes".into(),
            deadline_ms: airc_api::text::now_ms() + 90_000,
            options: api::QuorumOptions::default(),
            idem: None,
        }))
        .unwrap();
    let list = Request::VoteList(api::op::VoteList {
        channel: channel.clone(),
    });

    let mut screen = Screen::new(&owner);
    screen.until("Message #Electorate change");
    screen.click_control(Id::unique("conversation-details"));
    screen.click("Leases");
    screen.click("Review before membership changes");
    screen.click("Approve");

    daemon.share(&joining, &channel);
    joining.send(&channel, "The new voter joined", &[]);
    screen.wait_for("the electorate advances", |_| {
        let votes = daemon.call(&list).unwrap();
        (votes["quorums"][0]["epoch"] != vote.id).then_some(())
    });
    screen.click("Cast ballot");
    screen.until("the electorate changed. Reopen and review the vote.");
    let after = daemon.call(&list).unwrap();
    assert!(
        after["quorums"][0]["ballots"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}
