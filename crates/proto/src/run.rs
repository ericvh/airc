//! Runs of entries signed once ([ADR 0090](../../../docs/adr/0090-signed-runs.md)).
//!
//! An author signs consecutive entries of its log in one channel with one
//! signature over the root of a Merkle tree of their IDs, as RFC 9162
//! builds it: leaves and nodes hashed under domains of their own, a tree
//! of `n` leaves split after the largest power of two below `n`. Each entry
//! carries the run's signature and the path from its leaf to the root, so
//! that it verifies alone.

use std::cell::RefCell;
use std::collections::VecDeque;

use airc_crypto::{Digest, PublicKey, Registry, Signature, Suite};
use serde::{Deserialize, Serialize};

use crate::encoding::{check_max, decode_strict, encode};
use crate::{ChannelId, Error, Result, limits};

/// Domain of a leaf: an entry ID.
const LEAF: &str = "airc/run-leaf/v1";
/// Domain of an inner node: two child hashes.
const NODE: &str = "airc/run-node/v1";
/// Domain of the input a run's signature covers.
const RUN: &str = "airc/run/v1";

/// Run signatures verified on this thread, most recent last: a batch of a
/// run's entries checks the signature once.
const VERIFIED_RUNS: usize = 64;

thread_local! {
    /// Run signatures verified on this thread: each signature's name and
    /// the statement it was verified for.
    static VERIFIED: RefCell<VecDeque<(Digest, Digest)>> = const { RefCell::new(VecDeque::new()) };
    /// Names of the run signatures checked since [`begin_batch`]: each is
    /// checked at most once per batch, so that a batch costs at most as
    /// many checks as it holds signatures (ADR 0038, ADR 0090).
    static CHECKED: RefCell<VecDeque<Digest>> = const { RefCell::new(VecDeque::new()) };
}

/// Starts a batch of received entries: a run signature an entry of it
/// fails with is checked again only in a later batch, so that a forged
/// entry spoils no other batch.
pub fn begin_batch() {
    CHECKED.with_borrow_mut(VecDeque::clear);
}

/// What an entry of a run carries in place of a signature of its own: the
/// run's first log position and number of entries, the hashes from the
/// entry's leaf to the run's root, and the author's signature over the run.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RunProof {
    /// Log position of the run's first entry.
    pub first: u64,
    /// Number of entries in the run, at most [`limits::MAX_RUN_ENTRIES`].
    pub count: u32,
    /// Sibling hashes from the entry's leaf to the root, as RFC 9162's
    /// inclusion proof orders them.
    pub path: Vec<Digest>,
    /// The author's signature over the run.
    pub signature: Signature,
}

impl RunProof {
    /// The proof an entry's signature bytes hold.
    pub fn decode(signature: &Signature) -> Result<Self> {
        let proof: Self = decode_strict(&signature.bytes)?;
        if proof.signature.suite != signature.suite {
            return Err(Error::Invalid(
                "a run proof's signature is of another suite",
            ));
        }
        if proof.count == 0 {
            return Err(Error::Invalid("an empty run"));
        }
        check_max("run entries", limits::MAX_RUN_ENTRIES, proof.count as usize)?;
        check_max("run path", path_bound(), proof.path.len())?;
        Ok(proof)
    }

    /// The proof as an entry's signature.
    pub fn to_signature(&self) -> Result<Signature> {
        Ok(Signature::new(self.signature.suite, encode(self)?))
    }
}

/// A run proof read in place from an entry's signature bytes, the run's
/// signature left in them: what verifying an entry of a run checked before
/// needs, without copying the signature.
#[derive(Serialize, Deserialize)]
pub struct ProofView<'a> {
    first: u64,
    count: u32,
    path: Vec<Digest>,
    #[serde(borrow)]
    signature: SignatureView<'a>,
}

/// A signature's suite and bytes, borrowed: encoded as [`Signature`] is.
#[derive(Serialize, Deserialize)]
struct SignatureView<'a> {
    suite: airc_crypto::SuiteId,
    #[serde(borrow)]
    bytes: &'a [u8],
}

impl<'a> ProofView<'a> {
    /// The proof an entry's signature holds, checked as [`RunProof::decode`]
    /// checks it.
    pub fn of(signature: &'a Signature) -> Result<Self> {
        let proof: Self = crate::encoding::decode_strict_borrowed(&signature.bytes)?;
        if proof.signature.suite != signature.suite {
            return Err(Error::Invalid(
                "a run proof's signature is of another suite",
            ));
        }
        if proof.count == 0 {
            return Err(Error::Invalid("an empty run"));
        }
        check_max("run entries", limits::MAX_RUN_ENTRIES, proof.count as usize)?;
        check_max("run path", path_bound(), proof.path.len())?;
        Ok(proof)
    }

    /// The run's signature bytes, in the entry's signature.
    pub fn signature_bytes(&self) -> &'a [u8] {
        self.signature.bytes
    }

    /// Log position of the run's first entry.
    pub fn first(&self) -> u64 {
        self.first
    }

    /// Number of entries in the run.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// The path from the entry's leaf to the run's root.
    pub fn into_path(self) -> Vec<Digest> {
        self.path
    }
}

