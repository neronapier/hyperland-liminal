//! Custom properties (`--name`), as they have ended up in an element.
use std::collections::BTreeMap;
use std::sync::Arc;

/// Shared with the parent while the element does not add any.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CustomProperties {
    pub(crate) values: BTreeMap<Arc<str>, Arc<str>>,
}

impl CustomProperties {
    /// With its two dashes.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(|v| &**v)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(n, v)| (&**n, &**v))
    }
}
