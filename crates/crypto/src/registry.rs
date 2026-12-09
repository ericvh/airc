use std::collections::BTreeMap;
use std::sync::Arc;

use crate::{Error, Result, Suite, SuiteId, suites};

/// Set of suites a node accepts.
///
/// Objects tagged with an unregistered suite are rejected. Removing a suite
/// from the registry disables it for the whole node.
#[derive(Clone)]
pub struct Registry {
    suites: BTreeMap<SuiteId, Arc<dyn Suite>>,
}

impl Registry {
    /// Registry with no suites.
    pub fn empty() -> Self {
        Self {
            suites: BTreeMap::new(),
        }
    }

    /// Adds `suite`. Fails if its ID is taken.
    pub fn register(&mut self, suite: Arc<dyn Suite>) -> Result<()> {
        let id = suite.id();
        if self.suites.contains_key(&id) {
            return Err(Error::DuplicateSuite(id));
        }
        self.suites.insert(id, suite);
        Ok(())
    }

    /// Looks up a suite by ID.
    pub fn get(&self, id: SuiteId) -> Result<&dyn Suite> {
        self.suites
            .get(&id)
            .map(Arc::as_ref)
            .ok_or(Error::UnknownSuite(id))
    }

    /// IDs of the registered suites, ascending.
    pub fn ids(&self) -> impl Iterator<Item = SuiteId> + '_ {
        self.suites.keys().copied()
    }
}

/// Registry with the built-in production suites.
impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self::empty();
        registry
            .register(Arc::new(suites::Classic))
            .expect("built-in suite IDs are distinct");
        registry
            .register(Arc::new(suites::PostQuantum))
            .expect("built-in suite IDs are distinct");
        registry
            .register(Arc::new(suites::Hybrid))
            .expect("built-in suite IDs are distinct");
        registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suites::{Classic, Hybrid, PostQuantum, insecure::Insecure};

    #[test]
    fn default_registry_has_only_production_suites() {
        let registry = Registry::default();
        assert_eq!(
            registry.ids().collect::<Vec<_>>(),
            vec![Classic::ID, PostQuantum::ID, Hybrid::ID]
        );
        assert_eq!(
            registry.get(Insecure::ID).err(),
            Some(Error::UnknownSuite(Insecure::ID))
        );
    }

    #[test]
    fn register_rejects_duplicates() {
        let mut registry = Registry::default();
        registry.register(Arc::new(Insecure)).unwrap();
        assert_eq!(
            registry.register(Arc::new(Insecure)),
            Err(Error::DuplicateSuite(Insecure::ID))
        );
        assert_eq!(registry.get(Insecure::ID).unwrap().id(), Insecure::ID);
    }
}
