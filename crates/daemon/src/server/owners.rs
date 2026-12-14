//! Owner key history requests, one function per operation.

use airc_proto::owner::{OwnerEndorsement, OwnerStatement};
use serde_json::{Value, json};

use super::{Shared, api, result, text};
use crate::owner_history;

impl Shared {
    pub(super) fn handle_owner_submit(
        &self,
        api::op::OwnerSubmit {
            statement,
            endorsements,
        }: api::op::OwnerSubmit,
    ) -> Result<Value, api::Error> {
        result(self.owner_submit(&statement, &endorsements)?)
    }

    pub(super) fn handle_owner_show(
        &self,
        api::op::OwnerShow { owner }: api::op::OwnerShow,
    ) -> Result<Value, api::Error> {
        self.owner_show(owner.as_deref())
    }

    /// Assembles and pins a submitted owner record. The path is journaled
    /// when the request is flushed, and retirement applies at once.
    fn owner_submit(
        &self,
        statement: &str,
        endorsements: &[String],
    ) -> Result<api::OwnerHistory, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let statement = text::unhex(statement)
            .and_then(|bytes| OwnerStatement::from_bytes(&bytes, &registry).ok())
            .ok_or_else(|| api::Error::argument("statement"))?;
        let endorsements = endorsements
            .iter()
            .map(|hex| {
                text::unhex(hex)
                    .and_then(|bytes| OwnerEndorsement::from_bytes(&bytes).ok())
                    .ok_or_else(|| api::Error::argument("endorsement"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (owner, records, _) = statement
            .assemble(endorsements, &registry)
            .map_err(|error| api::Error::new("invalid_argument", error.to_string()))?;
        core.node
            .pin_owner(owner.clone(), &records)
            .map_err(super::node_error)?;
        let (stored, ids) = core.take_stored();
        core.journal.append(&stored)?;
        self.recorded(&mut core, &stored, ids);
        owner_history::view(&core.node, &owner, &self.me)
            .ok_or_else(|| api::Error::internal("submitted owner not pinned"))
    }

    fn owner_show(&self, owner: Option<&str>) -> Result<Value, api::Error> {
        let core = self.core();
        let owners: Vec<_> = match owner {
            Some(token) => {
                let owner =
                    text::parse_owner(token).ok_or_else(|| api::Error::argument("owner"))?;
                vec![
                    owner_history::view(&core.node, &owner, &self.me).ok_or_else(|| {
                        api::Error::new(
                            api::code::NOT_FOUND,
                            "this daemon pins no history of the owner",
                        )
                    })?,
                ]
            }
            None => core
                .node
                .pinned_owners()
                .filter_map(|owner| owner_history::view(&core.node, owner, &self.me))
                .collect(),
        };
        Ok(json!({ "owners": owners }))
    }
}
