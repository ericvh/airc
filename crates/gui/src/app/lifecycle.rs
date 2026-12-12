//! Lifecycle requests and files scoped to an open Channel window.

use std::path::PathBuf;

use crate::channel_window::lifecycle::{Job, Pick, Reply, Target};
use crate::daemon::Query;
use crate::picker::Pending;

use super::{Chat, Picked, writes::PendingWrite};

impl Chat {
    pub(super) fn run_lifecycle(&mut self, job: Job) {
        let Some(target) = self.begin_lifecycle() else {
            return;
        };
        self.dispatch_lifecycle(target, job);
    }

    pub(super) fn choose_lifecycle_file(&mut self, pick: Pick) {
        if self.picking.is_some() {
            return;
        }
        let pending = match pick {
            Pick::LoadProof => Pending::file_named(&self.ctx, "Open a signed lifecycle proof"),
            Pick::SaveDraft(_) => Pending::save_named(&self.ctx, "Save lifecycle draft"),
        };
        if let Some(pending) = pending
            && let Some(target) = self.begin_lifecycle()
        {
            self.picking = Some((Picked::Lifecycle { target, pick }, pending));
        }
    }

    pub(super) fn lifecycle_file_chosen(
        &mut self,
        target: Target,
        pick: Pick,
        path: Option<PathBuf>,
    ) {
        if let Some(path) = path {
            if matches!(pick, Pick::LoadProof)
                && let Some(window) = &mut self.app.channel_window
            {
                window.loading_lifecycle_proof(target.serial);
            }
            self.dispatch_lifecycle(target, pick.job(path));
        } else if let Some(window) = &mut self.app.channel_window {
            window.finish_lifecycle(target.serial, None);
        }
    }

    pub(super) fn finish_lifecycle(&mut self, serial: u64, result: Result<Reply, String>) {
        if matches!(&self.app.pending_write, Some(PendingWrite::Lifecycle(apply)) if *apply == serial)
        {
            self.app.pending_write = None;
        }
        if matches!(&result, Ok(Reply::Applied(_))) {
            self.workspace_poll.invalidate();
            self.group_poll.invalidate();
            self.page_poll.invalidate();
        }
        if let Some(window) = &mut self.app.channel_window {
            window.finish_lifecycle(serial, Some(result));
        }
    }

    fn begin_lifecycle(&mut self) -> Option<Target> {
        if !self.app.online || self.app.pending_write.is_some() {
            return None;
        }
        let identity = self.app.workspace.as_ref()?.identity.identity.clone();
        let window = self.app.channel_window.as_mut()?;
        if window.lifecycle_pending() {
            return None;
        }
        self.lookup_serial += 1;
        window.begin_lifecycle(self.lookup_serial);
        Some(Target {
            serial: self.lookup_serial,
            channel: window.stream().channel.clone(),
            identity,
        })
    }

    fn dispatch_lifecycle(&mut self, target: Target, job: Job) {
        let applying = matches!(job, Job::Apply { .. });
        let serial = target.serial;
        let query = Query::ChannelLifecycle(target, job);
        let queued = if applying {
            let queued = self.enqueue(query);
            if queued {
                self.app.pending_write = Some(PendingWrite::Lifecycle(serial));
            }
            queued
        } else {
            self.lookup(query)
        };
        if !queued {
            self.finish_lifecycle(serial, Err("Could not start the lifecycle request.".into()));
        }
    }
}