/// Most hashes a path of a run of [`limits::MAX_RUN_ENTRIES`] holds.
fn path_bound() -> usize {
    limits::MAX_RUN_ENTRIES.next_power_of_two().trailing_zeros() as usize
}

fn hash(suite: &dyn Suite, domain: &str, parts: &[&[u8]]) -> Digest {
    let len = u8::try_from(domain.len()).expect("domain strings are shorter than 256 bytes");
    let mut all: Vec<&[u8]> = Vec::with_capacity(parts.len() + 2);
    all.push(std::slice::from_ref(&len));
    all.push(domain.as_bytes());
    all.extend_from_slice(parts);
    suite.hash(&all)
}

fn leaf(suite: &dyn Suite, id: &Digest) -> Digest {
    hash(suite, LEAF, &[&id.bytes])
}

fn node(suite: &dyn Suite, left: &Digest, right: &Digest) -> Digest {
    hash(suite, NODE, &[&left.bytes, &right.bytes])
}

/// Whether signing `count` entries as a run carries fewer bytes than
/// signing each: each entry's share of the run's signature and its path,
/// a hash for each level of the tree, against a signature of its own.
/// Never with signatures shorter than a few hashes, as classic ones are.
pub fn run_pays(suite: &dyn Suite, count: usize) -> bool {
    if count < 2 {
        return false;
    }
    let levels = count.next_power_of_two().trailing_zeros() as usize;
    // A hash encodes with its suite and length.
    let hash = suite.hash(&[]).bytes.len() + 3;
    let signature = suite.signature_len();
    levels * hash + signature.div_ceil(count) < signature
}

/// The input a run's signature covers: the run's channel, author, first
/// position, number of entries and root, so that a path cannot place an
/// entry at another position or in another run.
pub(crate) fn signing_input(
    channel: &ChannelId,
    author: &PublicKey,
    first: u64,
    count: u32,
    root: &Digest,
) -> Result<Vec<u8>> {
    Ok(crate::encoding::framed(
        RUN,
        &encode(&(channel, author, first, count, root))?,
    ))
}

/// The root of a run of entry `ids`, and each entry's path to it.
pub(crate) fn tree(suite: &dyn Suite, ids: &[Digest]) -> (Digest, Vec<Vec<Digest>>) {
    let mut level: Vec<Digest> = ids.iter().map(|id| leaf(suite, id)).collect();
    let mut paths = vec![Vec::new(); ids.len()];
    // Where each entry's ancestor is in the current level.
    let mut at: Vec<usize> = (0..ids.len()).collect();
    while level.len() > 1 {
        for (path, index) in paths.iter_mut().zip(&mut at) {
            let sibling = *index ^ 1;
            // The last node of an odd level has no sibling: it moves up.
            if let Some(hash) = level.get(sibling) {
                path.push(hash.clone());
            }
            *index /= 2;
        }
        level = level
            .chunks(2)
            .map(|pair| match pair {
                [left, right] => node(suite, left, right),
                [single] => single.clone(),
                _ => unreachable!("chunks of two"),
            })
            .collect();
    }
    (level.pop().expect("a run has an entry"), paths)
}

/// The root that `path` leads to from entry `id` at `index` of a run of
/// `count` entries, as RFC 9162 verifies an inclusion proof.
fn root_from(
    suite: &dyn Suite,
    id: &Digest,
    index: u64,
    count: u32,
    path: &[Digest],
) -> Result<Digest> {
    let invalid = || Error::Invalid("a run path does not fit its position");
    if index >= u64::from(count) {
        return Err(invalid());
    }
    let (mut position, mut last) = (index, u64::from(count) - 1);
    let mut root = leaf(suite, id);
    for sibling in path {
        if last == 0 {
            return Err(invalid());
        }
        if position & 1 == 1 || position == last {
            root = node(suite, sibling, &root);
            if position & 1 == 0 {
                while position & 1 == 0 && position != 0 {
                    position >>= 1;
                    last >>= 1;
                }
            }
        } else {
            root = node(suite, &root, sibling);
        }
        position >>= 1;
        last >>= 1;
    }
    if last != 0 {
        return Err(invalid());
    }
    Ok(root)
}

