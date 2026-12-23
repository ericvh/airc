//! Local private identities for ADR 0078. No provisioned directory contains
//! the request, the primary identity or a delegation from it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use airc_crypto::{Entropy, OsEntropy, PublicKey, Registry};
use airc_net::iroh::endpoint_of;
use airc_net::{PeerAddr, PeerId, Relays};
use airc_node::Node;
use airc_node::introduction::{
    ContactChoice, PrivateIdentity, RecipientRequest, Response, ResponseStatus,
};
use airc_proto::{
    IdemKey, TransportKind,
    introduction::{Contact, HintedContact, delivery::Capability},
};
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
    Delivered(Box<Contact>, Vec<String>),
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
    let ResponseStatus::Received {
        identity,
        peer,
        route_hints,
    } = journal
        .respond_to_introduction(primary, &request, Response::RecoverContact, now_ms)
        .map_err(ProvisionError::Journal)??
    else {
        return Err(ProvisionError::Unavailable);
    };
    if identity != saved.identity {
        return Err(ProvisionError::Identity);
    }
    Ok((saved, Handoff::Delivered(peer, route_hints)))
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
        let Handoff::Delivered(peer, route_hints) = &handoff else {
            return Err(ProvisionError::Unavailable);
        };
        check_pending(&paths)?;
        check_blank_profile(&paths)?;
        Some((peer, route_hints))
    };
    let mut private = PrivateParticipant::load_pinned(paths, lock, &saved, passphrase, now_ms)?;
    let key = private.node.private_contact_selector(&saved.identity)?;
    if let Some((peer, route_hints)) = to_install {
        let row = private
            .node
            .seal_private_contact(&saved.identity, peer, route_hints, now_ms)?;
        publish_journal(root, &target, &key, &row)?;
    }
    let row = airc_store::read_private(&target, &key)
        .map_err(airc_state::Error::from)?
        .ok_or(ProvisionError::Identity)?;
    let (contact, hints) = private.node.open_private_contact(&saved.identity, &row)?;
    // Expiry erased the primary's copy. Only the reserved private
    // identity can authenticate its one installed contact slot.
    let matches = match handoff {
        Handoff::Delivered(peer, route_hints) => contact == *peer && hints == route_hints,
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

/// The route hints a daemon shares when its participant consents
/// (ADR 0094): the relays it is configured with, in their configured
/// order, without duplicates and without those a contact cannot carry, at
/// most [`MAX_ROUTE_HINTS`](airc_proto::limits::MAX_ROUTE_HINTS). None on
/// the public relays, which discovery covers, and none without relays:
/// a socket address is never a hint.
pub fn shared_route_hints(relays: &Relays) -> Vec<String> {
    let Relays::Custom(urls) = relays else {
        return Vec::new();
    };
    let mut hints: Vec<String> = Vec::new();
    for url in urls {
        if hints.len() < airc_proto::limits::MAX_ROUTE_HINTS
            && !hints.contains(url)
            && HintedContact::check_hint(url).is_ok()
        {
            hints.push(url.clone());
        }
    }
    hints
}

/// The route to install for an introduced contact so that a dial can
/// reach it through the route hints it carried (ADR 0094), or none. A
/// hint is used only while the contact's endpoint claim is current, only
/// when no address for its endpoint is known, which an explicit peer
/// address or an earlier hint supplies, and only for a relay this daemon
/// is configured with: a dial reaches only hosts the owner chose, as
/// [`Transport::set_mailbox_routes`](airc_net::iroh::Transport::set_mailbox_routes)
/// does for mailbox routes. Discovery still runs beside the route. The
/// route holds relays only, and the peer is still authenticated by its
/// endpoint key and peer authentication.
pub fn hinted_route(
    peer: &Contact,
    route_hints: &[String],
    configured: &Relays,
    known: bool,
    now_ms: u64,
) -> Option<PeerAddr> {
    let Relays::Custom(urls) = configured else {
        return None;
    };
    let same = |a: &str, b: &str| a.trim_end_matches('/') == b.trim_end_matches('/');
    let relays: Vec<String> = route_hints
        .iter()
        .filter(|hint| urls.iter().any(|url| same(url, hint)))
        .cloned()
        .collect();
    (!known
        && !relays.is_empty()
        && peer.route.transport == TransportKind::Iroh
        && peer.route.not_after_ms > now_ms)
        .then(|| PeerAddr {
            peer: PeerId(peer.route.node_id.clone()),
            relays,
            direct: Vec::new(),
        })
}

/// The endpoints of introduced contacts a daemon has received, each with
/// the end of its endpoint claim. A received contact's endpoint is a sync
/// target, as a saved peer is, until the claim ends, whether or not it
/// carried route hints: without a hinted route, discovery finds its
/// address. Held in memory: the startup scan receives the contacts again.
#[derive(Default)]
pub struct IntroducedPeers {
    until: BTreeMap<PeerId, u64>,
}

impl IntroducedPeers {
    /// Records the endpoint of an introduced contact as a sync target
    /// while its endpoint claim is current, and returns the route of
    /// [`hinted_route`] for the transport, if any.
    pub fn receive(
        &mut self,
        peer: &Contact,
        route_hints: &[String],
        configured: &Relays,
        known: bool,
        now_ms: u64,
    ) -> Option<PeerAddr> {
        if peer.route.transport == TransportKind::Iroh && peer.route.not_after_ms > now_ms {
            let until = self
                .until
                .entry(PeerId(peer.route.node_id.clone()))
                .or_default();
            *until = (*until).max(peer.route.not_after_ms);
        }
        hinted_route(peer, route_hints, configured, known, now_ms)
    }

    /// The endpoints to sync with: those whose endpoint claim is current.
    pub fn targets(&self, now_ms: u64) -> impl Iterator<Item = &PeerId> {
        self.until
            .iter()
            .filter(move |(_, until)| **until > now_ms)
            .map(|(peer, _)| peer)
    }
}

/// How long an introducer that starts an introduction waits for a
/// recipient's first capability before it fixes the request version, and
/// how long a route without route-hint support must have been held before
/// it decides version 1 (ADR 0094). Shorter than a desktop call may take,
/// so the start still answers within one.
pub const ROUTE_HINT_WAIT_MS: u64 = 4_000;

/// A capability held for an identity.
struct Held {
    cap: Capability,
    /// Until when the route's daemon stated route-hint support: the end of
    /// its latest version 2 capability, or 0.
    hinted_until: u64,
    /// When a capability from the route's daemon, the same endpoint and
    /// KEM key, was first observed.
    first_seen: u64,
}

/// The capabilities a daemon holds for introductions, one per identity,
/// and whether each identity advertised route-hint support (ADR 0094). A
/// supporting daemon advertises version 2 then version 1 as two datagrams
/// that can arrive in either order; the later one becomes the route, and
/// the support lasts as long as the version 2 capability does. Held in
/// memory: a restart learns them again.
#[derive(Default)]
pub struct IntroductionRoutes {
    routes: BTreeMap<PublicKey, Held>,
}

impl IntroductionRoutes {
    /// Records a capability verified at `at`. Returns whether it is the
    /// first from its identity or renews the route by more than three
    /// seconds, the cue to advertise in reply.
    pub fn observe(&mut self, cap: Capability, at: u64) -> bool {
        let prior = self.routes.get(&cap.route.identity);
        let first = prior.is_none_or(|held| {
            cap.route.not_after_ms > held.cap.route.not_after_ms.saturating_add(3_000)
        });
        let same = prior
            .filter(|held| held.cap.route.node_id == cap.route.node_id && held.cap.kem == cap.kem);
        let hinted_until = if cap.route_hints {
            cap.route.not_after_ms
        } else {
            same.map_or(0, |held| held.hinted_until)
        };
        let first_seen = same.map_or(at, |held| held.first_seen);
        self.routes.insert(
            cap.route.identity.clone(),
            Held {
                cap,
                hinted_until,
                first_seen,
            },
        );
        first
    }

    /// The route to an identity, if one is held.
    pub fn get(&self, identity: &PublicKey) -> Option<&Capability> {
        self.routes.get(identity).map(|held| &held.cap)
    }

    /// Whether a route to an identity is held.
    pub fn contains(&self, identity: &PublicKey) -> bool {
        self.routes.contains_key(identity)
    }

    /// The number of routes held.
    pub fn len(&self) -> usize {
        self.routes.len()
    }

    /// Whether no route is held.
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// The routes held.
    pub fn routes(&self) -> impl Iterator<Item = &Capability> {
        self.routes.values().map(|held| &held.cap)
    }

    /// Drops the routes that ended at `at`.
    pub fn expire(&mut self, at: u64) {
        self.routes
            .retain(|_, held| held.cap.route.not_after_ms > at);
    }

    /// Whether an identity's current route came with route-hint support.
    pub fn route_hints(&self, identity: &PublicKey, at: u64) -> bool {
        self.routes
            .get(identity)
            .is_some_and(|held| held.cap.route.not_after_ms > at && held.hinted_until > at)
    }

    /// Whether an introducer issues version 2 requests to this pair: only
    /// when both recipients advertised route-hint support.
    pub fn allow_route_hints(&self, pair: [&PublicKey; 2], at: u64) -> bool {
        pair.iter().all(|identity| self.route_hints(identity, at))
    }

    /// Until when an introducer that started at `since` waits, as of `at`,
    /// before it fixes the request version; `None` once it stops. It waits
    /// while a recipient is undecided: it has no current route, or its
    /// current route without route-hint support was first observed less
    /// than [`ROUTE_HINT_WAIT_MS`] ago, since the version 2 capability of
    /// the same advertisement can still follow. A route without support
    /// held that long decides version 1 and ends the wait. The wait never
    /// lasts past `since` plus [`ROUTE_HINT_WAIT_MS`].
    pub fn route_hint_wait(&self, pair: [&PublicKey; 2], since: u64, at: u64) -> Option<u64> {
        let mut until = since.saturating_add(ROUTE_HINT_WAIT_MS);
        let mut undecided = false;
        for identity in pair {
            match self
                .routes
                .get(identity)
                .filter(|held| held.cap.route.not_after_ms > at)
            {
                Some(held) if held.hinted_until > at => {}
                Some(held) => {
                    undecided = true;
                    until = until.min(held.first_seen.saturating_add(ROUTE_HINT_WAIT_MS));
                }
                None => undecided = true,
            }
        }
        (undecided && at < until).then_some(until)
    }
}
