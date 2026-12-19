//! The tabs of one window: their order and which one is selected.

/// Tabs in display order, with at most one selected (none only when empty).
#[derive(Clone, Debug)]
pub struct Tabs<T> {
    items: Vec<T>,
    active: Option<usize>,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            active: None,
        }
    }
}

impl<T> Tabs<T> {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.items.iter()
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index)
    }

    pub fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn active_item(&self) -> Option<&T> {
        self.active.and_then(|index| self.items.get(index))
    }

    /// Add a tab at the end and select it. Returns its index.
    pub fn push(&mut self, item: T) -> usize {
        self.items.push(item);
        let index = self.items.len() - 1;
        self.active = Some(index);
        index
    }

    /// Select the tab at `index`, if there is one.
    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.active = Some(index);
        }
    }

    /// Select the next tab, wrapping around; `forward: false` selects the previous one.
    pub fn cycle(&mut self, forward: bool) {
        let (Some(active), len) = (self.active, self.items.len()) else {
            return;
        };
        self.active = Some(if forward {
            (active + 1) % len
        } else {
            (active + len - 1) % len
        });
    }

    /// Remove the tab at `index`. Closing the selected tab selects its right
    /// neighbour, or its left one at the end; otherwise the selection stays on
    /// the same tab.
    pub fn remove(&mut self, index: usize) -> Option<T> {
        if index >= self.items.len() {
            return None;
        }
        let item = self.items.remove(index);
        self.active = match self.active {
            _ if self.items.is_empty() => None,
            Some(active) if active > index => Some(active - 1),
            Some(active) if active == index => Some(index.min(self.items.len() - 1)),
            other => other,
        };
        Some(item)
    }

    /// Move the tab at `from` to `to`, shifting the tabs between; the selection stays on
    /// the tab it was on. Indexes out of range are ignored.
    pub fn move_item(&mut self, from: usize, to: usize) {
        let len = self.items.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.active = self.active.map(|active| match active {
            _ if active == from => to,
            _ if from < active && active <= to => active - 1,
            _ if to <= active && active < from => active + 1,
            _ => active,
        });
    }

    pub fn position(&self, predicate: impl FnMut(&T) -> bool) -> Option<usize> {
        self.items.iter().position(predicate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(names: &[&'static str], active: usize) -> Tabs<&'static str> {
        let mut tabs = Tabs::default();
        for name in names {
            tabs.push(*name);
        }
        tabs.select(active);
        tabs
    }

    #[test]
    fn new_tabs_go_last_and_are_selected() {
        let mut tabs = Tabs::default();
        assert_eq!(tabs.active(), None);
        assert_eq!(tabs.push("a"), 0);
        assert_eq!(tabs.push("b"), 1);
        assert_eq!(tabs.active_item(), Some(&"b"));
        tabs.select(0);
        assert_eq!(tabs.active_item(), Some(&"a"));
        tabs.select(5);
        assert_eq!(tabs.active_item(), Some(&"a"));
    }

    #[test]
    fn closing_the_selected_tab_selects_a_neighbour() {
        let mut tabs = tabs(&["a", "b", "c"], 1);
        assert_eq!(tabs.remove(1), Some("b"));
        assert_eq!(tabs.active_item(), Some(&"c"));
        assert_eq!(tabs.remove(1), Some("c"));
        assert_eq!(tabs.active_item(), Some(&"a"));
        assert_eq!(tabs.remove(0), Some("a"));
        assert_eq!(tabs.active(), None);
        assert_eq!(tabs.remove(0), None);
    }

    #[test]
    fn closing_another_tab_keeps_the_selection() {
        let mut tabs = tabs(&["a", "b", "c"], 2);
        tabs.remove(0);
        assert_eq!(tabs.active_item(), Some(&"c"));
        let mut tabs = self::tabs(&["a", "b", "c"], 0);
        tabs.remove(2);
        assert_eq!(tabs.active_item(), Some(&"a"));
    }

    fn names(tabs: &Tabs<&'static str>) -> Vec<&'static str> {
        tabs.iter().copied().collect()
    }

    #[test]
    fn a_moved_tab_takes_the_place_it_is_moved_to() {
        let mut tabs = tabs(&["a", "b", "c", "d"], 0);
        tabs.move_item(0, 2);
        assert_eq!(names(&tabs), ["b", "c", "a", "d"]);
        tabs.move_item(3, 0);
        assert_eq!(names(&tabs), ["d", "b", "c", "a"]);
        tabs.move_item(1, 1);
        assert_eq!(names(&tabs), ["d", "b", "c", "a"]);
    }

    #[test]
    fn the_selection_stays_on_the_same_tab_when_tabs_move() {
        // The selected tab itself moves.
        let mut tabs = tabs(&["a", "b", "c"], 0);
        tabs.move_item(0, 2);
        assert_eq!(tabs.active_item(), Some(&"a"));
        // Another tab moves past it, either way.
        let mut tabs = self::tabs(&["a", "b", "c"], 1);
        tabs.move_item(0, 2);
        assert_eq!(tabs.active_item(), Some(&"b"));
        tabs.move_item(2, 0);
        assert_eq!(tabs.active_item(), Some(&"b"));
        // A move that does not cross it.
        let mut tabs = self::tabs(&["a", "b", "c", "d"], 0);
        tabs.move_item(2, 3);
        assert_eq!(tabs.active_item(), Some(&"a"));
    }

    #[test]
    fn moves_out_of_range_are_ignored() {
        let mut tabs = tabs(&["a", "b"], 1);
        tabs.move_item(2, 0);
        tabs.move_item(0, 2);
        assert_eq!(names(&tabs), ["a", "b"]);
        assert_eq!(tabs.active_item(), Some(&"b"));
    }

    #[test]
    fn cycling_wraps_around() {
        let mut tabs = tabs(&["a", "b", "c"], 2);
        tabs.cycle(true);
        assert_eq!(tabs.active_item(), Some(&"a"));
        tabs.cycle(false);
        assert_eq!(tabs.active_item(), Some(&"c"));
        let mut empty: Tabs<&str> = Tabs::default();
        empty.cycle(true);
        assert_eq!(empty.active(), None);
    }
}
