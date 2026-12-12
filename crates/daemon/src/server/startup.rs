//! What `run` does before the daemon serves: the node built from the keys
//! and the journal, with the sub-identities and the saved local state
//! restored into it.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_net::iroh::Transport;
use airc_node::Node;
use airc_proto::TransportKind;

use super::{Core, Error, now, subs};
use crate::identity::Identity;
use crate::state::{self, Journal, Keys, Paths, Profile, SubStore};
use crate::text;

/// What `run` reads from the state directory before the node exists.
pub(super) struct Loaded {
    pub(super) profile: Profile,
    pub(super) store: SubStore,
    pub(super) identity: Identity,
    pub(super) saved: state::PreparedSaved,
    pub(super) journal: (Journal, state::JournalContents),
    pub(super) pairings: crate::owner_contacts::Pairings,
}

/// Builds the node from the keys and the journal, restores the
/// sub-identities still admitted and the saved local state, and finishes
/// the upgrades of the state files.
pub(super) fn prepare_core(
    paths: &Paths,
    transport: &Transport,
    registry: Registry,
    keys: Keys,
    loaded: Loaded,
    restored: bool,
) -> Result<(PublicKey, Core), Error> {
    let Loaded {
        profile,
        mut store,
        identity,
        saved,
        journal: (mut journal, contents),
        pairings,
    } = loaded;
    let mut node = Node::new(
        registry,
        transport.peer_id(),
        TransportKind::Iroh,
        Box::new(OsEntropy),
    );
    let me = node.add_identity(keys.identity, keys.kem, &identity.chain, now())?;
    // The sub-identities held: those whose keys open and whose
    // sub-delegation has not ended. The others are dropped from the file;
    // the node removes from its channel what it issued and has ended.
    let mut held = BTreeMap::new();
    for record in &store.records {
        let Some((secret, kem)) = store.keys(record) else {
            continue;
        };
        let Some((public, sub)) = subs::held(record, &secret, &kem, now()) else {
            continue;
        };
        if node
            .add_identity(secret, kem, &sub.identity.chain, now())
            .is_ok()
        {
            held.insert(public, sub);
        }
    }
    saved.current().track_channels(&mut node);
    node.restore_journal(contents.checkpoint.as_ref(), contents.records)?;
    node.restored();
    crate::history_files::restore(paths, &mut node);
    held.retain(|identity, helper| {
        if let Some((generation, end)) = helper.effective_admission(&mut node, identity)
            && end > now()
        {
            helper.generation = Some(generation);
            helper.admission.send_replace(end);
            return true;
        }
        node.remove_identity(identity);
        false
    });
    let owner_routes = pairings
        .install(&mut node, transport)
        .map_err(Error::OwnerContacts)?;
    let owner_pins = pairings.peer_auth_pins();
    let mut saved = state::finish_upgrades(paths, saved, &mut store, |identity| {
        held.contains_key(identity)
    })?;
    let previous_mutes = saved.mutes.len();
    saved.mutes.retain(|token, _| {
        text::parse_identity(token)
            .is_some_and(|identity| identity == me || held.contains_key(&identity))
    });
    if saved.mutes.len() != previous_mutes {
        saved.store(paths)?;
    }
    restore_thread_watches(&mut node, &saved.thread_watches);
    restore_reads(&mut node, &me, &saved.cursors, &saved.sub_cursors);
    for (identity, reads) in &saved.subs {
        if let Some(identity) = text::parse_identity(identity).filter(|i| held.contains_key(i)) {
            restore_reads(&mut node, &identity, &reads.cursors, &reads.sub_cursors);
        }
    }
    for token in &saved.peers {
        if let Some(addr) = text::parse_peer_addr(token) {
            let _ = transport.add_peer(&addr);
        }
    }

    let marker = state::signing::check(paths, &mut node, state::signing::Scope::Full, now())?;
    let mut web = super::web::State::load(&journal, paths)?;
    let mut compact = super::compact::State::load(&journal, paths)?;
    let mut join_observations = super::join::State::load(&journal, paths)?;
    if join_observations.seed(&saved, &compact, now()) {
        join_observations.store(&mut journal, paths)?;
    }
    let stored = node.take_stored();
    if restored || marker.restored {
        close_restored_introductions(&mut journal, &mut node, &me)?;
        web.invalidate_all();
        web.store(&mut journal, &[])?;
        compact.after_restore();
        compact.store(&mut journal, &stored, None)?;
    } else {
        journal.append(&stored)?;
    }
    marker.write(paths)?;
    journal.replace_clear_notices(&mut node)?;
    node.prepare_addressing();
    Ok((
        me,
        Core {
            node,
            identity,
            subs: held,
            store,
            saved,
            owner_routes,
            owner_pins,
            profile,
            token_name: None,
            owner_changes: Default::default(),
            arrivals: Default::default(),
            journal,
            lifecycle_uploads: Default::default(),
            join_observations,
            introductions: Default::default(),
            suggestion: None,
            web,
            compact,
            contact_references: Default::default(),
            invitation_approvals: Default::default(),
            compact_running: Default::default(),
            compact_retry_cursor: None,
            journal_failed: false,
            signing_recorded: None,
            signing_due: false,
            signing_released: Vec::new(),
            history_export: None,
            reclaimed_history: BTreeSet::new(),
            history_cleanup_retry: None,
        },
    ))
}

// Run before recording the new restore marker. A retry can safely close
// rows again after an interruption. No restored approval can sign a release.
fn close_restored_introductions(
    journal: &mut Journal,
    node: &mut Node,
    actor: &PublicKey,
) -> Result<(), Error> {
    use airc_node::introduction::{Action, IntroductionRecord, Response};
    let mut after = None;
    loop {
        let reader = node.introduction_reader(actor)?;
        let page = journal.introduction_page(&reader, after.as_ref())??;
        for row in page.records {
            match row {
                IntroductionRecord::Coordinator(saved) => {
                    journal.resume_introduction(node, &saved, Action::Restore, now())??;
                }
                IntroductionRecord::Recipient(handle) => {
                    journal.respond_to_introduction(node, &handle, Response::Restore, now())??;
                }
            }
        }
        let Some(next) = page.next else { return Ok(()) };
        after = Some(next);
    }
}

/// Restores the thread choices saved by identity, channel, and thread.
fn restore_thread_watches(node: &mut Node, watches: &BTreeMap<String, state::ThreadWatches>) {
    for (identity, channels) in watches {
        let Some(identity) = text::parse_identity(identity) else {
            continue;
        };
        for (token, threads) in channels {
            let Some(id) = text::parse_channel(token) else {
                continue;
            };
            for (root, choice) in threads {
                if let Some(root) = text::parse_message(root) {
                    node.restore_thread_choice(&identity, &id, root, *choice);
                }
            }
        }
    }
}

/// Restores the read cursors of `identity`: per channel, and per
/// sub-channel stream.
fn restore_reads(
    node: &mut Node,
    identity: &PublicKey,
    cursors: &BTreeMap<String, u64>,
    sub_cursors: &BTreeMap<String, BTreeMap<String, u64>>,
) {
    for (token, position) in cursors {
        if let Some(id) = text::parse_channel(token) {
            node.ack(identity, &id, *position);
        }
    }
    for (token, cursors) in sub_cursors {
        let Some(id) = text::parse_channel(token) else {
            continue;
        };
        for (sub, position) in cursors {
            if let Some(sub) = text::parse_message(sub) {
                node.ack_in(identity, &id, Some(&sub), *position);
            }
        }
    }
}
