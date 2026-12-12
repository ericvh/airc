//! Compose daemon rules with the desktop rules awaiting explicit import.

use airc_api::{
    api::{ActivityPage, Mute, Mutes},
    client::Error,
};
use airc_state::settings::SettingsFile;

use crate::daemon::{MuteChanges, Query, Stream};
use crate::settings::{MuteImports, MuteTarget, Muted, Settings};
use crate::theme::literal;

use super::{Chat, PendingWrite, error_text};

pub(super) struct DesktopMutes {
    target: Option<MuteTarget>,
    legacy: Muted,
    imports: MuteImports,
    policy: Policy,
    report: Vec<String>,
}

enum Policy {
    Waiting,
    Legacy,
    Daemon(Mutes),
}

impl DesktopMutes {
    pub(super) fn from_settings(settings: &Settings) -> Self {
        Self {
            target: None,
            legacy: settings.muted.clone(),
            imports: settings.mute_imports.clone(),
            policy: Policy::Waiting,
            report: Vec::new(),
        }
    }

    fn pending(&self) -> Muted {
        self.target.as_ref().map_or_else(
            || self.legacy.clone(),
            |target| self.imports.pending(&self.legacy, target),
        )
    }

    fn effective(&self) -> Muted {
        match &self.policy {
            Policy::Legacy => self.legacy.clone(),
            Policy::Waiting => self.pending(),
            Policy::Daemon(mutes) => {
                let mut next = self.pending();
                next.merge(mutes.items.iter().cloned());
                next
            }
        }
    }

    pub(super) fn import_view(&self) -> Option<crate::settings_window::MuteImport<'_>> {
        let target = self.target.as_ref()?;
        let remaining = self.pending().rules().count();
        (remaining > 0 || !self.report.is_empty()).then_some(crate::settings_window::MuteImport {
            target,
            remaining,
            ready: self.import_available(),
            legacy_daemon: matches!(self.policy, Policy::Legacy),
            report: &self.report,
        })
    }

    pub(super) fn import_available(&self) -> bool {
        matches!(self.policy, Policy::Daemon(_))
    }
}

impl Chat {
    pub(super) fn select_mute_target(&mut self, identity: &str) {
        self.mutes.target = Some(MuteTarget {
            location: self.location(),
            identity: identity.to_owned(),
        });
        self.mutes.policy = Policy::Waiting;
        self.mutes.report.clear();
        self.refresh_mutes();
    }

    /// The snapshot contains Activity and mute rules from the same daemon read.
    pub(super) fn receive_mutes(&mut self, identity: &str, page: &ActivityPage) -> bool {
        let Some(target) = &self.mutes.target else {
            return false;
        };
        if identity != target.identity {
            return false;
        }
        self.mutes.policy = match &page.notification_mutes {
            Some(policy) if policy.identity == identity => Policy::Daemon(policy.mutes.clone()),
            Some(_) => return false,
            None => Policy::Legacy,
        };
        self.refresh_mutes();
        true
    }

    pub(super) fn reload_legacy_mutes(&mut self, settings: &Settings) {
        self.mutes.legacy.clone_from(&settings.muted);
        self.mutes.imports.clone_from(&settings.mute_imports);
        self.refresh_mutes();
    }

    fn refresh_mutes(&mut self) {
        let next = self.mutes.effective();
        if self.app.muted != next {
            self.app.muted = next;
            self.app.rebuild_sidebar();
        }
    }

    pub(super) fn set_muted(&mut self, stream: &Stream, active: bool) {
        if self.app.pending_write.is_some() || self.connections.connecting.is_some() {
            return;
        }
        match self.mutes.policy {
            Policy::Daemon(_) => self.change_mutes(
                vec![(
                    Mute {
                        channel: stream.channel.clone(),
                        sub: stream.sub.clone(),
                    },
                    active,
                )],
                false,
            ),
            Policy::Legacy => {
                let mut kept = None;
                let mut deleted = false;
                match Settings::update(&self.paths, |settings| {
                    deleted = active && settings.local_channel_deleted(&stream.channel);
                    if !deleted {
                        settings.muted.set(stream, active);
                    }
                    kept = Some(settings.muted.clone());
                }) {
                    Ok(()) => {
                        self.mutes.legacy = kept.expect("settings were updated");
                        self.refresh_mutes();
                        if deleted {
                            self.app.note = Some(("This group has been deleted.".to_owned(), true));
                        }
                    }
                    Err(error) => {
                        self.app.note = Some((
                            literal(&format!("Could not save the mute: {error}"), false),
                            true,
                        ))
                    }
                }
            }
            Policy::Waiting => {
                self.app.note = Some(("Wait for notification settings to load.".to_owned(), true));
            }
        }
    }

