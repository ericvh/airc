//! Deterministic resolution of signed sub-channel announcements and edits.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use airc_proto::limits::MAX_SUBCHANNEL_DEPTH;
use airc_proto::{ChannelChange, ForgeLink, MsgId, SubChange, SubOp};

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
    /// The forge an administrator set for this sub-channel itself. Without
    /// one, its parent's applies, then the channel's.
    pub forge: Option<ForgeLink>,
    pub(crate) depth: usize,
    revisions: [MsgId; FIELDS],
}

const FIELDS: usize = 4;

#[derive(Clone, Copy)]
enum Field {
    Name = 0,
    Description = 1,
    Archive = 2,
    Forge = 3,
}

fn field(change: &SubChange) -> Field {
    match change {
        SubChange::Rename(_) => Field::Name,
        SubChange::Describe(_) => Field::Description,
        SubChange::Archive(_) => Field::Archive,
        SubChange::Forge(_) => Field::Forge,
    }
}

/// Resolved fields of the channel itself.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ChannelSettings {
    /// The forge an administrator set for the channel.
    pub forge: Option<ForgeLink>,
    forge_revision: Option<MsgId>,
}

impl ChannelSettings {
    pub(crate) fn forge_revision(&self) -> Option<&MsgId> {
        self.forge_revision.as_ref()
    }
}

/// Sub-channels and channel fields resolved for one reader.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Resolved {
    pub(crate) subs: BTreeMap<MsgId, Subchannel>,
    pub(crate) channel: ChannelSettings,
}

impl Subchannel {
    pub(crate) fn revision(&self, change: &SubChange) -> &MsgId {
        &self.revisions[field(change) as usize]
    }
}

/// Edits of one field keyed by the revision each replaces. The first
/// revision of a channel field replaces none.
type Revisions<'a, T> = BTreeMap<Option<&'a MsgId>, Vec<(&'a MsgId, &'a T)>>;

/// The deepest revision in the chain from `root`, the lowest ID among equals.
fn latest<'a, T>(root: Option<&'a MsgId>, edits: &Revisions<'a, T>) -> Option<(&'a MsgId, &'a T)> {
    let mut pending = vec![(root, 0)];
    let mut best: Option<(usize, &MsgId, &T)> = None;
    while let Some((parent, depth)) = pending.pop() {
        for (id, change) in edits.get(&parent).into_iter().flatten().copied() {
            let depth = depth + 1;
            if best.is_none_or(|(best_depth, best_id, _)| {
                depth > best_depth || (depth == best_depth && id < best_id)
            }) {
                best = Some((depth, id, change));
            }
            pending.push((Some(id), depth));
        }
    }
    best.map(|(_, id, change)| (id, change))
}

pub(crate) fn latest_guide(
    changes: &[(MsgId, Option<MsgId>, Option<String>)],
) -> Option<(&MsgId, &Option<String>)> {
    let mut guides: Revisions<'_, Option<String>> = BTreeMap::new();
    for (id, previous, markdown) in changes {
        guides
            .entry(previous.as_ref())
            .or_default()
            .push((id, markdown));
    }
    latest(None, &guides)
}

pub(crate) fn resolve(ops: &[(MsgId, SubOp)]) -> Resolved {
    let mut children: BTreeMap<Option<MsgId>, BTreeSet<&MsgId>> = BTreeMap::new();
    let mut declarations = BTreeMap::new();
    let mut edits: BTreeMap<&MsgId, [Revisions<'_, SubChange>; FIELDS]> = BTreeMap::new();
    let mut channel_forge: Revisions<'_, ChannelChange> = BTreeMap::new();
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
                    .entry(Some(previous))
                    .or_default()
                    .push((id, change));
            }
            SubOp::Channel { previous, change } => match change {
                ChannelChange::Forge(_) => channel_forge
                    .entry(previous.as_ref())
                    .or_default()
                    .push((id, change)),
                ChannelChange::Guide(_) => {}
            },
        }
    }
    let mut channel = ChannelSettings::default();
    if let Some((revision, ChannelChange::Forge(forge))) = latest(None, &channel_forge) {
        channel.forge.clone_from(forge);
        channel.forge_revision = Some(revision.clone());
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
                forge: None,
                depth,
                revisions: std::array::from_fn(|_| id.clone()),
            };
            if let Some(fields) = edits.get(id) {
                for (index, revisions) in fields.iter().enumerate() {
                    if let Some((revision, change)) = latest(Some(id), revisions) {
                        sub.revisions[index] = revision.clone();
                        match change {
                            SubChange::Rename(name) => sub.name.clone_from(name),
                            SubChange::Describe(description) => {
                                sub.description.clone_from(description);
                            }
                            SubChange::Archive(archived) => {
                                sub.archived = inherited_archive || *archived;
                            }
                            SubChange::Forge(forge) => sub.forge.clone_from(forge),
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
            if depth < MAX_SUBCHANNEL_DEPTH {
                parents.push_back(Some(id.clone()));
            }
        }
    }
    Resolved {
        subs: resolved,
        channel,
    }
}

fn validate_pattern(pattern: &str) -> airc_proto::Result<()> {
    if pattern == "*" {
        return Ok(());
    }
    let path = pattern.strip_suffix(".*").unwrap_or(pattern);
    if path.split('.').count() > MAX_SUBCHANNEL_DEPTH {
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
    use crate::testing::id;

    #[test]
    fn guide_revisions_resolve_by_depth_and_id_independent_of_arrival_order() {
        let mut changes = [
            (id(1), None, Some("first branch".to_owned())),
            (id(2), None, Some("second branch".to_owned())),
            (id(3), Some(id(1)), None),
            (id(4), Some(id(2)), Some("later guide".to_owned())),
        ];
        for _ in 0..changes.len() {
            assert_eq!(latest_guide(&changes), Some((&id(3), &None)));
            changes.rotate_left(1);
        }
        assert_eq!(
            latest_guide(&changes[1..]),
            Some((&id(4), &Some("later guide".to_owned())))
        );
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
            (id(9), channel(None, "team/one")),
            (id(10), channel(None, "team/two")),
            (id(11), channel(Some(10), "team/three")),
            (
                id(12),
                edit(3, 3, SubChange::Forge(Some(forge("team/web")))),
            ),
        ];
        let first = resolve(&ops);
        for turn in 0..ops.len() {
            ops.rotate_left(1);
            assert_eq!(first, resolve(&ops), "rotation {turn}");
        }
        ops.reverse();
        assert_eq!(first, resolve(&ops));
        let (subs, settings) = (first.subs, first.channel);
        assert_eq!(subs[&id(1)].path.as_deref(), Some("ops"));
        assert_eq!(subs[&id(2)].path, None);
        assert_eq!(subs[&id(3)].path.as_deref(), Some("ops.ci"));
        assert_eq!(subs[&id(3)].description, "Build logs");
        assert!(!subs[&id(3)].archived);
        assert_eq!(subs[&id(3)].forge, Some(forge("team/web")));
        assert_eq!(subs[&id(1)].forge, None);
        assert_eq!(settings.forge, Some(forge("team/three")));
        assert_eq!(settings.forge_revision(), Some(&id(11)));
    }

    fn forge(repository: &str) -> ForgeLink {
        ForgeLink {
            provider: airc_proto::ForgeProvider::Github,
            base_url: "https://github.com".to_owned(),
            repository: Some(repository.to_owned()),
        }
    }

    fn channel(previous: Option<u8>, repository: &str) -> SubOp {
        SubOp::Channel {
            previous: previous.map(id),
            change: ChannelChange::Forge(Some(forge(repository))),
        }
    }
}
