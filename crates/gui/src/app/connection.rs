//! The attached daemon: workspace snapshots, read positions, and the
//! daemon, peer and mailbox settings.

use std::path::PathBuf;

use airc_api::api::{ChannelKind, Request};
use airc_api::client::Error;

use crate::daemon::{Anchor, Query, Stream, Workspace};
use crate::reference::local;

use super::events::WORKSPACE_REFRESH;
use super::writes::PendingWrite;
use super::{App, Chat, error_text};

impl Chat {
    pub(super) fn connection_changed(&mut self) {
        if let Some(window) = &mut self.app.channel_window {
            window.reset_guide();
        }
    }

    pub(super) fn receive_workspace(&mut self, result: Box<Result<Workspace, Error>>) {
        self.workspace_poll.busy = false;
        match *result {
            Ok(mut workspace) => {
                let fresh_identity = self
                    .app
                    .workspace
                    .as_ref()
                    .is_some_and(|old| old.identity.identity != workspace.identity.identity);
                if fresh_identity {
                    self.stash_drafts();
                    self.clear_connection_caches();
                    self.app = App::default();
                    self.alerts.reset_identity();
                    self.ignores_poll.invalidate();
                }
                if self.app.workspace.is_none() {
                    crate::forge::preview::github::select(
                        &self.ctx,
                        self.location(),
                        &workspace.identity.identity,
                    );
                    self.select_mute_target(&workspace.identity.identity);
                    self.restore_drafts(&workspace.identity.identity);
                }
                if !self.app.online {
                    self.remote_channels_changed();
                    self.page_poll.invalidate();
                    self.group_poll.invalidate();
                    self.detail_poll.invalidate();
                    self.activity_poll.invalidate();
                }
                self.app.online = true;
                self.app.connection_error = None;
                workspace
                    .channels
                    .retain(|held| !self.channel_deleted(&held.channel));
                let channels_changed = self
                    .app
                    .workspace
                    .as_ref()
                    .is_none_or(|old| old.channels != workspace.channels);
                if channels_changed {
                    self.remote_channels_changed();
                    self.activity_poll.invalidate();
                }
                let current = self.app.stream.as_ref().and_then(|stream| {
                    workspace
                        .channels
                        .iter()
                        .find(|held| held.channel == stream.channel)
                });
                let previous = self.app.channel();
                let vanished = current.is_none() && previous.is_some();
                let new_archive = current
                    .and_then(|held| held.archive_proof.as_ref())
                    .is_some_and(|proof| {
                        previous.and_then(|held| held.archive_proof.as_ref()) != Some(proof)
                    });
                if let Some(page) = &workspace.introductions
                    && let Some(previous) = self
                        .app
                        .workspace
                        .as_ref()
                        .and_then(|w| w.introductions.as_ref())
                    && super::introductions::new_decline(previous, page)
                {
                    self.app.note = Some(("An introduction was declined.".into(), false));
                }
                let old = self.app.workspace.replace(workspace);
                if vanished {
                    self.clear_closed_history();
                    self.set_stream(None);
                } else if new_archive {
                    self.clear_closed_history();
                    self.group_poll.invalidate();
                    self.detail_poll.invalidate();
                } else if channels_changed {
                    self.refresh_forward_sources(old.as_ref().map_or(&[], |w| &w.channels));
                }
                self.refresh_deleted_countdowns();
                self.app.refresh_forge(&self.ctx);
                self.ask_direct_names();
                self.ask_group_names();
                self.refresh_own_face();
                if self.app.stream.is_none()
                    && let Some(channel) = self
                        .app
                        .workspace
                        .as_ref()
                        .and_then(|w| w.channels.iter().max_by_key(|channel| channel.unread))
                {
                    self.select(Stream::main(channel.channel.clone()));
                } else if channels_changed {
                    self.app.rebuild_sidebar();
                }
            }
            Err(error) => {
                local::clear(&self.ctx);
                self.app.online = false;
                self.app.connection_error = Some(error_text(&error));
                if let Some(window) = &mut self.app.channel_window {
                    window.reset_guide();
                }
            }
        }
    }

