//! The working form of a secret key, derived on first use.

use std::any::Any;
use std::sync::OnceLock;

/// A secret's working form, derived once. Not carried by clones.
#[derive(Default)]
pub(super) struct Prepared(OnceLock<Box<dyn Any + Send + Sync>>);

impl Clone for Prepared {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Prepared {
    pub(super) fn get<T: Any + Send + Sync>(
        &self,
        derive: impl FnOnce() -> crate::Result<T>,
    ) -> crate::Result<&T> {
        let held = match self.0.get() {
            Some(held) => held,
            None => {
                let value: Box<dyn Any + Send + Sync> = Box::new(derive()?);
                // A concurrent first use may have stored one already.
                let _ = self.0.set(value);
                self.0.get().expect("set above")
            }
        };
        held.downcast_ref().ok_or(crate::Error::InvalidKey)
    }
}
