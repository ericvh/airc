//! Local private identities for ADR 0078. No provisioned directory contains
//! the request, the primary identity or a delegation from it.

use std::fs;
use std::path::Path;

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::iroh::endpoint_of;
use airc_node::Node;
use airc_node::introduction::{
    ContactChoice, PrivateIdentity, RecipientRequest, Response, ResponseStatus,
};
use airc_proto::{IdemKey, TransportKind, introduction::Contact};
use airc_state::{Paths, files, io_at};
use secrecy::{ExposeSecret, SecretString};

use crate::state::{Journal, Keys, Profile};

/// Failure to prepare the separate state directory for an introduction.
#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    /// The primary journal failed. Stop the driver.
    #[error(transparent)]
    Journal(airc_state::Error),
    /// A private directory or its journal could not be used.
    #[error(transparent)]
    State(#[from] airc_state::Error),
    /// A request, reservation or identity was rejected.
    #[error(transparent)]
    Node(#[from] airc_node::Error),
    /// The recipient cannot currently accept this request.
    #[error("introduction is not available for a private identity")]
    Unavailable,
    /// The selected directory cannot safely supply the reserved identity.
    #[error("private introduction identity is missing, changed or not isolated")]
    Identity,
    /// Do not create a private identity under an empty passphrase.
    #[error("a private identity requires a non-empty passphrase")]
    EmptyPassphrase,
}

/// A pending identity used only to sign the selected contact. Drop this
/// handle to release its lock and call [`install_private_handoff`] after
/// delivery. Start the daemon only on the directory returned by that call.
pub struct PrivateParticipant {
    paths: Paths,
    node: Node,
    identity: PublicKey,
    _lock: fs::File,
}

impl PrivateParticipant {
    /// Location of the pending keys. This directory is not ready for launch.
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Local identifier to show when asking the owner for permission.
    pub fn identity(&self) -> &PublicKey {
        &self.identity
    }

    /// The private choice for an explicit acceptance of the pinned request.
    pub fn choice(&self) -> ContactChoice<'_> {
        ContactChoice::Private(&self.node, &self.identity)
    }

    fn from_keys(
        paths: Paths,
        keys: Keys,
        lock: fs::File,
        now_ms: u64,
    ) -> Result<Self, ProvisionError> {
        let mut node = Node::new(
            Registry::default(),
            endpoint_of(&keys.endpoint),
            TransportKind::Iroh,
            Box::new(OsEntropy),
        );
        let identity = node.add_identity(keys.identity, keys.kem, &[], now_ms)?;
        Ok(Self {
            paths,
            node,
            identity,
            _lock: lock,
        })
    }

    fn reopen(
        root: &Path,
        saved: &PrivateIdentity,
        passphrase: &SecretString,
        now_ms: u64,
    ) -> Result<Self, ProvisionError> {
        let paths = directory(root, saved.directory)?;
        let lock = claim_pending(&paths)?;
        check_blank_profile(&paths)?;
        Self::load_pinned(paths, lock, saved, passphrase, now_ms)
    }

    fn load_pinned(
        paths: Paths,
        lock: fs::File,
        saved: &PrivateIdentity,
        passphrase: &SecretString,
        now_ms: u64,
    ) -> Result<Self, ProvisionError> {
        check_path(&paths.keys(), false)?;
        let public = Keys::public(&paths)?;
        if !public.protected || public.identity != saved.identity || public.kem != saved.kem {
            return Err(ProvisionError::Identity);
        }
        let keys = Keys::load(&paths, Some(passphrase))?;
        let private = Self::from_keys(paths, keys, lock, now_ms)?;
        if saved.transport != TransportKind::Iroh
            || private.node.peer_id().0 != saved.endpoint
            || private.identity != saved.identity
            || private.node.kem_key(&private.identity)? != saved.kem
        {
            return Err(ProvisionError::Identity);
        }
        Ok(private)
    }
}

// Before consent the private daemon must never have run. In particular,
// never substitute a blank in-memory node for a journal with a signing hold.
fn claim_pending(paths: &Paths) -> Result<fs::File, ProvisionError> {
    check_path(&paths.dir, true)?;
    let lock = crate::local::claim_stopped_daemon(paths).map_err(io_at(&paths.dir))?;
    check_pending(paths)?;
    Ok(lock)
}