    pub(super) fn receive_ack(&mut self, stream: Stream, result: Result<u64, Error>) {
        self.app.pending_acks = self.app.pending_acks.saturating_sub(1);
        match result {
            Ok(position) => {
                self.app.ack_retry = None;
                if self.app.stream.as_ref() == Some(&stream)
                    && let Some(page) = &mut self.app.timeline.page
                {
                    page.cursor = page.cursor.max(position);
                }
                self.workspace_poll.invalidate();
                self.activity_poll.invalidate();
            }
            Err(error) => {
                self.app.ack_retry = Some(self.now + WORKSPACE_REFRESH);
                self.app.note = Some((error_text(&error), true));
            }
        }
    }

    pub(super) fn acknowledge(&mut self, stream: Stream, position: u64) {
        if self.app.stream.as_ref() == Some(&stream)
            && self.app.held_unread.is_none()
            && self.app.pending_jump.is_none()
            && self.app.anchor == Anchor::Latest
            && self.app.timeline.live_end_known()
            && self.app.pending_acks == 0
            && self.app.ack_retry.is_none_or(|at| at <= self.now)
        {
            self.mark_read(stream, Some(position));
        }
    }

    pub(super) fn switch_to(&mut self, directory: PathBuf) {
        if let Err(error) = self.switch_daemon(&directory) {
            self.report_connection_error(&error);
        }
    }

    pub(super) fn connect_profile(&mut self, profile: crate::RemoteDaemon) {
        if let Err(error) = self.connect_ssh(profile) {
            self.report_connection_error(&error);
        }
    }

    pub(super) fn add_direct_peer(&mut self, addr: String, retry: bool) {
        self.begin_write(
            Request::PeerAdd(airc_api::api::op::PeerAdd { addr }),
            PendingWrite::DirectPeer(retry),
        );
    }

    pub(super) fn retry_mailbox(&mut self, channel: String, addr: String) {
        self.begin_write(
            Request::MailboxRetry(airc_api::api::op::MailboxRetry { channel, addr }),
            PendingWrite::MailboxRetry,
        );
    }

    pub(super) fn close_settings(&mut self) {
        self.app.settings = None;
        self.connections.connecting = None;
    }

    /// Asks once for the cards of each listed group, so that the desktop
    /// knows the names of participants in groups it has not opened.
    fn ask_group_names(&mut self) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        let groups: Vec<String> = workspace
            .channels
            .iter()
            .filter(|channel| channel.kind == ChannelKind::Group)
            .filter(|channel| !self.app.groups_asked.contains(&channel.channel))
            .map(|channel| channel.channel.clone())
            .collect();
        if !groups.is_empty() && self.lookup(Query::GroupNames(groups.clone())) {
            self.app.groups_asked.extend(groups);
        }
    }

    /// Asks for the names of direct-channel members that no card read so
    /// far has named, so the sidebar shows names before a channel is
    /// opened.
    fn ask_direct_names(&mut self) {
        let Some(workspace) = &self.app.workspace else {
            return;
        };
        let direct: Vec<_> = workspace
            .channels
            .iter()
            .filter(|channel| channel.kind == ChannelKind::Direct)
            .filter_map(|channel| Some((channel.channel.clone(), channel.peer.clone()?)))
            .collect();
        let held: Vec<String> = direct.iter().map(|(channel, _)| channel.clone()).collect();
        let (asked, asked_with) = &mut self.app.names_asked;
        if *asked_with != held {
            asked.clear();
            *asked_with = held;
        }
        let wanted: Vec<_> = direct
            .into_iter()
            .filter(|(_, peer)| !self.app.known.contains_key(peer) && !asked.contains(peer))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let peers: Vec<String> = wanted.iter().map(|(_, peer)| peer.clone()).collect();
        if self.lookup(Query::DirectNames(wanted)) {
            self.app.names_asked.0.extend(peers);
        }
    }
}
