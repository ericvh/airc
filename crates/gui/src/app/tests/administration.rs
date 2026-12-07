use airc_daemon::{
    api::{self, Request, Role},
    identity::{self, Terms},
    state::Keys,
};
use airc_proto::ParticipantKind;
use egui::Id;

use super::fixture::{Fixture, FixtureApi, Screen};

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
    assert!(
        !screen
            .labels
            .iter()
            .any(|(label, _)| label == "Contact token")
    );
    screen.click("Writer");
    screen.click("Operator");
    screen.click("Save role");
    wait_for_role(&mut screen, &identity, Some(Role::Operator));

    screen.click_control(menu);
    screen.click("Change role…");
    screen.until("Current role · Operator");
    screen.click("Operator");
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
