//! Compose daemon rules with the desktop rules awaiting explicit import.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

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
    check_after: Option<Instant>,
    checking: bool,
    retry_cleanup: BTreeSet<String>,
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
            check_after: None,
            checking: false,
            retry_cleanup: BTreeSet::new(),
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
        self.mutes.legacy.forget(&self.deleted_channels);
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
        self.mutes.legacy.forget(&self.deleted_channels);
        self.mutes.imports.clone_from(&settings.mute_imports);
        self.refresh_mutes();
    }

    /// Check only cached channels absent from the pinned daemon's workspace.
    pub(super) fn check_remote_deletions(&mut self) {
        let Some(tunnel) = &self.remote else { return };
        let Some(target) = &self.mutes.target else {
            return;
        };
        if !self.app.online
            || target.identity != tunnel.profile.identity
            || self.mutes.checking
            || self.mutes.check_after.is_some_and(|due| self.now < due)
        {
            return;
        }
        let retry = Duration::from_secs(60);
        self.mutes.check_after = Some(self.now + retry);
        let mut missing: BTreeSet<_> = self
            .countdowns
            .channels()
            .chain(
                self.mutes
                    .imports
                    .handled(target)
                    .map(|m| m.channel.as_str()),
            )
            .filter_map(airc_api::text::parse_channel)
            .map(|id| airc_api::text::channel(&id))
            .collect();
        for held in self.app.channels() {
            missing.remove(&held.channel);
        }
        missing.extend(self.mutes.retry_cleanup.iter().cloned());
        if !missing.is_empty() {
            self.ctx.request_repaint_after(retry);
            self.mutes.checking = self.lookup(Query::CheckDeletions(target.clone(), missing));
        }
    }

    pub(super) fn remote_deletion(&mut self, channel: String) {
        // A countdown can end before the first workspace reply.
        if let Some(tunnel) = &self.remote {
            let target = MuteTarget {
                location: self.location(),
                identity: tunnel.profile.identity.clone(),
            };
            self.finish_remote_deletions(target, BTreeSet::from([channel]));
        }
    }

    pub(super) fn remote_channels_changed(&mut self) {
        self.mutes.check_after = None;
    }

    pub(super) fn finish_remote_deletions(
        &mut self,
        target: MuteTarget,
        deleted: BTreeSet<String>,
    ) {
        self.mutes.checking = false;
        if deleted.is_empty()
            || self.location() != target.location
            || self
                .remote
                .as_ref()
                .is_none_or(|t| t.profile.identity != target.identity)
        {
            return;
        }
        self.deleted_channels.extend(deleted.iter().cloned());
        self.forget_deleted_countdowns();
        self.forget_deleted_forwards();
        self.mutes.legacy.forget(&deleted);
        self.mutes.imports.forget(&target, &deleted);
        self.refresh_mutes();
        // Preserve other desktop sessions' updates under the settings lock.
        let result = Settings::update(&self.paths, |settings| {
            settings
                .deleted_remote_channels
                .entry(target.identity.clone())
                .or_default()
                .extend(deleted.iter().cloned());
            settings.mute_imports.forget(&target, &deleted);
            if let Some(items) = settings.remote_countdowns.get_mut(&target.identity) {
                items.retain(|item| {
                    !item
                        .channel
                        .as_deref()
                        .is_some_and(|c| crate::settings::includes_deleted_channel(&deleted, c))
                });
                if items.is_empty() {
                    settings.remote_countdowns.remove(&target.identity);
                }
            }
        });
        if let Err(error) = result {
            self.mutes.retry_cleanup.extend(deleted);
            self.app.note = Some((
                literal(
                    &format!("Could not clean up remote notifications: {error}"),
                    false,
                ),
                true,
            ));
        } else {
            self.mutes
                .retry_cleanup
                .retain(|channel| !deleted.contains(channel));
        }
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
                    deleted = active
                        && (settings.local_channel_deleted(&stream.channel)
                            || self.channel_deleted(&stream.channel));
                    if !deleted {
                        settings.muted.set(stream, active);
                    }
                    kept = Some(settings.muted.clone());
                }) {
                    Ok(()) => {
                        self.mutes.legacy = kept.expect("settings were updated");
                        self.mutes.legacy.forget(&self.deleted_channels);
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
                if matches!(target.location, crate::settings::DaemonLocation::Ssh { .. })
                    && let Some(deleted) = settings.deleted_remote_channels.get(&target.identity)
                {
                    settings.mute_imports.forget(target, deleted);
                }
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
