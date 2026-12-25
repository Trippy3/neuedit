//! The tabs of one window: their order and which one is selected.

use std::path::Path;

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

    /// Put `item` in the place of the tab at `index`, which there has to be.
    pub fn replace(&mut self, index: usize, item: T) {
        self.items[index] = item;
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

/// For each path, the folders to show beside its tab's name, if another path shares its
/// file name (VS Code does the same): the fewest last folders that tell the paths that
/// share a name apart. `None` for a name no other path has.
pub fn folder_hints(paths: &[&Path]) -> Vec<Option<String>> {
    let mut hints = vec![None; paths.len()];
    let mut by_name: std::collections::HashMap<_, Vec<usize>> = Default::default();
    for (index, path) in paths.iter().enumerate() {
        by_name.entry(path.file_name()).or_default().push(index);
    }
    for group in by_name.values().filter(|group| group.len() > 1) {
        let folders: Vec<Vec<String>> = group
            .iter()
            .map(|&index| {
                paths[index]
                    .parent()
                    .into_iter()
                    .flat_map(Path::components)
                    .filter_map(|part| match part {
                        std::path::Component::Normal(name) => {
                            Some(name.to_string_lossy().into_owned())
                        }
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        let deepest = folders.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let last = |folders: &[String], depth: usize| match folders.len() {
            0 => "/".to_string(),
            len => folders[len.saturating_sub(depth)..].join("/"),
        };
        let depth = (1..=deepest)
            .find(|&depth| {
                let named: std::collections::HashSet<String> =
                    folders.iter().map(|folders| last(folders, depth)).collect();
                named.len() == folders.len()
            })
            .unwrap_or(deepest);
        for (&index, folders) in group.iter().zip(&folders) {
            hints[index] = Some(last(folders, depth));
        }
    }
    hints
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

    fn hints(paths: &[&str]) -> Vec<Option<String>> {
        let paths: Vec<&Path> = paths.iter().map(Path::new).collect();
        folder_hints(&paths)
    }

    #[test]
    fn names_no_folder_when_names_differ() {
        assert_eq!(hints(&["/w/a/report.md", "/w/a/.env"]), [None, None]);
    }

    #[test]
    fn names_the_folder_of_files_that_share_a_name() {
        assert_eq!(
            hints(&["/w/frontend/.env", "/w/notes.md", "/w/backend/.env"]),
            [Some("frontend".into()), None, Some("backend".into())]
        );
    }

    #[test]
    fn goes_up_until_the_folders_differ() {
        assert_eq!(
            hints(&["/p/a/.env", "/p/b/.env", "/q/a/.env"]),
            [Some("p/a".into()), Some("p/b".into()), Some("q/a".into())]
        );
        assert_eq!(
            hints(&["/a/x/app/config.toml", "/b/x/app/config.toml"]),
            [Some("a/x/app".into()), Some("b/x/app".into())]
        );
    }

    #[test]
    fn a_file_at_the_top_names_its_whole_folder() {
        assert_eq!(
            hints(&["/README.md", "/w/README.md"]),
            [Some("/".into()), Some("w".into())]
        );
    }
}
