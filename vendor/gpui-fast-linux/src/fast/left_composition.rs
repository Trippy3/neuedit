// Added for Neu Edit: see vendor/README.md.
//! The text a click leaves of a composition on X11.
//!
//! Clicking while composing resets the XIM input context and unmarks the
//! preedit, so the field keeps what it shows as ordinary text and the caret
//! moves to the click. An input method that commits on reset (IBus with Mozc)
//! then sends that same text as a commit. It belongs to the text the field
//! already kept, not to the new caret.
//!
//! XIM does not label a commit with the composition it ends, and the order of
//! messages cannot tell a late commit from a direct one the user typed next.
//! So the click retires the input context (`fast::xim`): the keys after it go
//! to a new one, and everything the old one still sends is about the text
//! recorded here.

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    ops::Range,
};

/// The longest document, in UTF-16 units, compared before a replacement. The
/// comparison reads the whole text on the click and again on the commit, about
/// 8 ms for this much; a longer document keeps the text it shows.
const MAX_COMPARED: usize = 1 << 20;

/// What this module needs of an input field.
pub(crate) trait Field {
    type Id: Clone + PartialEq;

    fn id(&self) -> Option<Self::Id>;
    fn marked(&mut self) -> Option<Range<usize>>;
    fn unmark(&mut self);
    fn len(&mut self) -> Option<usize>;
    fn text(&mut self, range: Range<usize>) -> Option<String>;
    fn selection(&mut self) -> Option<Range<usize>>;
    fn select(&mut self, range: Range<usize>);
    fn replace(&mut self, range: Range<usize>, text: &str);
}

/// A document at one moment, to tell whether it changed since.
#[derive(Debug, PartialEq, Eq)]
struct Fingerprint(usize, u64);

impl Fingerprint {
    fn of(field: &mut impl Field) -> Option<Self> {
        let len = field.len().filter(|len| *len <= MAX_COMPARED)?;
        let mut hasher = DefaultHasher::new();
        field.text(0..len)?.hash(&mut hasher);
        Some(Self(len, hasher.finish()))
    }
}

#[derive(Debug)]
pub(crate) struct LeftComposition<Id> {
    field: Option<Id>,
    range: Range<usize>,
    /// The text the field holds for it.
    kept: String,
    /// The last preedit, which a field that masks its text keeps but does not
    /// tell.
    shown: String,
    /// What the input method has committed of it so far.
    committed: String,
    /// The document with `kept` in it, if it can be compared.
    document: Option<Fingerprint>,
}

impl<Id: Clone + PartialEq> LeftComposition<Id> {
    /// Unmarks the composition showing `shown`. Returns what the field kept of
    /// it, or `None` for a field that reports no marked text.
    pub(crate) fn unmark(field: &mut impl Field<Id = Id>, shown: String) -> Option<Self> {
        let range = field.marked().filter(|range| !range.is_empty());
        field.unmark();
        let range = range?;
        let kept = field.text(range.clone()).filter(|kept| !kept.is_empty())?;
        Some(Self {
            field: field.id(),
            document: Fingerprint::of(field),
            range,
            kept,
            shown,
            committed: String::new(),
        })
    }

    /// Takes a commit from the retired context. Returns the text to replace
    /// the kept text with, or `None` if the field already holds it.
    pub(crate) fn commit(&mut self, text: &str) -> Option<String> {
        self.committed.push_str(text);
        let held = self.committed == self.kept || self.committed == self.shown;
        (!held).then(|| self.committed.clone())
    }

    /// Replaces the kept text, leaving the selection where the click put it.
    /// Returns false, changing nothing, unless this is surely still the same
    /// place: the same field, not composing, with the document as the click
    /// left it. Offsets alone could point at other text after an edit, even at
    /// equal text.
    pub(crate) fn replace(&mut self, field: &mut impl Field<Id = Id>, text: String) -> bool {
        if self.field.is_none()
            || field.id() != self.field
            || field.marked().is_some()
            || self.kept != self.shown
            || self.document.is_none()
            || Fingerprint::of(field) != self.document
        {
            return false;
        }
        let range = self.range.clone();
        let selection = field.selection();
        field.replace(range.clone(), &text);
        let new_len = text.encode_utf16().count();
        if let Some(selection) = selection {
            let moved = |offset| offset_after_replace(offset, &range, new_len);
            field.select(moved(selection.start)..moved(selection.end));
        }
        self.range = range.start..range.start + new_len;
        self.kept = text.clone();
        self.shown = text;
        self.document = Fingerprint::of(field);
        true
    }
}

/// Where an offset lands once `range` is replaced by `new_len` units.
fn offset_after_replace(offset: usize, range: &Range<usize>, new_len: usize) -> usize {
    if offset >= range.end {
        offset - range.len() + new_len
    } else {
        offset.min(range.start + new_len)
    }
}

#[cfg(test)]
mod tests {
    use super::{Field, LeftComposition, offset_after_replace};
    use std::ops::Range;

    /// A field whose offsets are UTF-16 units, as a real one's are.
    #[derive(Clone)]
    struct Text {
        id: Option<u32>,
        text: String,
        marked: Option<Range<usize>>,
        selection: Range<usize>,
        masked: bool,
    }

    impl Text {
        fn composing(text: &str, marked: Range<usize>) -> Self {
            Self {
                id: Some(1),
                text: text.into(),
                selection: marked.end..marked.end,
                marked: Some(marked),
                masked: false,
            }
        }
    }

    impl Field for Text {
        type Id = u32;