fn check_pending(paths: &Paths) -> Result<(), ProvisionError> {
    for entry in fs::read_dir(&paths.dir).map_err(io_at(&paths.dir))? {
        let entry = entry.map_err(io_at(&paths.dir))?;
        if !matches!(
            entry.file_name().to_str(),
            Some("keys.json" | "keys.lock" | "daemon.lock" | "profile.json")
        ) {
            return Err(ProvisionError::Identity);
        }
        check_path(&entry.path(), false)?;
    }
    Ok(())
}

fn check_blank_profile(paths: &Paths) -> Result<(), ProvisionError> {
    check_path(&paths.profile(), false)?;
    let profile = Profile::load(paths)?;
    if profile.card.is_some()
        || profile.status.is_some()
        || profile.card_revision != 0
        || profile.status_revision != 0
        || !profile.published.is_empty()
    {
        return Err(ProvisionError::Identity);
    }
    Ok(())
}

fn check_path(path: &Path, dir: bool) -> Result<(), ProvisionError> {
    let meta = path.symlink_metadata().map_err(io_at(path))?;
    if !files::owner_only(&meta) || !(if dir { meta.is_dir() } else { meta.is_file() }) {
        return Err(ProvisionError::Identity);
    }
    Ok(())
}

fn directory(root: &Path, id: IdemKey) -> Result<Paths, ProvisionError> {
    let paths = Paths::at(root.join(crate::text::hex(&id.0)));
    #[cfg(unix)]
    std::os::unix::net::SocketAddr::from_pathname(paths.socket())
        .map_err(io_at(&paths.socket()))?;
    Ok(paths)
}

/// Create or reopen the reserved private identity in an existing owner-only
/// directory. The caller supplies the same local root and private passphrase
/// on retry. No decision is made here. Approval and agent permission remain
/// separate operations. Run this blocking operation outside the async executor.
///
/// A write failure may leave an unreferenced directory. Preserve its keys
/// until the caller has resolved the journal outcome.
pub fn provision_private_identity(
    journal: &mut Journal,
    primary: &mut Node,
    request: &RecipientRequest,
    root: &Path,
    passphrase: &SecretString,
    now_ms: u64,
) -> Result<PrivateParticipant, ProvisionError> {
    if passphrase.expose_secret().is_empty() {
        return Err(ProvisionError::EmptyPassphrase);
    }
    check_path(root, true)?;
    match journal
        .respond_to_introduction(primary, request, Response::PrivateIdentity, now_ms)
        .map_err(ProvisionError::Journal)??
    {
        ResponseStatus::PrivateIdentity(saved) => {
            return PrivateParticipant::reopen(root, &saved, passphrase, now_ms);
        }
        ResponseStatus::Waiting => {}
        _ => return Err(ProvisionError::Unavailable),
    }
    let mut id = IdemKey([0; 16]);
    OsEntropy.fill(&mut id.0).map_err(airc_state::Error::from)?;
    let paths = directory(root, id)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&paths.dir).map_err(io_at(&paths.dir))?;
    files::sync_parent(&paths.dir).map_err(io_at(&paths.dir))?;
    let lock = claim_pending(&paths)?;
    let keys =
        Keys::create_with_suite(&paths, request.request().recipient.suite, Some(passphrase))?;
    Profile::load(&paths)?.store(&paths)?;
    check_blank_profile(&paths)?;
    let private = PrivateParticipant::from_keys(paths, keys, lock, now_ms)?;
    let reserve = Response::PreparePrivate {
        directory: id,
        node: &private.node,
        identity: &private.identity,
    };
    match journal
        .respond_to_introduction(primary, request, reserve, now_ms)
        .map_err(ProvisionError::Journal)??
    {
        ResponseStatus::PrivateIdentity(saved) if saved.directory == id => Ok(private),
        _ => Err(ProvisionError::Unavailable),
    }
}

enum Handoff {
    Delivered(Box<Contact>),
    InstalledOnly { expires_ms: u64 },
}

