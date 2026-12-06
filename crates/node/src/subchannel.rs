//! Deterministic resolution of signed sub-channel announcements and edits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use airc_proto::{MsgId, SubChange, SubOp};

pub(crate) const MAX_DEPTH: usize = 8;
pub(crate) const MAX_PATTERNS: usize = 64;

/// Selects which sub-channel traffic a local identity receives.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize)]
pub enum Subscription {
    /// An exact path, a dotted prefix ending in `.*`, or `*`.
    Pattern(String),
    /// A sub-channel announcement ID, independent of its path.
    Exact(MsgId),
}

impl Subscription {
    pub(crate) fn validate(&self, suite: airc_crypto::SuiteId) -> airc_proto::Result<()> {
        match self {
            Self::Pattern(pattern) => validate_pattern(pattern),
            Self::Exact(id) if id.0.suite != suite => Err(airc_proto::Error::Invalid(
                "subscription ID uses another suite",
            )),
            Self::Exact(_) => Ok(()),
        }
    }

    pub(crate) fn matches(&self, sub: &Subchannel) -> bool {
        match self {
            Self::Pattern(pattern) => matches_pattern(pattern, sub),
            Self::Exact(id) => id == &sub.id,
        }
    }
}

/// Resolved metadata of a sub-channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Subchannel {
    /// ID of the announcing envelope.
    pub id: MsgId,
    /// ID of its parent when nested.
    pub parent: Option<MsgId>,
    /// Its current name component.
    pub name: String,
    /// Dotted path used in subscriptions, if it won the name.
    pub path: Option<String>,
    /// Current description.
    pub description: String,
    /// Whether this sub-channel or an ancestor is archived.
    pub archived: bool,
    pub(crate) depth: usize,
    revisions: [MsgId; 3],
}

#[derive(Clone, Copy)]
enum Field {
    Name = 0,
    Description = 1,
    Archive = 2,
}

fn field(change: &SubChange) -> Field {
    match change {
        SubChange::Rename(_) => Field::Name,
        SubChange::Describe(_) => Field::Description,
        SubChange::Archive(_) => Field::Archive,
    }
}

impl Subchannel {
    pub(crate) fn revision(&self, change: &SubChange) -> &MsgId {
        &self.revisions[field(change) as usize]
    }
}

type Revisions<'a> = BTreeMap<&'a MsgId, Vec<(&'a MsgId, &'a SubChange)>>;

fn latest<'a>(root: &MsgId, edits: &Revisions<'a>) -> Option<(&'a MsgId, &'a SubChange)> {
    let mut pending = vec![(root, 0)];
    let mut best: Option<(usize, &MsgId, &SubChange)> = None;
    while let Some((parent, depth)) = pending.pop() {
        for (id, change) in edits.get(parent).into_iter().flatten().copied() {
            let depth = depth + 1;
            if best.is_none_or(|(best_depth, best_id, _)| {
                depth > best_depth || (depth == best_depth && id < best_id)
            }) {
                best = Some((depth, id, change));
            }
            pending.push((id, depth));
        }
    }
    best.map(|(_, id, change)| (id, change))
}

