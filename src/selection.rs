//! List selection with click / Ctrl+click / Shift+click, like a file manager.

use std::collections::BTreeSet;

#[derive(Default)]
pub struct Selection {
    pub items: BTreeSet<usize>,
    anchor: Option<usize>,
}

impl Selection {
    pub fn clear(&mut self) {
        self.items.clear();
        self.anchor = None;
    }

    pub fn click(&mut self, idx: usize, shift: bool, ctrl: bool) {
        if shift {
            let from = *self.anchor.get_or_insert(idx);
            if !ctrl {
                self.items.clear();
            }
            self.items.extend(from.min(idx)..=from.max(idx));
        } else {
            if ctrl {
                if !self.items.remove(&idx) {
                    self.items.insert(idx);
                }
            } else {
                self.items.clear();
                self.items.insert(idx);
            }
            self.anchor = Some(idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(s: &Selection) -> Vec<usize> {
        s.items.iter().copied().collect()
    }

    #[test]
    fn plain_click_selects_one() {
        let mut s = Selection::default();
        s.click(2, false, false);
        s.click(4, false, false);
        assert_eq!(sel(&s), [4]);
    }

    #[test]
    fn ctrl_click_toggles() {
        let mut s = Selection::default();
        s.click(1, false, false);
        s.click(3, false, true);
        assert_eq!(sel(&s), [1, 3]);
        s.click(1, false, true);
        assert_eq!(sel(&s), [3]);
    }

    #[test]
    fn shift_click_selects_range_from_anchor() {
        let mut s = Selection::default();
        s.click(5, false, false);
        s.click(2, true, false);
        assert_eq!(sel(&s), [2, 3, 4, 5]);
        s.click(7, true, false);
        assert_eq!(sel(&s), [5, 6, 7]);
    }

    #[test]
    fn shift_click_without_anchor_sets_it() {
        let mut s = Selection::default();
        s.click(3, true, false);
        assert_eq!(sel(&s), [3]);
        s.click(1, true, false);
        assert_eq!(sel(&s), [1, 2, 3]);
    }

    #[test]
    fn ctrl_shift_adds_range() {
        let mut s = Selection::default();
        s.click(0, false, false);
        s.click(5, false, true);
        s.click(7, true, true);
        assert_eq!(sel(&s), [0, 5, 6, 7]);
    }
}
