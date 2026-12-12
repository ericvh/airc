//! Signs an exact lifecycle statement with a stopped authority's key.

use std::io;

use airc_crypto::{PublicKey, Registry};
use airc_proto::Signed;
use airc_proto::lifecycle::{LifecycleApproval, LifecycleDraft};
use secrecy::SecretString;

use super::{Journal, Keys, Paths, Saved, io_at, signing};
use crate::Error;
use crate::owner_contacts::offline_authority;

/// Approves a draft with the primary identity of a stopped state directory.
/// The daemon lock covers key loading, authority replay, and signing. The
/// optional observer names the original seat to endorse as.
pub fn approve_lifecycle(
    paths: &Paths,
    passphrase: Option<&SecretString>,
    draft: &LifecycleDraft,
    observer: Option<&PublicKey>,
    registry: Registry,
) -> Result<Signed<LifecycleApproval>, Error> {
    let _lock = crate::local::claim_stopped_daemon(paths).map_err(|error| {
        if error.kind() == io::ErrorKind::AddrInUse {
            Error::Running(paths.dir.clone())
        } else {
            Error::State(io_at(&paths.dir.join("daemon.lock"))(error))
        }
    })?;
    let Keys { identity, kem, .. } = Keys::load(paths, passphrase)?;
    let chain = crate::identity::stored_chain(paths)?;
    let saved = Saved::load(paths)?;
    let (mut journal, contents) = Journal::open(paths)?;
    let at = airc_runtime::driver::now_ms();
    let mut node = offline_authority(paths, registry, |node| {
        node.add_identity(identity.clone(), kem, &chain, at)?;
        saved.track_channels(node);
        node.restore_journal(contents.checkpoint.as_ref(), contents.records)?;
        node.restored();
        crate::history_files::restore(paths, node);
        Ok::<(), Error>(())
    })?;
    let marker = signing::check(paths, &mut node, signing::Scope::Full, at)?;
    journal.append(&node.take_stored())?;
    marker.write(paths)?;
    Ok(node.approve_lifecycle_draft(draft, observer, &identity)?)
}