pub(crate) fn resolve(ops: &[(MsgId, SubOp)]) -> BTreeMap<MsgId, Subchannel> {
    let mut children: BTreeMap<Option<MsgId>, BTreeSet<&MsgId>> = BTreeMap::new();
    let mut declarations = BTreeMap::new();
    let mut edits: BTreeMap<&MsgId, [Revisions<'_>; 3]> = BTreeMap::new();
    for (id, op) in ops {
        match op {
            SubOp::Create {
                parent,
                name,
                description,
            } => {
                children.entry(parent.clone()).or_default().insert(id);
                declarations.insert(id, (name, description));
            }
            SubOp::Edit {
                sub,
                previous,
                change,
            } => {
                edits.entry(sub).or_default()[field(change) as usize]
                    .entry(previous)
                    .or_default()
                    .push((id, change));
            }
        }
    }

    let mut resolved: BTreeMap<MsgId, Subchannel> = BTreeMap::new();
    let mut parents = VecDeque::from([None]);
    while let Some(parent) = parents.pop_front() {
        let (depth, prefix, inherited_archive) =
            parent
                .as_ref()
                .map_or((1, Some(String::new()), false), |id| {
                    let sub = &resolved[id];
                    (sub.depth + 1, sub.path.clone(), sub.archived)
                });
        let mut names = BTreeSet::new();
        for id in children.remove(&parent).into_iter().flatten() {
            let (name, description) = declarations[id];
            let mut sub = Subchannel {
                id: id.clone(),
                parent: parent.clone(),
                name: name.clone(),
                path: None,
                description: description.clone(),
                archived: inherited_archive,
                depth,
                revisions: std::array::from_fn(|_| id.clone()),
            };
            if let Some(fields) = edits.get(id) {
                for (index, revisions) in fields.iter().enumerate() {
                    if let Some((revision, change)) = latest(id, revisions) {
                        sub.revisions[index] = revision.clone();
                        match change {
                            SubChange::Rename(name) => sub.name.clone_from(name),
                            SubChange::Describe(description) => {
                                sub.description.clone_from(description);
                            }
                            SubChange::Archive(archived) => {
                                sub.archived = inherited_archive || *archived;
                            }
                        }
                    }
                }
            }
            if names.insert(sub.name.clone()) {
                sub.path = prefix.as_ref().map(|prefix| {
                    if prefix.is_empty() {
                        sub.name.clone()
                    } else {
                        format!("{prefix}.{}", sub.name)
                    }
                });
            }
            resolved.insert(id.clone(), sub);
            if depth < MAX_DEPTH {
                parents.push_back(Some(id.clone()));
            }
        }
    }
    resolved
}

fn validate_pattern(pattern: &str) -> airc_proto::Result<()> {
    if pattern == "*" {
        return Ok(());
    }
    let path = pattern.strip_suffix(".*").unwrap_or(pattern);
    if path.split('.').count() > MAX_DEPTH {
        return Err(airc_proto::Error::Invalid("subscription path is too deep"));
    }
    path.split('.').try_for_each(airc_proto::validate_sub_name)
}

fn matches_pattern(pattern: &str, sub: &Subchannel) -> bool {
    pattern == "*"
        || sub.path.as_deref().is_some_and(|path| {
            pattern == path
                || pattern.strip_suffix(".*").is_some_and(|prefix| {
                    path.strip_prefix(prefix)
                        .is_some_and(|suffix| suffix.starts_with('.'))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use airc_crypto::{Digest, SuiteId};

    fn id(n: u8) -> MsgId {
        MsgId(Digest::new(SuiteId(1), vec![n]))
    }

    #[test]
    fn paths_and_field_revisions_converge_in_different_arrival_orders() {
        let create = |name: &str, parent| SubOp::Create {
            parent,
            name: name.to_owned(),
            description: String::new(),
        };
        let edit = |sub, previous, change| SubOp::Edit {
            sub: id(sub),
            previous: id(previous),
            change,
        };
        let mut ops = [
            (id(1), create("ops", None)),
            (id(2), create("ops", None)),
            (id(3), create("build", Some(id(1)))),
            (id(4), edit(3, 3, SubChange::Rename("test".to_owned()))),
            (id(5), edit(3, 3, SubChange::Rename("tools".to_owned()))),
            (id(6), edit(3, 5, SubChange::Rename("ci".to_owned()))),
            (
                id(7),
                edit(3, 3, SubChange::Describe("Build logs".to_owned())),
            ),
            (id(8), edit(3, 7, SubChange::Archive(true))),
        ];
        let first = resolve(&ops);
        ops.reverse();
        assert_eq!(first, resolve(&ops));
        assert_eq!(first[&id(1)].path.as_deref(), Some("ops"));
        assert_eq!(first[&id(2)].path, None);
        assert_eq!(first[&id(3)].path.as_deref(), Some("ops.ci"));
        assert_eq!(first[&id(3)].description, "Build logs");
        assert!(!first[&id(3)].archived);
    }
}
