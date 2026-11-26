//! Type tokens and the small cache used for text layouts.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::hash::Hash;

use crate::tokens::{icon, type_scale};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// `type.family.display`
    Display,
    /// `type.family.text`
    Text,
    /// `type.family.icons`
    Icons,
}

/// A style from `type.scale`, or an icon size from `icon`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeToken {
    DisplayLg,
    DisplayMd,
    Title,
    Body,
    Compact,
    Caption,
    Icon,
    IconToggle,
    IconMediaControls,
}

impl TypeToken {
    /// Size in device-independent pixels, and weight.
    pub fn size_weight(self) -> (f32, u16) {
        match self {
            TypeToken::DisplayLg => type_scale::DISPLAY_LG,
            TypeToken::DisplayMd => type_scale::DISPLAY_MD,
            TypeToken::Title => type_scale::TITLE,
            TypeToken::Body => type_scale::BODY,
            TypeToken::Compact => type_scale::COMPACT,
            TypeToken::Caption => type_scale::CAPTION,
            TypeToken::Icon => (icon::SIZE, 400),
            TypeToken::IconToggle => (icon::SIZE_TOGGLE, 400),
            TypeToken::IconMediaControls => (icon::SIZE_MEDIA_CONTROLS, 400),
        }
    }

    /// The large styles use the display cut, as in `docs/blueprint.html`.
    pub fn family(self) -> Family {
        match self {
            TypeToken::DisplayLg | TypeToken::DisplayMd | TypeToken::Title => Family::Display,
            TypeToken::Body | TypeToken::Compact | TypeToken::Caption => Family::Text,
            TypeToken::Icon | TypeToken::IconToggle | TypeToken::IconMediaControls => Family::Icons,
        }
    }
}

/// A map that forgets its oldest entry once full.
pub struct BoundedCache<K, V> {
    entries: HashMap<K, V>,
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: Clone + Eq + Hash, V: Clone> BoundedCache<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    /// The cached value for `key`, building and storing it if missing.
    pub fn get_or_try_insert<E>(
        &mut self,
        key: K,
        build: impl FnOnce() -> Result<V, E>,
    ) -> Result<V, E> {
        if let Some(value) = self.entries.get(&key) {
            return Ok(value.clone());
        }
        let value = build()?;
        if self.order.len() == self.capacity
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value.clone());
        Ok(value)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_each_key_once() {
        let mut cache = BoundedCache::new(4);
        let mut built = 0;
        for key in ["a", "b", "a", "a", "b"] {
            let _: Result<u32, ()> = cache.get_or_try_insert(key, || {
                built += 1;
                Ok(built)
            });
        }
        assert_eq!(built, 2);
    }

    #[test]
    fn forgets_the_oldest_entry_and_caches_no_errors() {
        let mut cache: BoundedCache<u32, u32> = BoundedCache::new(2);
        for key in 0..3 {
            cache.get_or_try_insert::<()>(key, || Ok(key)).unwrap();
        }
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get_or_try_insert::<()>(0, || Ok(99)), Ok(99));
        assert_eq!(cache.get_or_try_insert(7, || Err("no")), Err("no"));
        assert_eq!(cache.get_or_try_insert::<()>(7, || Ok(1)), Ok(1));
    }
}