fn verified_handoff(
    journal: &mut Journal,
    primary: &mut Node,
    actor: &PublicKey,
    selector: &[u8; 48],
    now_ms: u64,
) -> Result<(Box<PrivateIdentity>, Handoff), ProvisionError> {
    let row = journal
        .private(selector)
        .map_err(ProvisionError::Journal)?
        .ok_or(ProvisionError::Unavailable)?;
    let request = primary.recover_introduction_request(actor, selector, &row)?;
    let saved = match journal
        .respond_to_introduction(primary, &request, Response::PrivateIdentity, now_ms)
        .map_err(ProvisionError::Journal)??
    {
        ResponseStatus::PrivateIdentity(saved) => saved,
        ResponseStatus::Expired => {
            let ResponseStatus::PrivateIdentity(saved) = journal
                .respond_to_introduction(
                    primary,
                    &request,
                    Response::ExpiredPrivateIdentity,
                    now_ms,
                )
                .map_err(ProvisionError::Journal)??
            else {
                return Err(ProvisionError::Unavailable);
            };
            return Ok((
                saved,
                Handoff::InstalledOnly {
                    expires_ms: request.request().expires_ms,
                },
            ));
        }
        _ => return Err(ProvisionError::Unavailable),
    };
    let ResponseStatus::Received { identity, peer } = journal
        .respond_to_introduction(primary, &request, Response::RecoverContact, now_ms)
        .map_err(ProvisionError::Journal)??
    else {
        return Err(ProvisionError::Unavailable);
    };
    if identity != saved.identity {
        return Err(ProvisionError::Identity);
    }
    Ok((saved, Handoff::Delivered(peer)))
}

/// Install the authenticated contact before the private daemon's first start.
/// A retry verifies a previous install without modifying the existing journal
/// or returning a provisional signing node. Run on a blocking worker.
pub fn install_private_handoff(
    journal: &mut Journal,
    primary: &mut Node,
    actor: &PublicKey,
    selector: &[u8; 48],
    root: &Path,
    passphrase: &SecretString,
    now_ms: u64,
) -> Result<Paths, ProvisionError> {
    let (saved, handoff) = verified_handoff(journal, primary, actor, selector, now_ms)?;
    check_path(root, true)?;
    let paths = directory(root, saved.directory)?;
    check_path(&paths.dir, true)?;
    let lock = crate::local::claim_stopped_daemon(&paths).map_err(io_at(&paths.dir))?;
    let target = paths.journal();
    let to_install = if target.try_exists().map_err(io_at(&target))? {
        check_path(&target, false)?;
        None
    } else {
        let Handoff::Delivered(peer) = &handoff else {
            return Err(ProvisionError::Unavailable);
        };
        check_pending(&paths)?;
        check_blank_profile(&paths)?;
        Some(peer)
    };
    let mut private = PrivateParticipant::load_pinned(paths, lock, &saved, passphrase, now_ms)?;
    let key = private.node.private_contact_selector(&saved.identity)?;
    if let Some(peer) = to_install {
        let row = private
            .node
            .seal_private_contact(&saved.identity, peer, now_ms)?;
        publish_journal(root, &target, &key, &row)?;
    }
    let row = airc_store::read_private(&target, &key)
        .map_err(airc_state::Error::from)?
        .ok_or(ProvisionError::Identity)?;
    let contact = private.node.open_private_contact(&saved.identity, &row)?;
    // Expiry erased the primary's copy. Only the reserved private
    // identity can authenticate its one installed contact slot.
    let matches = match handoff {
        Handoff::Delivered(peer) => contact == *peer,
        Handoff::InstalledOnly { expires_ms } => contact.route.not_after_ms == expires_ms,
    };
    if !matches {
        return Err(ProvisionError::Identity);
    }
    // Also retry the directory flush if publication succeeded but it failed.
    files::sync_parent(&target).map_err(io_at(&target))?;
    Ok(private.paths)
}

// Stage outside the pending directory. Even a process death before the
// atomic install leaves that directory eligible for another attempt.
fn publish_journal(root: &Path, to: &Path, key: &[u8], row: &[u8]) -> Result<(), ProvisionError> {
    let stage = tempfile::tempdir_in(root).map_err(io_at(root))?;
    let paths = Paths::at(stage.path());
    let (mut journal, _) = Journal::open(&paths)?;
    journal.append_with_private(&[], [airc_store::Change::Put(key, row)])?;
    // A SQLite snapshot includes the WAL. Never publish a bare open database.
    let image = tempfile::NamedTempFile::new_in(stage.path())
        .map_err(io_at(stage.path()))?
        .into_temp_path();
    airc_store::copy(&paths.journal(), &image).map_err(airc_state::Error::from)?;
    image
        .persist_noclobber(to)
        .map_err(|e| io_at(to)(e.error))?;
    Ok(())
}
