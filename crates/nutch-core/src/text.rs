//! Type tokens and the small cache used for text layouts.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::hash::Hash;

use crate::tokens;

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
    DisplayXl,
    DisplayLg,
    DisplayMd,
    Title,
    Body,
    Compact,
    Caption,
    /// Beside a caption, quieter than it.
    Note,
    Icon,
    IconToggle,
    IconMediaControls,
    /// An icon the size of `display_lg`, for the call's mute tile.
    IconLarge,
}

impl TypeToken {
    /// Size in device-independent pixels, and weight.
    pub fn size_weight(self) -> (f32, u16) {
        let t = tokens::get();
        let scale = &t.text.scale;
        let style = |s: tokens::TextStyle| (s.size, s.weight);
        match self {
            TypeToken::DisplayXl => style(scale.display_xl),
            TypeToken::DisplayLg => style(scale.display_lg),
            TypeToken::DisplayMd => style(scale.display_md),
            TypeToken::Title => style(scale.title),
            TypeToken::Body => style(scale.body),
            TypeToken::Compact => style(scale.compact),
            TypeToken::Caption => style(scale.caption),
            TypeToken::Note => style(scale.note),
            TypeToken::Icon => (t.icon.size, 400),
            TypeToken::IconToggle => (t.icon.size_toggle, 400),
            TypeToken::IconMediaControls => (t.icon.size_media_controls, 400),
            TypeToken::IconLarge => (scale.display_lg.size, 400),
        }
    }

    /// The large styles use the display cut, as in `docs/blueprint.html`.
    pub fn family(self) -> Family {
        match self {
            TypeToken::DisplayXl
            | TypeToken::DisplayLg
            | TypeToken::DisplayMd
            | TypeToken::Title => Family::Display,
            TypeToken::Body | TypeToken::Compact | TypeToken::Caption | TypeToken::Note => {
                Family::Text
            }
            TypeToken::Icon
            | TypeToken::IconToggle
            | TypeToken::IconMediaControls
            | TypeToken::IconLarge => Family::Icons,
        }
    }
}

/// At most `max` characters, the last one an ellipsis if text was cut.
pub fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(max.saturating_sub(1)).collect();
    short.truncate(short.trim_end().len());
    short.push('\u{2026}');
    short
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
    fn every_icon_size_uses_the_icon_font() {
        for token in [
            TypeToken::Icon,
            TypeToken::IconToggle,
            TypeToken::IconMediaControls,
            TypeToken::IconLarge,
        ] {
            assert_eq!(token.family(), Family::Icons, "{token:?}");
        }
    }

    #[test]
    fn shortens_by_characters() {
        assert_eq!(shorten("short", 5), "short");
        assert_eq!(shorten("longer text", 8), "longer\u{2026}");
        assert_eq!(shorten("ábcdé", 4), "ábc\u{2026}");
    }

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