    pub(super) fn import_mutes(&mut self) {
        if self.mutes.import_available() {
            let edits: Vec<_> = self
                .mutes
                .pending()
                .rules()
                .cloned()
                .map(|rule| (rule, true))
                .collect();
            self.change_mutes(edits, true);
        }
    }

    fn change_mutes(&mut self, edits: Vec<(Mute, bool)>, import: bool) {
        if edits.is_empty()
            || !self.app.online
            || self.app.pending_write.is_some()
            || self.connections.connecting.is_some()
        {
            return;
        }
        let Some(target) = self.mutes.target.clone() else {
            return;
        };
        self.lookup_serial += 1;
        let serial = self.lookup_serial;
        // Writes and the alert watch share the lookup worker and its reply order.
        if self.lookup(Query::ChangeMutes {
            serial,
            target,
            edits,
        }) {
            self.app.pending_write = Some(PendingWrite::Mutes { serial, import });
            self.mutes.report.clear();
        }
    }

    pub(super) fn finish_mutes(
        &mut self,
        serial: u64,
        target: &MuteTarget,
        result: Result<MuteChanges, Error>,
    ) {
        // Accepted rules belong to the original daemon even if its workspace
        // changed identities while the worker was returning the result.
        let checkpoint_error = result.as_ref().ok().and_then(|changes| {
            self.keep_mute_import(target, &changes.accepted).err()
        }).map(|error| {
            literal(&format!(
                "The daemon saved its mutes. Legacy rules still apply on this desktop because saving the import failed: {error}"
            ), false)
        });
        let Some(import) = self
            .app
            .pending_write
            .as_ref()
            .and_then(|pending| match pending {
                PendingWrite::Mutes {
                    serial: current,
                    import,
                } if *current == serial => Some(*import),
                _ => None,
            })
        else {
            if let Some(error) = checkpoint_error {
                self.report_mute_failure(false, error);
            }
            return;
        };
        self.app.pending_write = None;
        let changes = match result {
            Ok(changes) => changes,
            Err(error) => {
                self.report_mute_failure(import, error_text(&error));
                return;
            }
        };
        if let Some(mutes) = changes.mutes {
            self.mutes.policy = Policy::Daemon(mutes);
        }
        self.refresh_mutes();
        if import {
            self.mutes.report.push(format!(
                "Imported {} {}.",
                changes.accepted.len(),
                if changes.accepted.len() == 1 {
                    "mute"
                } else {
                    "mutes"
                },
            ));
        }
        for (rule, error) in changes.refused {
            let description = match rule.sub {
                Some(sub) => format!("{} / {sub}", rule.channel),
                None => rule.channel,
            };
            self.report_mute_failure(
                import,
                format!("{} • {}", literal(&description, false), error_text(&error)),
            );
        }
        if let Some(error) = changes.interrupted {
            self.report_mute_failure(import, error_text(&error));
        }
        if let Some(error) = checkpoint_error {
            self.report_mute_failure(import, error);
        }
    }

    fn report_mute_failure(&mut self, import: bool, message: String) {
        if import {
            self.mutes.report.push(message);
        } else {
            self.app.note = Some((message, true));
        }
    }

    fn keep_mute_import(
        &mut self,
        target: &MuteTarget,
        rules: &[Mute],
    ) -> Result<(), airc_state::Error> {
        let mut next = self.mutes.imports.clone();
        next.record(&self.mutes.legacy, target, rules);
        if next != self.mutes.imports {
            Settings::update(&self.paths, |settings| {
                settings.mute_imports.record(&settings.muted, target, rules);
                next.clone_from(&settings.mute_imports);
            })?;
            self.mutes.imports = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::DaemonLocation;

    #[test]
    fn an_older_daemon_uses_the_desktop_rule_even_if_a_later_daemon_imported_it() {
        let mut settings = Settings::default();
        let stream = Stream::main("ch:team".to_owned());
        settings.muted.set(&stream, true);
        let target = MuteTarget {
            location: DaemonLocation::Local {
                directory: "/fixture".into(),
            },
            identity: "same identity".to_owned(),
        };
        let rules: Vec<_> = settings.muted.rules().cloned().collect();
        settings
            .mute_imports
            .record(&settings.muted, &target, &rules);
        let mut desktop = DesktopMutes::from_settings(&settings);
        desktop.target = Some(target);
        desktop.policy = Policy::Daemon(Mutes::default());
        assert!(!desktop.effective().lists(&stream));
        desktop.policy = Policy::Legacy;
        assert!(desktop.effective().lists(&stream));
        desktop.legacy.set(&stream, false);
        assert!(!desktop.effective().lists(&stream));
        desktop.legacy.set(&stream, true);
        assert!(desktop.effective().lists(&stream));
    }
}
