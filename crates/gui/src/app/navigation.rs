//! Sidebar scopes, the identity entry, and dialog submissions.

use airc_api::api::Request;

use crate::panels::Scope;
use crate::settings_window::Pane;
use crate::theme::short;

use super::Chat;
use super::actions::Action;
use super::writes::PendingWrite;

impl Chat {
    pub(super) fn choose_scope(&mut self, scope: Scope) {
        self.app.later.open = false;
        self.act(Action::CloseActivity);
        if scope != self.app.scope {
            self.app.scope = scope;
            self.app.filter.clear();
            self.app.rebuild_sidebar();
        }
    }

    pub(super) fn open_identity(&mut self) {
        if let Some(workspace) = &self.app.workspace {
            let pane = if workspace.profile.card.is_none() {
                Pane::Profile
            } else {
                Pane::Status
            };
            self.open_settings(pane);
        }
    }

    pub(super) fn submit_dialog(&mut self, request: Request) {
        let target = match &request {
            Request::MessageDm(airc_api::api::op::MessageDm { contact, .. }) => {
                PendingWrite::Direct(
                    airc_api::text::parse_contact(contact)
                        .map_or("Direct message".to_owned(), |c| {
                            short(&c.identity.to_string()).to_owned()
                        }),
                )
            }
            Request::MailboxRegister(_) | Request::MailboxSet(_) => {
                PendingWrite::MailboxRegistration
            }
            Request::MessageEdit(_) | Request::MessageRetract(_) => PendingWrite::Revise,
            _ => PendingWrite::Dialog,
        };
        self.begin_write(request, target);
    }
}
