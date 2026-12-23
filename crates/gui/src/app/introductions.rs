//! Local contact exchange controls. Only explicit button presses send requests.
use super::actions::Action;
use crate::daemon::Workspace;
use crate::dialog::Content;
use crate::theme::{caption, literal, short};
use airc_api::api::{
    IntroductionActivity, IntroductionRequest, IntroductionStatus, PrivateIntroduction, Request, op,
};
use egui::{Context, Ui};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub after: Option<String>,
    pub error: Option<String>,
    result: Option<String>,
    pair: Option<[String; 2]>,
    /// End of the window of the exchange a repeated request found open.
    repeated: Option<u64>,
    trust: Option<String>,
    /// The request whose acceptance shares route hints, by explicit choice.
    share: Option<String>,
    private: Option<String>,
    root: String,
    passphrase: String,
    repeat: String,
    permission: String,
}

pub(super) fn new_decline(previous: &IntroductionActivity, current: &IntroductionActivity) -> bool {
    current.outgoing.iter().any(|exchange| {
        exchange.status == IntroductionStatus::Declined
            && previous.outgoing.iter().any(|old| {
                old.participants == exchange.participants
                    && old.expires_ms == exchange.expires_ms
                    && old.status != exchange.status
            })
    })
}

fn label(names: &HashMap<String, String>, key: &str) -> String {
    names.get(key).map_or_else(
        || short(key).to_owned(),
        |name| format!("{} ({})", literal(name, false), short(key)),
    )
}
fn submit(actions: &mut Vec<Action>, request: Request) {
    actions.push(Action::Introduction(Box::new(request)));
}
pub(super) fn suggest(
    ui: &mut Ui,
    names: &HashMap<String, String>,
    pair: &[String; 2],
    actions: &mut Vec<Action>,
) {
    let [first, second] = pair.clone();
    let a = label(names, &first);
    let b = label(names, &second);
    ui.strong(format!("Introduce {a} to {b}?"));
    ui.label(caption(format!("No shared group found for all three of you. AiRC will ask {a} privately first. Only if they accept will {b} hear about the request.")));
    ui.horizontal_wrapped(|ui| {
        if ui.button("Just mention").clicked() {
            submit(
                actions,
                Request::IntroductionSuppress(op::IntroductionSuppress {
                    first: first.clone(),
                    second: second.clone(),
                }),
            );
        }
        if ui.button("Request introduction").clicked() {
            submit(
                actions,
                Request::IntroductionStart(op::IntroductionStart { first, second }),
            );
        }
    });
    ui.separator();
}

impl Panel {
    pub fn choose(&mut self, first: String) {
        *self = Self {
            open: true,
            pair: Some([first, String::new()]),
            ..Self::default()
        };
    }
    /// Reports a request that found an open exchange. The chosen pair stays,
    /// so the notice appears beside the button that was pressed.
    pub fn repeated(&mut self, until_ms: u64) {
        self.open = true;
        self.error = None;
        self.repeated = Some(until_ms);
    }
    pub fn failed(&mut self, error: String) {
        self.repeated = None;
        self.error = Some(error);
    }
    pub fn finished(&mut self, result: Option<String>) {
        *self = Self {
            open: self.open || result.is_some(),
            after: self.after.take(),
            result,
            ..Self::default()
        };
    }