/// Checks that `signature`, the run proof of the entry `id` at position
/// `seq` of `author`'s log in `channel`, places the entry in a run its
/// author signed.
pub(crate) fn verify(
    registry: &Registry,
    channel: &ChannelId,
    author: &PublicKey,
    seq: u64,
    id: &Digest,
    signature: &Signature,
) -> Result<()> {
    let suite = registry.get(author.suite)?;
    if signature.suite != author.suite {
        return Err(Error::Invalid("a run proof of another suite"));
    }
    let proof = ProofView::of(signature)?;
    for hash in &proof.path {
        crate::encoding::validate_digest(hash, registry, "a run path hash of the wrong length")?;
    }
    let index = seq
        .checked_sub(proof.first)
        .ok_or(Error::Invalid("an entry before its run"))?;
    let root = root_from(suite, id, index, proof.count, &proof.path)?;
    // What the signature covers, and the signature, named without
    // building the input: an entry of a run checked before builds none.
    let channel_bytes = encode(channel)?;
    let key = suite.hash(&[
        RUN.as_bytes(),
        &(channel_bytes.len() as u64).to_be_bytes(),
        &channel_bytes,
        &author.suite.0.to_be_bytes(),
        &(author.bytes.len() as u64).to_be_bytes(),
        &author.bytes,
        &proof.first.to_be_bytes(),
        &proof.count.to_be_bytes(),
        &root.bytes,
        proof.signature.bytes,
    ]);
    let name = suite.hash(&[RUN.as_bytes(), proof.signature.bytes]);
    let known = VERIFIED.with_borrow(|verified| {
        verified
            .iter()
            .find(|(verified, _)| *verified == name)
            .map(|(_, statement)| *statement == key)
    });
    match known {
        Some(true) => return Ok(()),
        // A signature verified for one run signs no other.
        Some(false) => return Err(airc_crypto::Error::InvalidSignature.into()),
        None => {}
    }
    // A signature checked in this batch for another root failed then.
    if CHECKED.with_borrow(|checked| checked.contains(&name)) {
        return Err(airc_crypto::Error::InvalidSignature.into());
    }
    CHECKED.with_borrow_mut(|checked| {
        if checked.len() == VERIFIED_RUNS {
            checked.pop_front();
        }
        checked.push_back(name.clone());
    });
    let input = signing_input(channel, author, proof.first, proof.count, &root)?;
    let run_signature = Signature::new(proof.signature.suite, proof.signature.bytes.to_vec());
    #[cfg(test)]
    CHECKS.set(CHECKS.get() + 1);
    suite.verify(author, &input, &run_signature)?;
    VERIFIED.with_borrow_mut(|verified| {
        if verified.len() == VERIFIED_RUNS {
            verified.pop_front();
        }
        verified.push_back((name, key));
    });
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Signature checks made on this thread, for tests.
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Registry, SuiteId};

    use super::*;

    fn ids(count: usize) -> Vec<Digest> {
        (0..count)
            .map(|n| Digest::new(SuiteId(1), vec![u8::try_from(n).unwrap(); 32]))
            .collect()
    }

    /// One batch checks a run signature once: entries that claim it for
    /// roots it does not sign fail after one check, without spoiling the
    /// next batch, and an entry claiming a signature verified for another
    /// root fails without a check.
    #[test]
    fn a_batch_checks_each_run_signature_once() {
        let registry = Registry::default();
        let suite = registry.get(SuiteId(1)).unwrap();
        let (secret, author) = suite
            .sig_keygen(&mut airc_crypto::SeededEntropy::new(b"runs"))
            .unwrap();
        let channel = ChannelId::Group(Digest::new(SuiteId(1), vec![1; 32]));
        let ids = ids(4);
        let (root, paths) = tree(suite, &ids);
        let input = signing_input(&channel, &author, 0, 4, &root).unwrap();
        let signature = suite.sign_as(&secret, &author, &input).unwrap().unwrap();
        let proof = |path: &Vec<Digest>| {
            RunProof {
                first: 0,
                count: 4,
                path: path.clone(),
                signature: signature.clone(),
            }
            .to_signature()
            .unwrap()
        };
        let forged = |n: u8| Digest::new(SuiteId(1), vec![100 + n; 32]);
        begin_batch();
        CHECKS.set(0);
        for n in 0..10 {
            let result = verify(
                &registry,
                &channel,
                &author,
                0,
                &forged(n),
                &proof(&paths[0]),
            );
            assert!(result.is_err());
        }
        assert_eq!(CHECKS.get(), 1);
        begin_batch();
        for (index, id) in ids.iter().enumerate() {
            verify(
                &registry,
                &channel,
                &author,
                index as u64,
                id,
                &proof(&paths[index]),
            )
            .unwrap();
        }
        assert_eq!(CHECKS.get(), 2);
        begin_batch();
        let result = verify(
            &registry,
            &channel,
            &author,
            0,
            &forged(0),
            &proof(&paths[0]),
        );
        assert!(result.is_err());
        assert_eq!(CHECKS.get(), 2);
    }

    /// Every entry of runs of every size up to the bound reaches the root,
    /// and no other position does.
    #[test]
    fn every_path_leads_to_the_root_from_its_position_alone() {
        let registry = Registry::default();
        let suite = registry.get(SuiteId(1)).unwrap();
        for count in 1..=limits::MAX_RUN_ENTRIES {
            let ids = ids(count);
            let (root, paths) = tree(suite, &ids);
            let count = u32::try_from(count).unwrap();
            for (index, (id, path)) in ids.iter().zip(&paths).enumerate() {
                assert!(path.len() <= path_bound());
                let index = index as u64;
                assert_eq!(root_from(suite, id, index, count, path).unwrap(), root);
                for other in (0..u64::from(count)).filter(|other| *other != index) {
                    assert_ne!(
                        root_from(suite, id, other, count, path).ok(),
                        Some(root.clone())
                    );
                }
            }
        }
    }
}