        fn id(&self) -> Option<u32> {
            self.id
        }
        fn marked(&mut self) -> Option<Range<usize>> {
            self.marked.clone()
        }
        fn unmark(&mut self) {
            self.marked = None;
        }
        fn len(&mut self) -> Option<usize> {
            Some(self.text.encode_utf16().count())
        }
        fn text(&mut self, range: Range<usize>) -> Option<String> {
            if self.masked {
                return Some("*".repeat(range.len()));
            }
            let units: Vec<u16> = self.text.encode_utf16().collect();
            String::from_utf16(units.get(range)?).ok()
        }
        fn selection(&mut self) -> Option<Range<usize>> {
            Some(self.selection.clone())
        }
        fn select(&mut self, range: Range<usize>) {
            self.selection = range;
        }
        fn replace(&mut self, range: Range<usize>, text: &str) {
            let mut units: Vec<u16> = self.text.encode_utf16().collect();
            units.splice(range.clone(), text.encode_utf16());
            self.text = String::from_utf16(&units).unwrap();
            let end = range.start + text.encode_utf16().count();
            self.selection = end..end;
        }
    }

    /// Clicks at `caret` while `field` composes.
    fn click(field: &mut Text, caret: usize) -> LeftComposition<u32> {
        let marked = field.marked.clone().unwrap();
        let units: Vec<u16> = field.text.encode_utf16().collect();
        let shown = String::from_utf16(&units[marked]).unwrap();
        let left = LeftComposition::unmark(field, shown).unwrap();
        field.selection = caret..caret;
        left
    }

    #[test]
    fn a_commit_of_the_shown_text_changes_nothing() {
        let mut field = Text::composing("赤坂ABCDE", 0..2);
        let mut left = click(&mut field, 7);
        assert_eq!(left.commit("赤坂"), None);
    }

    #[test]
    fn a_commit_of_another_text_replaces_it_and_keeps_the_caret() {
        let mut field = Text::composing("あかさかABCDE", 0..4);
        let mut left = click(&mut field, 9);
        let text = left.commit("赤坂").unwrap();
        assert!(left.replace(&mut field, text));
        assert_eq!(field.text, "赤坂ABCDE");
        assert_eq!(field.selection, 7..7);
    }

    #[test]
    fn a_second_commit_follows_the_first() {
        let mut field = Text::composing("あかさかABCDE", 0..4);
        let mut left = click(&mut field, 9);
        let text = left.commit("赤坂").unwrap();
        assert!(left.replace(&mut field, text));
        let text = left.commit("か").unwrap();
        assert!(left.replace(&mut field, text));
        assert_eq!(field.text, "赤坂かABCDE");
        assert_eq!(field.selection, 8..8);
    }

    #[test]
    fn equal_text_moved_into_the_range_is_not_replaced() {
        let mut field = Text::composing("あかさかあかさかABCDE", 0..4);
        let mut left = click(&mut field, 13);
        // The user deletes the kept text; the other one moves into its place.
        field.replace(0..4, "");
        let text = left.commit("赤坂").unwrap();
        assert!(!left.replace(&mut field, text));
        assert_eq!(field.text, "あかさかABCDE");
    }

    #[test]
    fn any_edit_since_the_click_keeps_the_document() {
        for edit in [(9..9, "x"), (4..5, "Z"), (0..1, "")] {
            let mut field = Text::composing("あかさかABCDE", 0..4);
            let mut left = click(&mut field, 9);
            field.replace(edit.0, edit.1);
            let edited = field.text.clone();
            let text = left.commit("赤坂").unwrap();
            assert!(!left.replace(&mut field, text));
            assert_eq!(field.text, edited);
        }
    }

    #[test]
    fn another_or_unknown_field_is_not_changed() {
        for (before, after) in [(Some(1), Some(2)), (None, None), (Some(1), None)] {
            let mut field = Text::composing("あかさかABCDE", 0..4);
            field.id = before;
            let mut left = click(&mut field, 9);
            field.id = after;
            let text = left.commit("赤坂").unwrap();
            assert!(!left.replace(&mut field, text));
            assert_eq!(field.text, "あかさかABCDE");
        }
    }

    #[test]
    fn a_new_composition_is_not_disturbed() {
        let mut field = Text::composing("あかさかABCDE", 0..4);
        let mut left = click(&mut field, 9);
        field.marked = Some(5..6);
        let text = left.commit("赤坂").unwrap();
        assert!(!left.replace(&mut field, text));
    }

    #[test]
    fn a_masked_field_takes_the_same_text_and_no_other() {
        let mut field = Text::composing("赤坂ABCDE", 0..2);
        field.masked = true;
        let mut left = click(&mut field, 7);
        assert_eq!(left.commit("赤坂"), None);
        let mut field = Text::composing("赤坂ABCDE", 0..2);
        field.masked = true;
        let mut left = click(&mut field, 7);
        let text = left.commit("アカサカ").unwrap();
        assert!(!left.replace(&mut field, text));
    }

    #[test]
    fn a_field_without_marked_text_keeps_nothing() {
        let mut field = Text::composing("ABCDE", 0..0);
        assert!(LeftComposition::unmark(&mut field, "赤坂".into()).is_none());
        field.marked = None;
        assert!(LeftComposition::unmark(&mut field, "赤坂".into()).is_none());
    }

    #[test]
    fn offsets_follow_a_replacement() {
        assert_eq!(offset_after_replace(9, &(0..4), 2), 7);
        assert_eq!(offset_after_replace(4, &(0..4), 2), 2);
        assert_eq!(offset_after_replace(3, &(0..4), 2), 2);
        assert_eq!(offset_after_replace(1, &(3..5), 9), 1);
    }
}