    pub fn sidebar(&mut self, ui: &mut Ui, page: &IntroductionActivity) {
        let count = page.requests.len();
        let title = if page.next.is_some() {
            format!("Introductions ({count} shown, more…)")
        } else if count > 0 {
            format!("Introductions ({count})")
        } else {
            "Introductions".to_owned()
        };
        ui.horizontal(|ui| {
            // Draw the handshake with strokes so it works without emoji fonts.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(21., 18.), egui::Sense::hover());
            let p = |x, y| rect.min + egui::vec2(x, y);
            let stroke = egui::Stroke::new(1.45, ui.visuals().text_color());
            for line in [
                vec![p(1., 5.), p(5., 3.), p(9., 4.)],
                vec![
                    p(20., 5.),
                    p(13., 3.),
                    p(8., 7.),
                    p(9., 8.),
                    p(12., 7.),
                    p(17., 11.),
                    p(20., 10.),
                ],
                vec![
                    p(1., 10.),
                    p(5., 11.),
                    p(10., 15.),
                    p(13., 15.),
                    p(17., 11.),
                ],
                vec![p(11., 12.), p(14., 14.)],
                vec![p(13., 10.), p(16., 12.)],
            ] {
                ui.painter().add(egui::Shape::line(line, stroke));
            }
            if ui.selectable_label(self.open, title).clicked() {
                self.open = true;
            }
        });
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        workspace: &Workspace,
        names: &HashMap<String, String>,
        enabled: bool,
        actions: &mut Vec<Action>,
    ) {
        let mut open = true;
        let mut leave = false;
        let Some(page) = workspace.introductions.as_ref() else {
            egui::Window::new("Contact introductions")
                .open(&mut self.open)
                .show(ctx, |ui| {
                    ui.label("Introductions unavailable. Check the connection and daemon version.");
                });
            return;
        };
        egui::Window::new("Contact introductions")
            .open(&mut open)
            .default_width(470.)
            .default_height((ctx.content_rect().height() - 96.0).max(360.0))
            .vscroll(true)
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, literal(error, false));
                }
                if let Some(result) = &self.result {
                    ui.label("Private identity or installed directory");
                    ui.monospace(literal(result, false));
                }
                if self.pair.is_none() {
                    self.repeat_notice(ui);
                }
                ui.add_enabled_ui(enabled, |ui| {
                    self.picker(ui, &workspace.identity.identity, names, actions);
                    let agent = workspace.identity.kind == Some(airc_api::api::AssertedKind::Agent);
                    for request in &page.requests {
                        ui.push_id(&request.request, |ui| {
                            self.request(ui, request, names, agent, actions);
                        });
                        ui.separator();
                    }
                    for handoff in &page.handoffs {
                        ui.push_id(&handoff.request, |ui| {
                            leave |= self.handoff(ui, handoff, actions);
                        });
                        ui.separator();
                    }
                    self.history(ui, page, names);
                });
            });
        if !open || leave {
            *self = Self::default()
        }
    }

    fn repeat_notice(&self, ui: &mut Ui) {
        if let Some(until) = self.repeated {
            ui.strong("Already requested, so nothing new was sent.");
            ui.label(format!(
                "You can ask again after {}, or sooner if the request is declined or withdrawn.",
                crate::time::utc_minute(until)
            ));
        }
    }

    fn picker(
        &mut self,
        ui: &mut Ui,
        me: &str,
        names: &HashMap<String, String>,
        actions: &mut Vec<Action>,
    ) {
        let Some([first, second]) = &mut self.pair else {
            return;
        };
        let asked = second.clone();
        ui.heading(format!("Introduce {} to…", label(names, first)));
        ui.label("Check the full signing identities. The first participant will be asked privately before the second.");
        ui.monospace(first.as_str());
        let mut people: Vec<_> = names
            .keys()
            .filter(|key| *key != first && *key != me)
            .collect();
        people.sort_by_key(|key| label(names, key));
        let selection = if second.is_empty() {
            "Choose a participant".to_owned()
        } else {
            label(names, second)
        };
        egui::ComboBox::from_id_salt("other-participant")
            .selected_text(selection)
            .show_ui(ui, |ui| {
                for key in people {
                    ui.selectable_value(second, key.clone(), label(names, key));
                }
            });
        ui.add(
            egui::TextEdit::singleline(second)
                .hint_text("Or paste a signing identity")
                .desired_width(f32::INFINITY),
        );
        let ready =
            first != second && second != me && airc_api::text::parse_identity(second).is_some();
        if ui
            .add_enabled(ready, egui::Button::new("Request introduction"))
            .clicked()
        {
            submit(
                actions,
                Request::IntroductionStart(op::IntroductionStart {
                    first: first.clone(),
                    second: second.clone(),
                }),
            );
        }
        if *second != asked {
            self.repeated = None;
        }
        self.repeat_notice(ui);
        ui.separator();
    }

    fn handoff(
        &mut self,
        ui: &mut Ui,
        handoff: &airc_api::api::IntroductionHandoff,
        actions: &mut Vec<Action>,
    ) -> bool {
        let Some(contact) = &handoff.contact else {
            ui.strong("Private contact ready");
            if ui.button("Install in private directory").clicked() {
                self.select_private(&handoff.request);
            }
            if self.private.as_ref() == Some(&handoff.request) {
                self.private_fields(
                    ui,
                    &handoff.request,
                    PrivateIntroduction::Install,
                    true,
                    actions,
                );
            }
            return false;
        };
        ui.strong("Contact received");
        if let Some(peer) = airc_api::text::parse_contact(contact) {
            ui.monospace(airc_api::text::identity(&peer.identity));
        }
        if !handoff.route_hints.is_empty() {
            ui.label("The other participant shared these relays. AiRC dials through those this daemon also uses.");
            for hint in &handoff.route_hints {
                ui.monospace(literal(hint, false));
            }
        }
        if let Some(endpoint) = &handoff.endpoint {
            ui.label("AiRC connects to this endpoint until its claim expires, through discovery or a shared relay. If neither reaches it, add a peer address in Settings → Peers.");
            ui.monospace(literal(endpoint, false));
            if ui.button("Copy endpoint").clicked() {
                ui.ctx().copy_text(endpoint.clone());
            }
        } else {
            ui.label("The endpoint hint expired. Add a current peer address in Settings → Peers.");
        }
        if ui.button("New direct message").clicked() {
            actions.push(Action::Dialog(Content::NewDirect {
                contact: contact.clone(),
                text: String::new(),
            }));
            return true;
        }
        false
    }

    fn history(
        &mut self,
        ui: &mut Ui,
        page: &IntroductionActivity,
        names: &HashMap<String, String>,
    ) {
        for item in &page.outgoing {
            let [a, b] = &item.participants;
            ui.strong(format!("{} → {}", label(names, a), label(names, b)));
            ui.label(item.status.as_str());
        }
        for (id, outcome) in &page.outcomes {
            ui.label(format!("{} · {}", short(id), literal(outcome, false)));
        }
        if self.pair.is_none()
            && page.requests.is_empty()
            && page.handoffs.is_empty()
            && page.outgoing.is_empty()
            && page.outcomes.is_empty()
        {
            ui.label("No introductions on this page. Open a participant and choose Introduce to…");
        }
        if let Some(next) = &page.next
            && ui.button("More introductions").clicked()
        {
            *self = Self {
                open: true,
                after: Some(next.clone()),
                ..Self::default()
            };
        }
        if self.after.is_some() && ui.button("Back to first page").clicked() {
            *self = Self {
                open: true,
                ..Self::default()
            };
        }
    }

    fn request(
        &mut self,
        ui: &mut Ui,
        item: &IntroductionRequest,
        names: &HashMap<String, String>,
        agent: bool,
        actions: &mut Vec<Action>,
    ) {
        let request = item.request.clone();
        ui.heading(format!(
            "{} wants to introduce you to another participant",
            label(names, &item.introducer)
        ));
        ui.label("Verified introducer");
        ui.monospace(&item.introducer);
        ui.label(caption(format!(
            "Expires {}",
            crate::time::utc_minute(item.expires_ms)
        )));
        if !item.approved {
            ui.label("After both approvals, the other participant receives your chosen signing key, encryption key and endpoint. A private identity uses separate keys and a blank profile. Timing may still identify you.");
            ui.strong("A dishonest introducer could substitute keys.");
            let mut trust = self.trust.as_ref() == Some(&request);
            if ui
                .checkbox(
                    &mut trust,
                    "Trust this introducer to confirm keys for this exchange only",
                )
                .changed()
            {
                self.trust = trust.then(|| request.clone());
                self.permission.clear();
            }
            if agent && trust {
                ui.add(
                    egui::TextEdit::singleline(&mut self.permission)
                        .hint_text("Signed owner permission for this request and identity"),
                );
            }
            let share_route_hints = self.route_hints(ui, item, agent);
            let permission = agent.then(|| self.permission.clone());
            let enabled = trust && (!agent || !self.permission.is_empty());
            let trust_introducer = item.introducer.clone();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        enabled && self.private.as_ref() != Some(&request),
                        egui::Button::new("Accept with primary identity"),
                    )
                    .clicked()
                {
                    submit(
                        actions,
                        Request::IntroductionAccept(op::IntroductionAccept {
                            request: request.clone(),
                            trust_introducer: trust_introducer.clone(),
                            permission: permission.clone(),
                            share_route_hints,
                        }),
                    )
                }
                if ui.button("Accept with a private identity…").clicked() {
                    self.select_private(&request)
                }
            });
            if self.private.as_ref() == Some(&request) {
                if share_route_hints {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "A relay you also share with your primary identity can link the two identities.",
                    );
                }
                self.private_fields(
                    ui,
                    &request,
                    PrivateIntroduction::Accept {
                        trust_introducer,
                        permission,
                        share_route_hints,
                    },
                    enabled,
                    actions,
                );
            }
        } else {
            ui.label("Approved. Waiting for delivery. Withdrawal needs confirmation.");
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if item.approved { "Withdraw" } else { "Decline" })
                .clicked()
            {
                submit(
                    actions,
                    Request::IntroductionDecline(op::IntroductionDecline {
                        request: request.clone(),
                    }),
                );
            }
            if !item.approved && ui.button("Dismiss silently").clicked() {
                submit(
                    actions,
                    Request::IntroductionDismiss(op::IntroductionDismiss {
                        request: request.clone(),
                    }),
                );
            }
            if ui.button("Block introducer").clicked() {
                submit(
                    actions,
                    Request::IntroductionBlock(op::IntroductionBlock { request }),
                );
            }
        });
    }
    /// The unticked choice to share this daemon's relays as route hints for
    /// this exchange only, with the relays it would share (ADR 0094).
    /// Returns whether the participant chose to share them.
    fn route_hints(&mut self, ui: &mut Ui, item: &IntroductionRequest, agent: bool) -> bool {
        let mut share = self.share.as_ref() == Some(&item.request);
        let available = !agent && !item.route_hints.is_empty();
        if ui
            .add_enabled(
                available,
                egui::Checkbox::new(
                    &mut share,
                    "Share my relays so the other participant can reach me",
                ),
            )
            .changed()
        {
            self.share = share.then(|| item.request.clone());
        }
        if agent {
            ui.label(caption(
                "An agent cannot share relays: the owner's permission does not cover them.",
            ));
        } else if available {
            ui.label(caption(
                "For this exchange only. The other participant receives these relays:",
            ));
            for hint in &item.route_hints {
                ui.monospace(literal(hint, false));
            }
        } else {
            ui.label(caption("No relays to share. This daemon uses the public relays, which discovery covers, or no relays, or a build in this exchange cannot carry relays."));
        }
        available && share
    }

    fn select_private(&mut self, id: &str) {
        self.private = Some(id.to_owned());
        self.passphrase.clear();
        self.repeat.clear();
    }
    fn private_fields(
        &mut self,
        ui: &mut Ui,
        request: &str,
        action: PrivateIntroduction,
        enabled: bool,
        actions: &mut Vec<Action>,
    ) {
        let install = matches!(action, PrivateIntroduction::Install);
        ui.label("Use an existing owner-only folder on this daemon. Keep the folder and separate passphrase for installation.");
        ui.add(
            egui::TextEdit::singleline(&mut self.root).hint_text("Absolute path to private folder"),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.passphrase)
                .password(true)
                .hint_text("Private passphrase"),
        );
        if !install {
            ui.add(
                egui::TextEdit::singleline(&mut self.repeat)
                    .password(true)
                    .hint_text("Repeat passphrase"),
            );
        }
        let ready = enabled
            && !self.root.is_empty()
            && !self.passphrase.is_empty()
            && (install || self.repeat == self.passphrase);
        if ui
            .add_enabled(
                ready,
                egui::Button::new(if install {
                    "Install contact"
                } else {
                    "Approve private contact"
                }),
            )
            .clicked()
        {
            submit(
                actions,
                Request::IntroductionPrivate(op::IntroductionPrivate {
                    request: request.to_owned(),
                    root: self.root.clone(),
                    passphrase: std::mem::take(&mut self.passphrase),
                    action,
                }),
            );
            self.repeat.clear();
        }
    }
}
