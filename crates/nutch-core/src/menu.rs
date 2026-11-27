//! The glass menu (D30): its keyboard and where it opens. Pure.

use crate::geometry::Rect;

/// A key the open menu heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Home,
    End,
    Enter,
    Escape,
    /// An access key.
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Another row, or none, is highlighted now.
    Move,
    /// The item of this index was picked.
    Choose(usize),
    Close,
    None,
}

/// The highlighted item among those with these access keys.
#[derive(Clone, Debug)]
pub struct Selection {
    keys: Vec<char>,
    selected: Option<usize>,
}

impl Selection {
    pub fn new(keys: Vec<char>) -> Self {
        Self {
            keys,
            selected: None,
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The pointer is on an item, or on none.
    pub fn point(&mut self, item: Option<usize>) -> Outcome {
        let item = item.filter(|&item| item < self.keys.len());
        if item == self.selected {
            return Outcome::None;
        }
        self.selected = item;
        Outcome::Move
    }

    pub fn key(&mut self, key: Key) -> Outcome {
        let count = self.keys.len();
        let step = |to: usize, selection: &mut Self| selection.point(Some(to));
        match key {
            Key::Escape => Outcome::Close,
            _ if count == 0 => Outcome::None,
            Key::Down => step(self.selected.map_or(0, |at| (at + 1) % count), self),
            Key::Up => step(
                self.selected
                    .map_or(count - 1, |at| (at + count - 1) % count),
                self,
            ),
            Key::Home => step(0, self),
            Key::End => step(count - 1, self),
            Key::Enter => self.selected.map_or(Outcome::None, Outcome::Choose),
            Key::Char(typed) => self
                .keys
                .iter()
                .position(|key| key.eq_ignore_ascii_case(&typed))
                .map_or(Outcome::None, Outcome::Choose),
        }
    }
}

/// Where a menu opens against the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Above the pointer, its right edge at it: the notification area.
    Above,
    /// Its top left at the pointer: a right click.
    At,
}

/// The corner of the menu nearest the pointer, which it grows from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub right: bool,
    pub bottom: bool,
}

/// The menu's rectangle for a pointer at `(x, y)`, flipped and pushed as it
/// takes to stay on the monitor.
pub fn place(
    anchor: Anchor,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
    monitor: Rect,
) -> (Rect, Corner) {
    let (left, top) = (monitor.x, monitor.y);
    let (far, low) = (left + monitor.width, top + monitor.height);
    let right = match anchor {
        Anchor::Above => x - width >= left,
        Anchor::At => x + width > far,
    };
    let bottom = match anchor {
        Anchor::Above => y - height >= top,
        Anchor::At => y + height > low,
    };
    let at_x = if right { x - width } else { x };
    let at_y = if bottom { y - height } else { y };
    let rect = Rect {
        x: at_x.min(far - width).max(left),
        y: at_y.min(low - height).max(top),
        width,
        height,
    };
    (rect, Corner { right, bottom })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1000,
        height: 800,
    };

    #[test]
    fn arrows_wrap_and_enter_picks() {
        let mut menu = Selection::new(vec!['s', 'p', 'q']);
        assert_eq!(menu.key(Key::Enter), Outcome::None);
        assert_eq!(menu.key(Key::Up), Outcome::Move);
        assert_eq!(menu.selected(), Some(2));
        menu.key(Key::Down);
        assert_eq!(menu.selected(), Some(0));
        assert_eq!(menu.key(Key::Enter), Outcome::Choose(0));
        assert_eq!(menu.key(Key::Escape), Outcome::Close);
    }

    #[test]
    fn access_keys_ignore_case() {
        let mut menu = Selection::new(vec!['s', 'q']);
        assert_eq!(menu.key(Key::Char('Q')), Outcome::Choose(1));
        assert_eq!(menu.key(Key::Char('z')), Outcome::None);
    }

    #[test]
    fn the_tray_menu_opens_above_and_left_of_the_pointer() {
        let (rect, corner) = place(Anchor::Above, (990, 790), (200, 300), MONITOR);
        assert_eq!((rect.x, rect.y), (790, 490));
        assert_eq!(
            corner,
            Corner {
                right: true,
                bottom: true
            }
        );
    }

    #[test]
    fn a_right_click_menu_flips_at_the_edges() {
        let (rect, corner) = place(Anchor::At, (100, 10), (200, 100), MONITOR);
        assert_eq!((rect.x, rect.y), (100, 10));
        assert!(!corner.right && !corner.bottom);
        let (rect, corner) = place(Anchor::At, (950, 780), (200, 100), MONITOR);
        assert_eq!((rect.x, rect.y), (750, 680));
        assert!(corner.right && corner.bottom);
    }

    #[test]
    fn it_never_leaves_the_monitor() {
        let (rect, _) = place(Anchor::Above, (50, 40), (200, 100), MONITOR);
        assert_eq!((rect.x, rect.y), (50, 40));
    }
}
